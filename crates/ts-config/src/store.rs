//! Chargement, sauvegarde et diffusion des réglages.

use crate::settings::Settings;
use arc_swap::ArcSwap;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("lecture/écriture de {path} : {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("sérialisation de la configuration : {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Point d'accès unique aux réglages.
///
/// - [`get`](Self::get) renvoie un instantané immuable, sans verrou ;
/// - [`update`](Self::update) valide, sauvegarde de façon atomique puis prévient
///   les abonnés ([`subscribe`](Self::subscribe)) : chaque module réagit au
///   changement sans redémarrage de l'application.
pub struct ConfigStore {
    path: PathBuf,
    current: ArcSwap<Settings>,
    subscribers: Mutex<Vec<Sender<Arc<Settings>>>>,
}

impl ConfigStore {
    /// Ouvre (ou crée) le fichier de configuration.
    ///
    /// Un fichier illisible n'empêche jamais le démarrage : il est mis de côté
    /// (`config.toml.corrupt-<horodatage>`) et les valeurs par défaut sont
    /// utilisées. Renvoie aussi la liste des avertissements de validation.
    pub fn open(path: impl Into<PathBuf>) -> Result<(ConfigStore, Vec<String>), ConfigError> {
        let path = path.into();
        let (mut settings, mut warnings, needs_save) = match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => (s, Vec::new(), false),
                Err(e) => {
                    let backup = quarantine(&path);
                    let msg = format!(
                        "configuration invalide ({}) : mise de côté dans {}, valeurs par défaut utilisées",
                        e.message(),
                        backup.as_deref().map_or_else(|| "?".into(), |p| p.display().to_string())
                    );
                    (Settings::default(), vec![msg], true)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), Vec::new(), true),
            Err(source) => return Err(ConfigError::Io { path, source }),
        };
        let validation = settings.validate();
        let changed = !validation.is_empty();
        warnings.extend(validation);
        for w in &warnings {
            tracing::warn!("{w}");
        }
        let store = ConfigStore { path, current: ArcSwap::from_pointee(settings), subscribers: Mutex::new(Vec::new()) };
        if needs_save || changed {
            store.save(&store.get())?;
        }
        Ok((store, warnings))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Instantané courant (lecture sans verrou).
    pub fn get(&self) -> Arc<Settings> {
        self.current.load_full()
    }

    /// Modifie les réglages, les valide, les sauvegarde et prévient les abonnés.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> Result<Arc<Settings>, ConfigError> {
        let mut next = (*self.get()).clone();
        f(&mut next);
        for w in next.validate() {
            tracing::warn!("{w}");
        }
        self.save(&next)?;
        let next = Arc::new(next);
        self.current.store(next.clone());
        self.notify(&next);
        Ok(next)
    }

    /// Relit le fichier (modifié à la main par exemple) et prévient les abonnés.
    pub fn reload(&self) -> Result<Arc<Settings>, ConfigError> {
        let text = std::fs::read_to_string(&self.path).map_err(|source| ConfigError::Io { path: self.path.clone(), source })?;
        let mut next = match toml::from_str::<Settings>(&text) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("rechargement ignoré, configuration invalide : {}", e.message());
                return Ok(self.get());
            }
        };
        for w in next.validate() {
            tracing::warn!("{w}");
        }
        let next = Arc::new(next);
        self.current.store(next.clone());
        self.notify(&next);
        Ok(next)
    }

    /// Reçoit chaque nouvelle version des réglages.
    pub fn subscribe(&self) -> Receiver<Arc<Settings>> {
        let (tx, rx) = unbounded();
        self.subscribers.lock().unwrap_or_else(|p| p.into_inner()).push(tx);
        rx
    }

    fn notify(&self, s: &Arc<Settings>) {
        let mut subs = self.subscribers.lock().unwrap_or_else(|p| p.into_inner());
        subs.retain(|tx| tx.send(s.clone()).is_ok());
    }

    /// Écriture atomique : fichier temporaire puis renommage.
    fn save(&self, s: &Settings) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(s)?;
        let io_err = |source| ConfigError::Io { path: self.path.clone(), source };
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err)?;
        }
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, format!("{HEADER}{text}")).map_err(io_err)?;
        std::fs::rename(&tmp, &self.path).map_err(io_err)?;
        Ok(())
    }
}

const HEADER: &str = "# Configuration de Rublens.\n# Modifiable à la main : les valeurs invalides sont corrigées au chargement.\n\n";

fn quarantine(path: &Path) -> Option<PathBuf> {
    let backup = path.with_extension(format!("toml.corrupt-{}", ts_core::time::now_unix()));
    std::fs::rename(path, &backup).ok().map(|_| backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_core::{GameMode, Locale};

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ts-config-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn creates_file_with_defaults() {
        let d = temp_dir("create");
        let path = d.join("sub").join("config.toml");
        let (store, warnings) = ConfigStore::open(&path).unwrap();
        assert!(warnings.is_empty());
        assert!(path.is_file());
        assert_eq!(*store.get(), Settings::default());
    }

    #[test]
    fn update_persists_and_notifies() {
        let d = temp_dir("update");
        let path = d.join("config.toml");
        let (store, _) = ConfigStore::open(&path).unwrap();
        let rx = store.subscribe();
        store
            .update(|s| {
                s.general.game_mode = GameMode::Pve;
                s.general.game_language = crate::LanguageSetting::Fixed(Locale::De);
            })
            .unwrap();
        let notified = rx.try_recv().unwrap();
        assert_eq!(notified.general.game_mode, GameMode::Pve);
        let (reopened, _) = ConfigStore::open(&path).unwrap();
        assert_eq!(reopened.get().general.game_language, crate::LanguageSetting::Fixed(Locale::De));
    }

    #[test]
    fn corrupt_file_is_quarantined() {
        let d = temp_dir("corrupt");
        let path = d.join("config.toml");
        std::fs::write(&path, "this is = = not toml [[[").unwrap();
        let (store, warnings) = ConfigStore::open(&path).unwrap();
        assert_eq!(*store.get(), Settings::default());
        assert_eq!(warnings.len(), 1);
        let backups =
            std::fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("corrupt")).count();
        assert_eq!(backups, 1);
    }
}
