//! Background updates: check (periodic or on request) and installation,
//! always at the user's request.
//!
//! Network access and file writes run on a separate thread. The main loop only
//! sends requests and receives events.

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::PathBuf;
use std::time::Duration;
use ts_update::{Manifest, Updater, Version};

/// Version of the running executable.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const TIMEOUT: Duration = Duration::from_secs(20);

pub enum Request {
    Check { url: String, manual: bool },
    Install { url: String, manifest: Manifest },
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
    /// New version in place: it still has to be started.
    Installed {
        exe: PathBuf,
        version: String,
    },
    InstallFailed {
        error: String,
    },
}

pub struct UpdateWorker {
    requests: Sender<Request>,
    events: Receiver<Event>,
}

impl UpdateWorker {
    pub fn start() -> Self {
        let (requests, rx) = unbounded::<Request>();
        let (tx, events) = unbounded();
        let spawned = std::thread::Builder::new().name("ts-update".into()).spawn(move || {
            for req in rx {
                let ev = match req {
                    Request::Check { url, manual } => check(&url, manual),
                    Request::Install { url, manifest } => install(&url, &manifest),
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

fn install(url: &str, manifest: &Manifest) -> Event {
    let run = || -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| format!("executable not found: {e}"))?;
        let staging = ts_update::staging_path(&exe);
        updater(url).and_then(|u| u.download(manifest, &staging)).map_err(|e| e.to_string())?;
        ts_update::replace_executable(&exe, &staging).map_err(|e| {
            let _ = std::fs::remove_file(&staging);
            e.to_string()
        })?;
        Ok(exe)
    };
    match run() {
        Ok(exe) => Event::Installed { exe, version: manifest.version.clone() },
        Err(error) => Event::InstallFailed { error },
    }
}
