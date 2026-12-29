//! Files kept as they come: map images and data, only needed while a map is
//! open. Nothing here is loaded at startup.

use crate::DataError;
use crate::resource::Validators;
use crate::source::HttpSource;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Largest accepted file (the largest real one is under 1 MB).
const MAX_FILE: u64 = 32 * 1024 * 1024;

pub struct FileCache {
    dir: PathBuf,
    agent: ureq::Agent,
    /// A copy younger than this is used without asking the server.
    fresh: Duration,
    /// Requests without an answer, in a row.
    failures: AtomicU32,
}

/// After this many, the server is not asked any more: each one costs the whole
/// timeout, and a map can take dozens of files.
const MAX_FAILURES: u32 = 2;

impl FileCache {
    pub fn new(dir: impl Into<PathBuf>, timeout: Duration, user_agent: &str, fresh: Duration) -> Self {
        FileCache { dir: dir.into(), agent: HttpSource::agent(timeout, user_agent), fresh, failures: AtomicU32::new(0) }
    }

    /// Content of `url`, kept under `name`. Without network, the last copy.
    pub fn get(&self, url: &str, name: &str) -> Result<Vec<u8>, DataError> {
        let path = self.dir.join(name);
        let etag_path = path.with_added_extension("etag");
        let copy = std::fs::read(&path).ok();
        if let Some(copy) = &copy
            && age(&path).is_some_and(|a| a < self.fresh)
        {
            return Ok(copy.clone());
        }
        let etag = copy.as_ref().and_then(|_| std::fs::read_to_string(&etag_path).ok());
        match (self.download(url, etag.as_deref()), copy) {
            (Ok(Some((body, validators))), _) => {
                if let Err(e) = write(&path, &body).and_then(|()| write(&etag_path, validators.etag.unwrap_or_default().as_bytes())) {
                    tracing::warn!("cannot keep {name}: {e}");
                }
                Ok(body)
            }
            (Ok(None), Some(copy)) => {
                // Unchanged: young again.
                let touched = std::fs::File::options().append(true).open(&path).and_then(|f| f.set_modified(std::time::SystemTime::now()));
                if let Err(e) = touched {
                    tracing::debug!("{name}: {e}");
                }
                Ok(copy)
            }
            (Ok(None), None) => Err(DataError::Missing(url.to_owned())),
            (Err(e), Some(copy)) => {
                tracing::info!("{name}: last copy used ({e})");
                Ok(copy)
            }
            (Err(e), None) => Err(e),
        }
    }

    /// Drops a copy that cannot be read, to download it again next time.
    pub fn forget(&self, name: &str) {
        let path = self.dir.join(name);
        let _ = std::fs::remove_file(path.with_added_extension("etag"));
        let _ = std::fs::remove_file(path);
    }

    /// `None`: not modified.
    fn download(&self, url: &str, etag: Option<&str>) -> Result<Option<(Vec<u8>, Validators)>, DataError> {
        if self.failures.load(Ordering::Relaxed) >= MAX_FAILURES {
            return Err(DataError::Network(format!("{url}: the server does not answer")));
        }
        let mut request = self.agent.get(url);
        if let Some(etag) = etag.filter(|e| !e.is_empty()) {
            request = request.header("If-None-Match", etag);
        }
        let response = request.call().map_err(|e| {
            self.failures.fetch_add(1, Ordering::Relaxed);
            DataError::Network(format!("{url}: {e}"))
        })?;
        self.failures.store(0, Ordering::Relaxed);
        match response.status().as_u16() {
            304 => Ok(None),
            200 => {
                let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
                let mut body = Vec::new();
                response.into_body().into_with_config().limit(MAX_FILE).reader().read_to_end(&mut body)?;
                Ok(Some((body, Validators { etag, last_modified: None })))
            }
            status => Err(DataError::Http { status, url: url.to_owned() }),
        }
    }
}

fn age(path: &Path) -> Option<Duration> {
    std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_added_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_young_copy_needs_no_network_and_an_old_one_survives_its_absence() {
        let dir = std::env::temp_dir().join(format!("ts-files-{}", std::process::id()));
        write(&dir.join("a.svg"), b"<svg/>").unwrap();
        // Nothing answers there.
        let url = "https://127.0.0.1:9/a.svg";
        let cache = |fresh| FileCache::new(&dir, Duration::from_millis(300), "test", fresh);
        assert_eq!(cache(Duration::from_secs(60)).get(url, "a.svg").unwrap(), b"<svg/>");
        assert_eq!(cache(Duration::ZERO).get(url, "a.svg").unwrap(), b"<svg/>", "offline");
        assert!(cache(Duration::ZERO).get(url, "b.svg").is_err());
        assert!(cache(Duration::ZERO).get("http://127.0.0.1:9/b.svg", "b.svg").is_err(), "https only");
        let c = cache(Duration::from_secs(60));
        c.forget("a.svg");
        assert!(c.get(url, "a.svg").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_silent_server_is_asked_twice_only() {
        // Accepts nothing and answers nothing: each request takes the timeout.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/a", server.local_addr().unwrap());
        let cache = FileCache::new(std::env::temp_dir().join("ts-files-none"), Duration::from_millis(300), "test", Duration::ZERO);
        let start = std::time::Instant::now();
        for i in 0..20 {
            assert!(cache.get(&url, &format!("{i}")).is_err());
        }
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    }
}
