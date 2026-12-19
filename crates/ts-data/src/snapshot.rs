//! Snapshot des données embarqué dans l'exécutable.
//!
//! Garantit que l'application a toujours des données, même au tout premier
//! lancement sans connexion (RatScanner plante dans ce cas : #722, #790, #897).

use crate::cache::decode;
use crate::resource::{CacheEntry, ResourceKey};
use serde::de::DeserializeOwned;

include!(concat!(env!("OUT_DIR"), "/snapshot_files.rs"));

/// Contenu brut (gzip) d'un fichier du snapshot.
pub fn raw(file_name: &str) -> Option<&'static [u8]> {
    SNAPSHOT_FILES.iter().find(|(n, _)| *n == file_name).map(|(_, b)| *b)
}

/// Lit une ressource du snapshot.
pub fn read<T: DeserializeOwned>(key: &ResourceKey) -> Option<CacheEntry<T>> {
    let bytes = raw(&key.file_name())?;
    match decode(bytes) {
        Ok(e) => Some(e),
        Err(e) => {
            tracing::warn!("snapshot ignoré pour {key} : {e}");
            None
        }
    }
}

/// Liste des fichiers embarqués et taille totale.
pub fn summary() -> (usize, usize) {
    (SNAPSHOT_FILES.len(), SNAPSHOT_FILES.iter().map(|(_, b)| b.len()).sum())
}
