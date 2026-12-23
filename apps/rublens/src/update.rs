//! Background updates: check (periodic or on request) and download of the
//! installer, in advance for the next start or to run it at once.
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
    Check {
        url: String,
        manual: bool,
    },
    /// Download for the next start.
    Stage {
        url: String,
        manifest: Manifest,
        manual: bool,
    },
    /// Download, unless already done, to install now.
    Download {
        url: String,
        manifest: Manifest,
    },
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
    /// Ready for the next start.
    Staged {
        version: String,
        manual: bool,
    },
    StageFailed {
        manual: bool,
        error: String,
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
                let ev = match req {
                    Request::Check { url, manual } => check(&url, manual, &dir),
                    Request::Stage { url, manifest, manual } => stage(&url, &manifest, manual, &dir),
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

fn check(url: &str, manual: bool, dir: &Path) -> Event {
    let current: Version = CURRENT.parse().expect("package version");
    match updater(url).and_then(|u| u.check(current)) {
        Ok(Some(manifest)) => Event::Available { manifest, manual },
        Ok(None) => {
            ts_update::remove_leftovers(dir);
            Event::UpToDate { manual }
        }
        Err(e) => Event::CheckFailed { manual, not_found: e.is_not_found(), error: e.to_string() },
    }
}

fn stage(url: &str, manifest: &Manifest, manual: bool, dir: &Path) -> Event {
    match updater(url).and_then(|u| u.stage(manifest, dir)) {
        Ok(()) => Event::Staged { version: manifest.version.clone(), manual },
        Err(e) => Event::StageFailed { manual, error: e.to_string() },
    }
}

/// Is this the copy put in place by the installer? Its uninstaller is next to
/// it. Any other copy (portable, development) is never updated by itself: the
/// installer would not replace it.
pub fn is_installed_copy() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").exists())
}

/// Starts the installer of the update downloaded during a previous run. `true`:
/// it is running, and the application must exit to be replaced.
pub fn install_staged(dir: &Path) -> bool {
    let current: Version = CURRENT.parse().expect("package version");
    let Some((installer, manifest)) = ts_update::take_staged(dir, current) else { return false };
    match ts_update::start_installer(&installer) {
        Ok(_) => {
            tracing::info!("installer of version {} started, downloaded earlier", manifest.version);
            true
        }
        Err(e) => {
            tracing::warn!("update not installed: {e}");
            false
        }
    }
}

fn download(url: &str, manifest: &Manifest, dir: &Path) -> Event {
    let installer = ts_update::installer_path(dir);
    let current: Version = CURRENT.parse().expect("package version");
    // Taken: whatever happens next, it does not run again at the next start.
    let ready = ts_update::take_staged(dir, current).is_some_and(|(_, m)| m == *manifest);
    let result = if ready {
        Ok(())
    } else {
        ts_update::remove_leftovers(dir);
        updater(url).and_then(|u| u.download(manifest, &installer))
    };
    match result {
        Ok(()) => Event::Downloaded { installer, version: manifest.version.clone() },
        Err(e) => Event::DownloadFailed { error: e.to_string() },
    }
}
