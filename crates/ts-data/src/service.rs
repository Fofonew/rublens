//! Service de données : publie le catalogue et le tient à jour en arrière-plan.

use crate::cache::DiskCache;
use crate::loader::Loader;
use crate::source::{HttpSource, RemoteSource};
use arc_swap::ArcSwap;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use ts_core::{Catalog, DataOrigin, GameMode, Locale};

/// Paramètres du service (issus des réglages).
#[derive(Debug, Clone)]
pub struct DataConfig {
    pub mode: GameMode,
    pub locale: Locale,
    pub base_url: String,
    pub refresh_interval: Duration,
    pub request_timeout: Duration,
    pub cache_dir: PathBuf,
    pub user_agent: String,
}

/// État de la couche données, pour l'interface (« prix d'il y a 3 min », erreurs…).
#[derive(Debug, Clone, Serialize)]
pub struct DataStatus {
    pub mode: GameMode,
    pub locale: Locale,
    pub origin: DataOrigin,
    pub items: usize,
    /// Dernier téléchargement / revalidation réussi (Unix, s).
    pub fetched_at: Option<i64>,
    pub last_attempt: Option<i64>,
    pub last_error: Option<String>,
    pub consecutive_failures: u32,
}

/// Catalogue courant, partagé sans verrou entre tous les threads.
pub struct CatalogStore {
    catalog: ArcSwap<Catalog>,
    status: ArcSwap<DataStatus>,
    subscribers: Mutex<Vec<Sender<Arc<Catalog>>>>,
}

impl CatalogStore {
    fn new(catalog: Catalog) -> Self {
        let status = status_of(&catalog, None, None, 0);
        CatalogStore { catalog: ArcSwap::from_pointee(catalog), status: ArcSwap::from_pointee(status), subscribers: Mutex::new(Vec::new()) }
    }

    /// Catalogue courant (lecture sans verrou ni copie).
    pub fn catalog(&self) -> Arc<Catalog> {
        self.catalog.load_full()
    }

    pub fn status(&self) -> Arc<DataStatus> {
        self.status.load_full()
    }

    /// Reçoit chaque nouveau catalogue publié.
    pub fn subscribe(&self) -> Receiver<Arc<Catalog>> {
        let (tx, rx) = unbounded();
        self.subscribers.lock().unwrap_or_else(|p| p.into_inner()).push(tx);
        rx
    }

    fn publish(&self, catalog: Catalog, status: DataStatus) {
        let catalog = Arc::new(catalog);
        self.catalog.store(catalog.clone());
        self.status.store(Arc::new(status));
        self.subscribers.lock().unwrap_or_else(|p| p.into_inner()).retain(|tx| tx.send(catalog.clone()).is_ok());
    }

    fn set_status(&self, status: DataStatus) {
        self.status.store(Arc::new(status));
    }
}

fn status_of(c: &Catalog, last_attempt: Option<i64>, last_error: Option<String>, failures: u32) -> DataStatus {
    DataStatus {
        mode: c.mode(),
        locale: c.locale(),
        origin: c.origin(),
        items: c.items().len(),
        fetched_at: (c.fetched_at() > 0).then_some(c.fetched_at()),
        last_attempt,
        last_error,
        consecutive_failures: failures,
    }
}

enum Command {
    RefreshNow,
    SetTarget(GameMode, Locale),
    SetInterval(Duration),
    Shutdown,
}

/// Service de données : un thread dédié possède le [`Loader`] (aucun
/// téléchargement concurrent possible) et publie dans le [`CatalogStore`].
pub struct DataService {
    store: Arc<CatalogStore>,
    tx: Sender<Command>,
    handle: Option<JoinHandle<()>>,
}

impl DataService {
    /// Démarre le service. Le catalogue local (cache ou snapshot) est publié
    /// **avant** le retour de la fonction : l'application a des données
    /// immédiatement, le réseau ne fait que les mettre à jour.
    pub fn start(cfg: DataConfig) -> DataService {
        let source: Arc<dyn RemoteSource> = Arc::new(HttpSource::new(&cfg.base_url, cfg.request_timeout, &cfg.user_agent));
        DataService::start_with(cfg, source)
    }

    /// Variante avec une source injectée (tests).
    pub fn start_with(cfg: DataConfig, source: Arc<dyn RemoteSource>) -> DataService {
        let mut loader = Loader::new(source, DiskCache::new(&cfg.cache_dir));
        let initial = loader.load_local(cfg.mode, cfg.locale).unwrap_or_else(|| Catalog::empty(cfg.mode, cfg.locale));
        tracing::info!("données locales : {} objets ({:?})", initial.items().len(), initial.origin());
        let store = Arc::new(CatalogStore::new(initial));
        let (tx, rx) = unbounded();
        let worker_store = store.clone();
        let handle = std::thread::Builder::new()
            .name("ts-data".into())
            .spawn(move || worker(loader, worker_store, rx, cfg))
            .expect("création du thread de données");
        DataService { store, tx, handle: Some(handle) }
    }

