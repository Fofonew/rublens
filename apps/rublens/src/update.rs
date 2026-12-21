//! Background updates: check (periodic or on request) and download of the
//! installer, always at the user's request.
//!
//! Network access and file writes run on a separate thread. The main loop only
//! sends requests and receives events.

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ts_update::{Manifest, Updater, Version};

/// Version of the running executable.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const TIMEOUT: Duration = Duration::from_secs(20);

pub enum Request {
    Check { url: String, manual: bool },
    Download { url: String, manifest: Manifest },
}

pub enum Event {
    Available {
        manifest: Manifest,
        manual: bool,
    },
    UpToDate {
        manual: bool,
    },
    /// `not_found`: no release published at this address.
    CheckFailed {
        manual: bool,
        error: String,
        not_found: bool,
    },
    /// Installer downloaded and checked: it still has to be started.
    Downloaded {
        installer: PathBuf,
        version: String,
    },
    DownloadFailed {
        error: String,
    },
}

pub struct UpdateWorker {
    requests: Sender<Request>,
    events: Receiver<Event>,
}

impl UpdateWorker {
    /// `dir`: folder of the downloaded installer.
    pub fn start(dir: PathBuf) -> Self {
        let (requests, rx) = unbounded::<Request>();
        let (tx, events) = unbounded();
        let spawned = std::thread::Builder::new().name("ts-update".into()).spawn(move || {
            for req in rx {
                // Not at startup: right after an update, its installer is still
                // running.
                ts_update::remove_leftovers(&dir);
                let ev = match req {
                    Request::Check { url, manual } => check(&url, manual),
                    Request::Download { url, manifest } => download(&url, &manifest, &dir),
                };
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("updates unavailable: {e}");
        }
        UpdateWorker { requests, events }
    }

    pub fn send(&self, req: Request) {
        let _ = self.requests.send(req);
    }

    pub fn events(&self) -> &Receiver<Event> {
        &self.events
    }
}

fn updater(url: &str) -> Result<Updater, ts_update::UpdateError> {
    Updater::new(url, &ts_data::default_user_agent(), TIMEOUT)
}

fn check(url: &str, manual: bool) -> Event {
    let current: Version = CURRENT.parse().expect("package version");
    match updater(url).and_then(|u| u.check(current)) {
        Ok(Some(manifest)) => Event::Available { manifest, manual },
        Ok(None) => Event::UpToDate { manual },
        Err(e) => Event::CheckFailed { manual, not_found: e.is_not_found(), error: e.to_string() },
    }
}

fn download(url: &str, manifest: &Manifest, dir: &Path) -> Event {
    let installer = ts_update::installer_path(dir);
    match updater(url).and_then(|u| u.download(manifest, &installer)) {
        Ok(()) => Event::Downloaded { installer, version: manifest.version.clone() },
        Err(e) => Event::DownloadFailed { error: e.to_string() },
    }
}
