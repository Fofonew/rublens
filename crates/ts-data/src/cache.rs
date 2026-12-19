//! Cache disque : un fichier JSON compressé (gzip) par ressource.
//!
//! Le snapshot embarqué utilise exactement le même format : générer un
//! snapshot revient à copier des fichiers de cache.

use crate::resource::{CacheEntry, FORMAT_VERSION, ResourceKey};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

pub struct DiskCache {
    dir: PathBuf,
}

impl DiskCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        DiskCache { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_of(&self, key: &ResourceKey) -> PathBuf {
        self.dir.join(key.file_name())
    }

    /// Lit une ressource ; `None` si absente, illisible ou d'un ancien format.
    pub fn read<T: DeserializeOwned>(&self, key: &ResourceKey) -> Option<CacheEntry<T>> {
        let path = self.path_of(key);
        let file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                tracing::warn!("cache illisible {} : {e}", path.display());
                return None;
            }
        };
        match decode(BufReader::new(file)) {
            Ok(entry) => Some(entry),
            Err(e) => {
                tracing::warn!("cache ignoré {} : {e}", path.display());
                None
            }
        }
    }

    /// Écrit une ressource de façon atomique (fichier temporaire puis renommage).
    pub fn write<T: Serialize>(&self, key: &ResourceKey, entry: &CacheEntry<T>) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.path_of(key);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, encode(entry)?)?;
        std::fs::rename(&tmp, &path)
    }
}

/// Décode une entrée (gzip + JSON) et vérifie la version du format.
pub fn decode<T: DeserializeOwned>(reader: impl std::io::Read) -> Result<CacheEntry<T>, String> {
    let entry: CacheEntry<T> = serde_json::from_reader(BufReader::new(GzDecoder::new(reader))).map_err(|e| e.to_string())?;
    if entry.format != FORMAT_VERSION {
        return Err(format!("format {} (attendu {FORMAT_VERSION})", entry.format));
    }
    Ok(entry)
}

/// Encode une entrée (JSON + gzip).
pub fn encode<T: Serialize>(entry: &CacheEntry<T>) -> std::io::Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    serde_json::to_writer(&mut enc, entry).map_err(std::io::Error::other)?;
    enc.flush()?;
    enc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::{NamesPayload, Validators};
    use ts_core::{GameMode, Locale};

    #[test]
    fn write_then_read_back() {
        let dir = std::env::temp_dir().join(format!("ts-data-cache-{}", std::process::id()));
        let cache = DiskCache::new(&dir);
        let key = ResourceKey::ItemNames(GameMode::Regular, Locale::Fr);
        let mut payload = NamesPayload::default();
        payload.names.insert("a Name".into(), "Fusil".into());
        let entry = CacheEntry {
            format: FORMAT_VERSION,
            resource: key.url_path(),
            validators: Validators { etag: Some("\"abc\"".into()), last_modified: None },
            fetched_at: 123,
            payload,
        };
        cache.write(&key, &entry).unwrap();
        let back: CacheEntry<NamesPayload> = cache.read(&key).unwrap();
        assert_eq!(back.validators.etag.as_deref(), Some("\"abc\""));
        assert_eq!(back.payload.get("a", "Name"), Some("Fusil"));
        // Fichier corrompu → ignoré sans panique.
        std::fs::write(cache.path_of(&key), b"garbage").unwrap();
        assert!(cache.read::<NamesPayload>(&key).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
