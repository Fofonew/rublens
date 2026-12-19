//! Emplacements des fichiers de l'application.
//!
//! - **Mode installé** (par défaut) : configuration dans `%APPDATA%\Rublens`,
//!   cache et journaux dans `%LOCALAPPDATA%\Rublens`.
//! - **Mode portable** : si un fichier `portable.flag` se trouve à côté de
//!   l'exécutable, ou si la variable d'environnement `TS_PORTABLE=1` est
//!   définie, tout est rangé dans un dossier `data` à côté de l'exécutable.
//!
//! L'application s'appelait « Tarkov Scanner » : [`migrate_legacy`] reprend
//! ses anciens dossiers au premier lancement.

use std::path::{Path, PathBuf};

const APP_DIR_NAME: &str = "Rublens";
/// Nom des dossiers avant le renommage de l'application.
const LEGACY_DIR_NAME: &str = "TarkovScanner";
const PORTABLE_FLAG: &str = "portable.flag";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub portable: bool,
    pub config_file: PathBuf,
    pub cache_dir: PathBuf,
    pub logs_dir: PathBuf,
    /// Anciens dossiers repris par [`AppPaths::resolve`], pour le journal.
    pub migrated: Vec<Migration>,
}

impl AppPaths {
    /// Détermine les emplacements selon le mode (installé ou portable). En
    /// mode installé, reprend d'abord les dossiers de l'ancien nom.
    pub fn resolve() -> std::io::Result<AppPaths> {
        if let Some(dir) = portable_root() {
            return Ok(AppPaths::under(&dir.join("data"), true));
        }
        let migrated = migrate_legacy();
        let dirs = directories::ProjectDirs::from("", "", APP_DIR_NAME)
            .ok_or_else(|| std::io::Error::other("impossible de déterminer le dossier utilisateur"))?;
        Ok(AppPaths {
            portable: false,
            config_file: dirs.config_dir().join("config.toml"),
            cache_dir: dirs.cache_dir().to_path_buf(),
            logs_dir: dirs.data_local_dir().join("logs"),
            migrated,
        })
    }

    /// Tous les fichiers sous une même racine (mode portable, tests).
    pub fn under(root: &Path, portable: bool) -> AppPaths {
        AppPaths {
            portable,
            config_file: root.join("config.toml"),
            cache_dir: root.join("cache"),
            logs_dir: root.join("logs"),
            migrated: Vec::new(),
        }
    }

    /// Crée les dossiers nécessaires.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        if let Some(parent) = self.config_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }
}

fn portable_root() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let forced = std::env::var("TS_PORTABLE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    (forced || exe_dir.join(PORTABLE_FLAG).is_file()).then_some(exe_dir)
}

/// Ce qu'a donné la reprise d'un ancien dossier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// Dossier déplacé tel quel.
    Moved { from: PathBuf, to: PathBuf },
    /// Déplacement impossible (fichiers ouverts par l'ancienne version) :
    /// seule la configuration a été copiée, le cache se reconstruit.
    ConfigCopied { from: PathBuf, to: PathBuf, error: String },
    /// Rien n'a pu être repris.
    Failed { from: PathBuf, error: String },
}

/// Reprend les dossiers de l'ancien nom (`%APPDATA%\TarkovScanner`,
/// `%LOCALAPPDATA%\TarkovScanner`) s'ils existent et que les nouveaux
/// n'existent pas encore. Appelé par [`AppPaths::resolve`]. Ne fait jamais
/// échouer le démarrage : le résultat sert au journal.
fn migrate_legacy() -> Vec<Migration> {
    let Some(base) = directories::BaseDirs::new() else { return Vec::new() };
    let mut roots = vec![base.config_dir().to_path_buf()];
    if base.data_local_dir() != base.config_dir() {
        roots.push(base.data_local_dir().to_path_buf());
    }
    roots.iter().filter_map(|root| migrate_dir(&root.join(LEGACY_DIR_NAME), &root.join(APP_DIR_NAME))).collect()
}

/// Déplace `old` vers `new`. Si le déplacement échoue, copie au moins
/// `config/config.toml`. `None` quand il n'y a rien à faire.
fn migrate_dir(old: &Path, new: &Path) -> Option<Migration> {
    if !old.is_dir() || new.exists() {
        return None;
    }
    let error = match std::fs::rename(old, new) {
        Ok(()) => return Some(Migration::Moved { from: old.to_path_buf(), to: new.to_path_buf() }),
        Err(e) => e.to_string(),
    };
    let config = Path::new("config").join("config.toml");
    if !old.join(&config).is_file() {
        return Some(Migration::Failed { from: old.to_path_buf(), error });
    }
    let copied = new
        .join(&config)
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::copy(old.join(&config), new.join(&config)));
    Some(match copied {
        Ok(_) => Migration::ConfigCopied { from: old.to_path_buf(), to: new.to_path_buf(), error },
        Err(e) => Migration::Failed { from: old.to_path_buf(), error: format!("{error} ; copie : {e}") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ts-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn legacy_folder_is_moved_once() {
        let d = scratch("move");
        let (old, new) = (d.join("TarkovScanner"), d.join("Rublens"));
        std::fs::create_dir_all(old.join("config")).unwrap();
        std::fs::write(old.join("config").join("config.toml"), "x = 1").unwrap();
        assert_eq!(migrate_dir(&old, &new), Some(Migration::Moved { from: old.clone(), to: new.clone() }));
        assert_eq!(std::fs::read_to_string(new.join("config").join("config.toml")).unwrap(), "x = 1");
        assert!(!old.exists());
        // Déjà fait, ou rien à reprendre : aucun effet.
        assert_eq!(migrate_dir(&old, &new), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_existing_new_folder_is_never_overwritten() {
        let d = scratch("keep");
        let (old, new) = (d.join("TarkovScanner"), d.join("Rublens"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("mine"), "new").unwrap();
        assert_eq!(migrate_dir(&old, &new), None);
        assert!(old.exists());
        assert_eq!(std::fs::read_to_string(new.join("mine")).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn under_root_layout() {
        let p = AppPaths::under(Path::new("C:/x"), true);
        assert!(p.portable);
        assert_eq!(p.config_file, Path::new("C:/x").join("config.toml"));
        assert_eq!(p.cache_dir, Path::new("C:/x").join("cache"));
    }
}
