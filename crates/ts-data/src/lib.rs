//! Price data: fetching, caching and publishing the catalogue.
//!
//! Follows the RatScanner approach (static JSON dumps from json.tarkov.dev,
//! separate translation files, disk cache, background refresh) and fixes its
//! flaws:
//!
//! | RatScanner | Here |
//! |---|---|
//! | prices refreshed every hour | every 5 min (configurable), **conditional GET with ETag** (304 = almost free) |
//! | crash on first launch without network | **embedded snapshot**: the app always starts with data |
//! | 17 MB JSON parsed into a DOM | streaming deserialization into reduced structures |
//! | `GetItems()` copies everything on each call | shared immutable catalogue (`Arc`), published in one step (`ArcSwap`) |
//!
//! Layout:
//! - [`resource`]: the 8 resources (items, traders, quests, hideout, and their
//!   translations);
//! - [`source`]: HTTP fetching ([`RemoteSource`] trait, fake server in tests);
//! - [`cache`] / [`snapshot`]: local storage, same format;
//! - [`loader`]: builds a [`ts_core::Catalog`] from the resources;
//! - [`service`]: refresh thread and shared [`CatalogStore`];
//! - [`tracker`]: progress of the player, from TarkovTracker;
//! - [`files`]: map images and data, fetched when a map opens.

pub mod cache;
pub mod files;
pub mod icons;
pub mod loader;
mod raw;
pub mod report;
pub mod resource;
pub mod service;
pub mod snapshot;
pub mod source;
pub mod steps;
pub mod tracker;
pub mod wiki;

pub use cache::DiskCache;
pub use files::FileCache;
pub use icons::{IconConfig, IconLookup, IconStore};
pub use loader::{Loader, RefreshReport, ResourceOutcome};
pub use resource::ResourceKey;
pub use service::{CatalogStore, DataConfig, DataService, DataStatus};
pub use source::{HttpSource, RemoteSource};
pub use tracker::{TrackerConfig, TrackerError, TrackerService, TrackerState};

/// Errors of the data layer.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("network: {0}")]
    Network(String),
    #[error("HTTP response {status} for {url}")]
    Http { status: u16, url: String },
    #[error("unexpected format for {resource}: {message}")]
    Parse { resource: String, message: String },
    #[error("input/output: {0}")]
    Io(#[from] std::io::Error),
    #[error("no data available for {0}")]
    Missing(String),
}

/// User-Agent sent to tarkov.dev (no personal information).
pub fn default_user_agent() -> String {
    format!("Rublens/{}", env!("CARGO_PKG_VERSION"))
}
