//! Reference item icons (tarkov.dev grid images), fetched on demand and kept
//! on disk. Older items have a JPEG, recent ones only a WebP.
//!
//! Only the few candidates of a doubtful read are requested, never the whole
//! catalogue: the cache fills up with the items the player actually meets.
//! Downloads run on a background thread; [`IconStore::get`] never blocks on
//! the network, and the ids that became available arrive on
//! [`IconStore::events`].

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use ts_core::RgbImage;

/// Largest icon accepted: a 5×5 item is a few tens of kilobytes.
pub const MAX_ICON_BYTES: u64 = 256 * 1024;
/// A failed download is retried after this delay.
const RETRY_AFTER: Duration = Duration::from_secs(300);

/// Turns encoded bytes into pixels (WIC in the application, a stub in tests).
pub type IconDecoder = fn(&[u8]) -> Option<RgbImage>;

/// Where icons come from and where they are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconConfig {
    /// Root of the assets (`{base_url}/{id}-grid-image.jpg` or `.webp`),
    /// https only.
    pub base_url: String,
    pub dir: PathBuf,
    pub user_agent: String,
    pub timeout: Duration,
}

/// State of an icon for [`IconStore::get`].
#[derive(Debug, Clone)]
pub enum IconLookup {
    Ready(Arc<RgbImage>),
    /// Download in progress: an event follows.
    Pending,
    /// No reference icon (unknown item, download failed).
    Missing,
}

/// Downloads one icon: `Ok(None)` when the server has none.
pub trait IconFetcher: Send + 'static {
    fn fetch(&self, id: &str) -> Result<Option<Vec<u8>>, String>;
}

enum Slot {
    Ready(Arc<RgbImage>),
    Pending,
    Missing,
    Failed(Instant),
}

struct Inner {
    dir: PathBuf,
    decode: IconDecoder,
    slots: Mutex<HashMap<String, Slot>>,
}

pub struct IconStore {
    inner: Arc<Inner>,
    requests: Sender<String>,
    events: Receiver<String>,
}

impl IconStore {
    /// Starts the download thread with the tarkov.dev assets.
    pub fn start(config: &IconConfig, decode: IconDecoder) -> IconStore {
        let fetcher = HttpIconFetcher::new(&config.base_url, config.timeout, &config.user_agent);
        Self::with_fetcher(&config.dir, decode, fetcher)
    }

    /// Same as [`IconStore::start`] with another source (tests).
    pub fn with_fetcher(dir: &Path, decode: IconDecoder, fetcher: impl IconFetcher) -> IconStore {
        let inner = Arc::new(Inner { dir: dir.to_path_buf(), decode, slots: Mutex::new(HashMap::new()) });
        let (requests, queue) = unbounded::<String>();
        let (notify, events) = unbounded::<String>();
        let worker = Arc::clone(&inner);
        let spawned = std::thread::Builder::new().name("ts-icons".into()).spawn(move || {
            for id in queue {
                worker.download(&fetcher, &id);
                if notify.send(id).is_err() {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("icon downloads unavailable: {e}");
        }
        IconStore { inner, requests, events }
    }

    /// Icon of item `id`: from memory, else from disk, else requested.
    pub fn get(&self, id: &str) -> IconLookup {
        if !valid_id(id) {
            return IconLookup::Missing;
        }
        let mut slots = self.inner.slots.lock().unwrap_or_else(PoisonError::into_inner);
        match slots.get(id) {
            Some(Slot::Ready(img)) => return IconLookup::Ready(Arc::clone(img)),
            Some(Slot::Pending) => return IconLookup::Pending,
            Some(Slot::Missing) => return IconLookup::Missing,
            Some(Slot::Failed(at)) if at.elapsed() < RETRY_AFTER => return IconLookup::Missing,
            Some(Slot::Failed(_)) | None => {}
        }
        for format in Format::ALL {
            let path = self.inner.path(id, format);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if let Some(img) = (self.inner.decode)(&bytes) {
                let img = Arc::new(img);
                slots.insert(id.to_owned(), Slot::Ready(Arc::clone(&img)));
                return IconLookup::Ready(img);
            }
            // Damaged file: downloaded again.
            let _ = std::fs::remove_file(&path);
        }
        slots.insert(id.to_owned(), Slot::Pending);
        if self.requests.send(id.to_owned()).is_err() {
            slots.insert(id.to_owned(), Slot::Missing);
            return IconLookup::Missing;
        }
        IconLookup::Pending
    }

    /// Ids whose download finished (successfully or not).
    pub fn events(&self) -> &Receiver<String> {
        &self.events
    }
}

/// Image formats served by tarkov.dev, in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Webp,
}

impl Format {
    pub const ALL: [Format; 2] = [Format::Jpeg, Format::Webp];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
        }
    }

    /// Format of `bytes`, from their magic number.
    pub fn sniff(bytes: &[u8]) -> Option<Format> {
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Format::Jpeg)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Format::Webp)
        } else {
            None
        }
    }
}

impl Inner {
    fn path(&self, id: &str, format: Format) -> PathBuf {
        self.dir.join(format!("{id}.{}", format.extension()))
    }

