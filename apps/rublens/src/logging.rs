//! Journal dans un fichier (et la console si demandé).

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::Level;
use tracing_subscriber::fmt::writer::MakeWriterExt;

/// Au-delà, le journal est renommé en `.old.log` au démarrage.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Installe le journal ; renvoie le chemin du fichier s'il a pu être ouvert.
/// Niveau `INFO`, ou `DEBUG` si la variable `TS_DEBUG` est définie.
pub fn init(dir: &Path, console: bool) -> Option<PathBuf> {
    let path = dir.join("rublens.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, dir.join("rublens.old.log"));
    }
    let level = if std::env::var_os("TS_DEBUG").is_some() { Level::DEBUG } else { Level::INFO };
    let builder = tracing_subscriber::fmt().with_max_level(level).with_target(false).with_ansi(false);
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) if console => {
            builder.with_writer(Mutex::new(file).and(std::io::stderr)).init();
            Some(path)
        }
        Ok(file) => {
            builder.with_writer(Mutex::new(file)).init();
            Some(path)
        }
        Err(_) => {
            builder.with_writer(std::io::stderr).init();
            None
        }
    }
}
