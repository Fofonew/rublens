//! Data snapshot embedded in the executable.
//!
//! Ensures the application always has data, even on the very first launch
//! without a connection (RatScanner crashes in that case: #722, #790, #897).

use crate::cache::decode;
use crate::resource::{CacheEntry, ResourceKey};
use serde::de::DeserializeOwned;

include!(concat!(env!("OUT_DIR"), "/snapshot_files.rs"));

/// Raw (gzip) content of a snapshot file.
pub fn raw(file_name: &str) -> Option<&'static [u8]> {
    SNAPSHOT_FILES.iter().find(|(n, _)| *n == file_name).map(|(_, b)| *b)
}

/// Reads a resource from the snapshot.
pub fn read<T: DeserializeOwned>(key: &ResourceKey) -> Option<CacheEntry<T>> {
    let bytes = raw(&key.file_name())?;
    match decode(bytes) {
        Ok(e) => Some(e),
        Err(e) => {
            tracing::warn!("snapshot ignored for {key}: {e}");
            None
        }
    }
}

/// Number of embedded files and total size.
pub fn summary() -> (usize, usize) {
    (SNAPSHOT_FILES.len(), SNAPSHOT_FILES.iter().map(|(_, b)| b.len()).sum())
}