    fn set(&self, id: &str, slot: Slot) {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_owned(), slot);
    }

    fn download(&self, fetcher: &impl IconFetcher, id: &str) {
        let slot = match fetcher.fetch(id) {
            Ok(Some(bytes)) if Format::sniff(&bytes).is_some() => match (self.decode)(&bytes) {
                Some(img) => {
                    if let Err(e) = self.save(id, &bytes) {
                        tracing::debug!("icon {id} not cached: {e}");
                    }
                    Slot::Ready(Arc::new(img))
                }
                None => {
                    // A WebP needs the system codec (present on current Windows).
                    tracing::debug!("icon {id}: cannot decode");
                    Slot::Missing
                }
            },
            Ok(Some(_)) => {
                tracing::debug!("icon {id}: not an image");
                Slot::Missing
            }
            Ok(None) => Slot::Missing,
            Err(e) => {
                tracing::debug!("icon {id}: {e}");
                Slot::Failed(Instant::now())
            }
        };
        self.set(id, slot);
    }

    /// Atomic write: a partial file never replaces a good one.
    fn save(&self, id: &str, bytes: &[u8]) -> std::io::Result<()> {
        let format = Format::sniff(bytes).ok_or_else(|| std::io::Error::other("unknown format"))?;
        std::fs::create_dir_all(&self.dir)?;
        let part = self.dir.join(format!("{id}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, self.path(id, format))
    }
}

/// Item ids are 24 hexadecimal digits: anything else never reaches a path or
/// a URL.
fn valid_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// tarkov.dev assets over HTTPS (system TLS, like the price data).
pub struct HttpIconFetcher {
    agent: ureq::Agent,
    base_url: String,
}

impl HttpIconFetcher {
    pub fn new(base_url: &str, timeout: Duration, user_agent: &str) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .https_only(true)
            .user_agent(user_agent)
            .timeout_global(Some(timeout))
            .build()
            .into();
        HttpIconFetcher { agent, base_url: base_url.trim_end_matches('/').to_owned() }
    }
}

impl IconFetcher for HttpIconFetcher {
    fn fetch(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        for format in Format::ALL {
            let url = format!("{}/{id}-grid-image.{}", self.base_url, format.extension());
            let resp = self.agent.get(&url).call().map_err(|e| format!("{url}: {e}"))?;
            match resp.status().as_u16() {
                200 => {
                    let mut bytes = Vec::new();
                    resp.into_body()
                        .into_with_config()
                        .limit(MAX_ICON_BYTES)
                        .reader()
                        .read_to_end(&mut bytes)
                        .map_err(|e| format!("{url}: {e}"))?;
                    return Ok(Some(bytes));
                }
                // Not in this format: try the next one.
                404 => {}
                status => return Err(format!("{url}: HTTP {status}")),
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const ID: &str = "544fb25a4bdc2dfb738b4567";
    const OTHER: &str = "5751a25924597722c463c472";

    /// "Decodes" the bytes after the JPEG marker as a 1×1 grey image.
    fn decode(bytes: &[u8]) -> Option<RgbImage> {
        let v = *bytes.get(3)?;
        RgbImage::new(1, 1, vec![v, v, v])
    }

    struct Fake {
        calls: Arc<AtomicUsize>,
    }

    impl IconFetcher for Fake {
        fn fetch(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok((id == ID).then(|| vec![0xFF, 0xD8, 0xFF, 7]))
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ts-icons-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn wait(store: &IconStore) -> String {
        store.events().recv_timeout(Duration::from_secs(5)).expect("download event")
    }

    #[test]
    fn downloads_once_then_serves_from_memory_and_disk() {
        let d = dir("cache");
        let calls = Arc::new(AtomicUsize::new(0));
        let store = IconStore::with_fetcher(&d, decode, Fake { calls: Arc::clone(&calls) });
        assert!(matches!(store.get(ID), IconLookup::Pending));
        assert_eq!(wait(&store), ID);
        assert!(matches!(store.get(ID), IconLookup::Ready(img) if img.pixel(0, 0) == [7, 7, 7]));
        assert!(d.join(format!("{ID}.jpg")).is_file());
        drop(store);

        // A new session reads the disk without any download.
        let calls2 = Arc::new(AtomicUsize::new(0));
        let store = IconStore::with_fetcher(&d, decode, Fake { calls: Arc::clone(&calls2) });
        assert!(matches!(store.get(ID), IconLookup::Ready(_)));
        assert_eq!(calls2.load(Ordering::SeqCst), 0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn formats_are_told_apart_by_their_magic_number() {
        assert_eq!(Format::sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
        assert_eq!(Format::sniff(b"RIFF\x10\0\0\0WEBPVP8 "), Some(Format::Webp));
        assert_eq!(Format::sniff(b"<!DOCTYPE html>"), None);
    }

    #[test]
    fn unknown_icons_are_missing_and_bad_ids_never_requested() {
        let d = dir("missing");
        let calls = Arc::new(AtomicUsize::new(0));
        let store = IconStore::with_fetcher(&d, decode, Fake { calls: Arc::clone(&calls) });
        assert!(matches!(store.get(OTHER), IconLookup::Pending));
        assert_eq!(wait(&store), OTHER);
        assert!(matches!(store.get(OTHER), IconLookup::Missing));
        assert!(matches!(store.get("../../etc/passwd"), IconLookup::Missing));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