    pub fn store(&self) -> Arc<CatalogStore> {
        self.store.clone()
    }

    /// Demande un rafraîchissement immédiat.
    pub fn refresh_now(&self) {
        let _ = self.tx.send(Command::RefreshNow);
    }

    /// Change de mode de jeu et/ou de langue : les données locales de la
    /// nouvelle cible sont publiées tout de suite, puis rafraîchies.
    pub fn set_target(&self, mode: GameMode, locale: Locale) {
        let _ = self.tx.send(Command::SetTarget(mode, locale));
    }

    pub fn set_refresh_interval(&self, d: Duration) {
        let _ = self.tx.send(Command::SetInterval(d));
    }
}

impl Drop for DataService {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Délai avant nouvel essai après `n` échecs consécutifs : 30 s, 60 s, 120 s…
fn backoff(failures: u32, interval: Duration) -> Duration {
    let secs = 30u64.saturating_mul(1u64 << failures.saturating_sub(1).min(10));
    Duration::from_secs(secs).min(interval)
}

fn worker(mut loader: Loader, store: Arc<CatalogStore>, rx: Receiver<Command>, cfg: DataConfig) {
    let (mut mode, mut locale) = (cfg.mode, cfg.locale);
    let mut interval = cfg.refresh_interval;
    let mut failures = 0u32;
    let mut deadline = Instant::now(); // premier rafraîchissement immédiat

    loop {
        let timeout = deadline.saturating_duration_since(Instant::now());
        let refresh = match rx.recv_timeout(timeout) {
            Err(RecvTimeoutError::Timeout) | Ok(Command::RefreshNow) => true,
            Ok(Command::SetTarget(m, l)) => {
                if (m, l) != (mode, locale) {
                    (mode, locale) = (m, l);
                    if let Some(local) = loader.load_local(mode, locale) {
                        let st = status_of(&local, None, None, 0);
                        store.publish(local, st);
                    }
                }
                true
            }
            Ok(Command::SetInterval(d)) => {
                let last_start = deadline.checked_sub(interval).unwrap_or(deadline);
                interval = d;
                deadline = last_start + interval;
                false
            }
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
        };
        if !refresh {
            continue;
        }

        let attempt = ts_core::time::now_unix();
        match loader.refresh(mode, locale) {
            Ok((catalog, report)) => {
                let errors = report.errors();
                failures = if report.all_ok() { 0 } else { failures + 1 };
                tracing::info!(
                    "données rafraîchies en {} ms (index {} ms) : {:?}",
                    report.total_ms,
                    report.build_ms,
                    report.resources.iter().map(|r| (r.key.url_path(), &r.outcome)).collect::<Vec<_>>()
                );
                let last_error = (!errors.is_empty()).then(|| errors.join(" ; "));
                let st = status_of(&catalog, Some(attempt), last_error, failures);
                store.publish(catalog, st);
            }
            Err(e) => {
                failures += 1;
                tracing::warn!("rafraîchissement impossible : {e}");
                let current = store.catalog();
                store.set_status(status_of(&current, Some(attempt), Some(e.to_string()), failures));
            }
        }
        deadline = Instant::now() + if failures == 0 { interval } else { backoff(failures, interval) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::tests::fake_server;

    fn cfg(name: &str) -> DataConfig {
        let dir = std::env::temp_dir().join(format!("ts-service-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        DataConfig {
            mode: GameMode::Regular,
            locale: Locale::Fr,
            base_url: "https://example.invalid".into(),
            refresh_interval: Duration::from_secs(3600),
            request_timeout: Duration::from_secs(5),
            cache_dir: dir,
            user_agent: "test".into(),
        }
    }

    #[test]
    fn publishes_network_catalog_in_background() {
        let server = fake_server();
        let service = DataService::start_with(cfg("bg"), server);
        // La publication peut précéder un abonnement : on interroge le store.
        let t0 = Instant::now();
        while service.store().catalog().origin() != DataOrigin::Network {
            assert!(t0.elapsed() < Duration::from_secs(10), "catalogue réseau jamais publié");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(service.store().catalog().items().len(), 2);
        let st = service.store().status();
        assert_eq!(st.consecutive_failures, 0);
        assert!(st.fetched_at.is_some());
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        let i = Duration::from_secs(300);
        assert_eq!(backoff(1, i), Duration::from_secs(30));
        assert_eq!(backoff(2, i), Duration::from_secs(60));
        assert_eq!(backoff(3, i), Duration::from_secs(120));
        assert_eq!(backoff(10, i), i);
    }
}
