//! Données de prix : récupération, cache et publication du catalogue.
//!
//! Reprend l'approche de RatScanner (dumps JSON statiques de json.tarkov.dev,
//! fichiers de traduction séparés, cache disque, rafraîchissement en
//! arrière-plan) en corrigeant ses défauts :
//!
//! | RatScanner | Ici |
//! |---|---|
//! | prix rafraîchis toutes les heures | toutes les 5 min (réglable), **GET conditionnel ETag** (304 = quasi gratuit) |
//! | crash au 1er lancement sans réseau | **snapshot embarqué** : on démarre toujours avec des données |
//! | JSON de 17 Mo parsé en DOM | désérialisation en flux vers des structures réduites |
//! | `GetItems()` copie tout à chaque appel | catalogue immuable partagé (`Arc`), publié d'un coup (`ArcSwap`) |
//!
//! Organisation :
//! - [`resource`] : les 4 ressources (objets, marchands, et leurs traductions) ;
//! - [`source`] : récupération HTTP (trait [`RemoteSource`], faux serveur en test) ;
//! - [`cache`] / [`snapshot`] : stockage local, même format ;
//! - [`loader`] : assemble un [`ts_core::Catalog`] à partir des ressources ;
//! - [`service`] : thread de rafraîchissement et [`CatalogStore`] partagé.

pub mod cache;
pub mod loader;
mod raw;
pub mod resource;
pub mod service;
pub mod snapshot;
pub mod source;

pub use cache::DiskCache;
pub use loader::{Loader, RefreshReport, ResourceOutcome};
pub use resource::ResourceKey;
pub use service::{CatalogStore, DataConfig, DataService, DataStatus};
pub use source::{HttpSource, RemoteSource};

/// Erreurs de la couche données.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("réseau : {0}")]
    Network(String),
    #[error("réponse HTTP {status} pour {url}")]
    Http { status: u16, url: String },
    #[error("format inattendu pour {resource} : {message}")]
    Parse { resource: String, message: String },
    #[error("entrée/sortie : {0}")]
    Io(#[from] std::io::Error),
    #[error("aucune donnée disponible pour {0}")]
    Missing(String),
}

/// User-Agent envoyé à tarkov.dev (aucune information personnelle).
pub fn default_user_agent() -> String {
    format!("Rublens/{}", env!("CARGO_PKG_VERSION"))
}
