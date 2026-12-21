//! Application file locations.
//!
//! - **Installed mode** (default): configuration in `%APPDATA%\Rublens`,
//!   cache and logs in `%LOCALAPPDATA%\Rublens`.
//! - **Next to the executable**, in a `data` folder, if the `TS_PORTABLE=1`
//!   environment variable is set: for the development tools and the tests,
//!   which must not touch the user's files.
//!
//! The application used to be called "Tarkov Scanner": [`migrate_legacy`]
//! takes over its old folders on first launch.

use std::path::{Path, PathBuf};

const APP_DIR_NAME: &str = "Rublens";
/// Folder name before the application was renamed.
const LEGACY_DIR_NAME: &str = "TarkovScanner";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub portable: bool,
    pub config_file: PathBuf,
    pub cache_dir: PathBuf,
    pub logs_dir: PathBuf,
    /// Old folders taken over by [`AppPaths::resolve`], for the log.
    pub migrated: Vec<Migration>,
}

impl AppPaths {
    /// Finds the locations for the mode (installed or portable), without
    /// moving anything: for the tools (test bench, collector).
    pub fn resolve() -> std::io::Result<AppPaths> {
        Self::resolve_inner(false)
    }

    /// Like [`AppPaths::resolve`], but first takes over the folders of the
    /// old name in installed mode. Reserved for the application itself.
    pub fn resolve_migrating() -> std::io::Result<AppPaths> {
        Self::resolve_inner(true)
    }

    fn resolve_inner(migrate: bool) -> std::io::Result<AppPaths> {
        if let Some(dir) = portable_root() {
            return Ok(AppPaths::under(&dir.join("data"), true));
        }
        let migrated = if migrate { migrate_legacy() } else { Vec::new() };
        let dirs = directories::ProjectDirs::from("", "", APP_DIR_NAME)
            .ok_or_else(|| std::io::Error::other("cannot determine the user folder"))?;
        Ok(AppPaths {
            portable: false,
            config_file: dirs.config_dir().join("config.toml"),
            cache_dir: dirs.cache_dir().to_path_buf(),
            logs_dir: dirs.data_local_dir().join("logs"),
            migrated,
        })
    }

    /// All files under one root (portable mode, tests).
    pub fn under(root: &Path, portable: bool) -> AppPaths {
        AppPaths {
            portable,
            config_file: root.join("config.toml"),
            cache_dir: root.join("cache"),
            logs_dir: root.join("logs"),
            migrated: Vec::new(),
        }
    }

    /// Name of a single-instance lock. A development copy has its own, so that
    /// it runs next to the installed application.
    pub fn lock_name(&self, base: &str) -> String {
        if self.portable { format!("{base}-dev") } else { base.to_owned() }
    }

    /// Creates the needed folders.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        if let Some(parent) = self.config_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }
}

fn portable_root() -> Option<PathBuf> {
    let forced = std::env::var("TS_PORTABLE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if !forced {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// Outcome of taking over an old folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// Folder moved as is.
    Moved { from: PathBuf, to: PathBuf },
    /// Move impossible (files held open by the old version): only the
    /// configuration was copied, the cache rebuilds itself.
    ConfigCopied { from: PathBuf, to: PathBuf, error: String },
    /// Nothing could be taken over.
    Failed { from: PathBuf, error: String },
}

/// Takes over the folders of the old name (`%APPDATA%\TarkovScanner`,
/// `%LOCALAPPDATA%\TarkovScanner`) if they exist and the new ones do not exist
/// yet. Called by [`AppPaths::resolve_migrating`]. Never makes startup fail:
/// the result goes to the log.
fn migrate_legacy() -> Vec<Migration> {
    let Some(base) = directories::BaseDirs::new() else { return Vec::new() };
    let mut roots = vec![base.config_dir().to_path_buf()];
    if base.data_local_dir() != base.config_dir() {
        roots.push(base.data_local_dir().to_path_buf());
    }
    roots.iter().filter_map(|root| migrate_dir(&root.join(LEGACY_DIR_NAME), &root.join(APP_DIR_NAME))).collect()
}

/// Moves `old` to `new`. If the move fails, copies at least
/// `config/config.toml`. `None` when there is nothing to do.
fn migrate_dir(old: &Path, new: &Path) -> Option<Migration> {
    if !old.is_dir() || new.exists() {
        return None;
    }
    let error = match std::fs::rename(old, new) {
        Ok(()) => return Some(Migration::Moved { from: old.to_path_buf(), to: new.to_path_buf() }),
        Err(e) => e.to_string(),
    };
    let config = Path::new("config").join("config.toml");
    if !old.join(&config).is_file() {
        return Some(Migration::Failed { from: old.to_path_buf(), error });
    }
    let copied = new
        .join(&config)
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::copy(old.join(&config), new.join(&config)));
    Some(match copied {
        Ok(_) => Migration::ConfigCopied { from: old.to_path_buf(), to: new.to_path_buf(), error },
        Err(e) => Migration::Failed { from: old.to_path_buf(), error: format!("{error}; copy: {e}") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ts-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn legacy_folder_is_moved_once() {
        let d = scratch("move");
        let (old, new) = (d.join("TarkovScanner"), d.join("Rublens"));
        std::fs::create_dir_all(old.join("config")).unwrap();
        std::fs::write(old.join("config").join("config.toml"), "x = 1").unwrap();
        assert_eq!(migrate_dir(&old, &new), Some(Migration::Moved { from: old.clone(), to: new.clone() }));
        assert_eq!(std::fs::read_to_string(new.join("config").join("config.toml")).unwrap(), "x = 1");
        assert!(!old.exists());
        // Already done, or nothing to take over: no effect.
        assert_eq!(migrate_dir(&old, &new), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_existing_new_folder_is_never_overwritten() {
        let d = scratch("keep");
        let (old, new) = (d.join("TarkovScanner"), d.join("Rublens"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("mine"), "new").unwrap();
        assert_eq!(migrate_dir(&old, &new), None);
        assert!(old.exists());
        assert_eq!(std::fs::read_to_string(new.join("mine")).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn under_root_layout() {
        let p = AppPaths::under(Path::new("C:/x"), true);
        assert!(p.portable);
        assert_eq!(p.lock_name("Rublens"), "Rublens-dev");
        // The installer waits for this exact name (installer/rublens.iss).
        assert_eq!(AppPaths::under(Path::new("C:/x"), false).lock_name("Rublens"), "Rublens");
        assert_eq!(p.config_file, Path::new("C:/x").join("config.toml"));
        assert_eq!(p.cache_dir, Path::new("C:/x").join("cache"));
    }
}
