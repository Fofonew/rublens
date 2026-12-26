//! The game's own logs: which mode (PvP, PvE or seasonal PvP) the player picked.
//!
//! When the player picks a mode in the main menu, the game writes
//! `Session mode: Regular`, `Pve` or `PvpSeason` to its `application` log.
//! Following that file (read only, a few kilobytes) keeps the prices in the
//! player's mode without any action from them. TarkovMonitor does the same.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use ts_core::GameMode;

/// At most this much of a log is read at once: the mode line is short and
/// recent, the rest is skipped.
const MAX_READ: u64 = 4 * 1024 * 1024;

/// Mode of a log line, if it is a "Session mode" line about a known mode
/// (others are ignored). The seasonal names are those TarkovMonitor accepts.
pub fn session_mode(line: &str) -> Option<GameMode> {
    let (_, rest) = line.split_once("Session mode: ")?;
    let mode = rest.split(|c: char| c.is_whitespace() || c == '|').next()?;
    match mode.to_ascii_lowercase().as_str() {
        "pve" => Some(GameMode::Pve),
        "regular" | "pvp" => Some(GameMode::Regular),
        "pvpseason" | "seasonal" | "szn" => Some(GameMode::Season),
        _ => None,
    }
}

/// Last mode named in `text`.
pub fn last_session_mode(text: &str) -> Option<GameMode> {
    text.lines().rev().find_map(session_mode)
}

/// The game's `Logs` folder, from its install location (launcher or Steam).
pub fn logs_dir() -> Option<PathBuf> {
    install_dirs().into_iter().map(|d| d.join("Logs")).find(|d| d.is_dir())
}

/// Newest `application` log under `logs` (one folder per game session).
pub fn latest_application_log(logs: &Path) -> Option<PathBuf> {
    let newest = |dir: &Path, keep: &dyn Fn(&Path) -> bool| {
        std::fs::read_dir(dir)
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| keep(p))
            .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
            .max_by_key(|(t, _)| *t)
            .map(|(_, p)| p)
    };
    let session = newest(logs, &|p| p.is_dir())?;
    newest(&session, &|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        name.contains("application") && name.ends_with(".log")
    })
}

/// Follows the newest application log and reports mode changes.
#[derive(Debug, Default)]
pub struct ModeWatcher {
    file: Option<PathBuf>,
    offset: u64,
    modified: Option<SystemTime>,
    /// Last mode the game reported.
    mode: Option<GameMode>,
}

impl ModeWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads what the game wrote since the last call. Returns the mode when
    /// the game reports one different from the previous report (the first
    /// report included).
    pub fn poll(&mut self, logs: &Path) -> Option<GameMode> {
        let file = latest_application_log(logs)?;
        if self.file.as_ref() != Some(&file) {
            // New game session: a new file, read from its start.
            self.file = Some(file.clone());
            self.offset = 0;
            self.modified = None;
        }
        let meta = std::fs::metadata(&file).ok()?;
        let modified = meta.modified().ok();
        if modified.is_some() && modified == self.modified && meta.len() == self.offset {
            return None;
        }
        self.modified = modified;
        if meta.len() < self.offset {
            self.offset = 0; // file replaced
        }
        let start = self.offset.max(meta.len().saturating_sub(MAX_READ));
        let mut f = std::fs::File::open(&file).ok()?;
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        f.take(MAX_READ).read_to_end(&mut bytes).ok()?;
        // Only whole lines: a line being written is read next time.
        let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.offset = start + complete as u64;
        let found = last_session_mode(&String::from_utf8_lossy(&bytes[..complete]))?;
        (self.mode.replace(found) != Some(found)).then_some(found)
    }
}

/// Install folders of the game: launcher (registry), then Steam libraries.
fn install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\";
        for key in ["EscapeFromTarkov", "Steam App 3932890"] {
            if let Some(d) = registry::local_machine_string(&format!("{UNINSTALL}{key}"), "InstallLocation") {
                dirs.push(PathBuf::from(d));
            }
        }
    }
    dirs
}

#[cfg(windows)]
mod registry {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegGetValueW};
    use windows::core::HSTRING;

    /// A string value under HKLM, in the 32-bit view then the 64-bit one.
    pub fn local_machine_string(key: &str, value: &str) -> Option<String> {
        let (key, value) = (HSTRING::from(key), HSTRING::from(value));
        [RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY]
            .into_iter()
            .find_map(|view| {
                let mut buf = [0u16; 1024];
                let mut size = std::mem::size_of_val(&buf) as u32;
                let flags = RRF_RT_REG_SZ | view;
                let err =
                    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, &value, flags, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
                (err == ERROR_SUCCESS).then(|| {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    String::from_utf16_lossy(&buf[..len]).trim().to_owned()
                })
            })
            .filter(|s| !s.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mode_lines_of_the_game() {
        assert_eq!(session_mode("2026-12-19 18:27:31.630|1.3.5.1.49322|Info|application|Session mode: Regular"), Some(GameMode::Regular));
        assert_eq!(session_mode("2026-12-19 18:27:31.630|1.3.5.1.49322|Info|application|Session mode: Pve"), Some(GameMode::Pve));
        assert_eq!(session_mode("…|application|Session mode: PvpSeason"), Some(GameMode::Season));
        assert_eq!(session_mode("…|application|Session mode: SomethingNew"), None);
        assert_eq!(session_mode("…|application|SelectProfile ProfileId:x"), None);
        let log = "a|Session mode: Regular\nb|other\nc|Session mode: Pve\nd|other\n";
        assert_eq!(last_session_mode(log), Some(GameMode::Pve));
    }

    #[test]
    fn follows_the_newest_log_and_reports_changes_once() {
        let root = std::env::temp_dir().join(format!("ts-game-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let session = root.join("log_2026.12.19_18-27-21_1.3.5.1.49322");
        std::fs::create_dir_all(&session).unwrap();
        let log = session.join("2026.12.19_18-27-21_1.3.5.1.49322 application_000.log");
        std::fs::write(session.join("2026.12.19_18-27-21_1.3.5.1.49322 backend_000.log"), "x|Session mode: Pve\n").unwrap();
        std::fs::write(&log, "t|Info|application|Session mode: Regular\n").unwrap();

        let mut w = ModeWatcher::new();
        assert_eq!(w.poll(&root), Some(GameMode::Regular), "first report");
        assert_eq!(w.poll(&root), None, "nothing new");

        // The player switches to PvE; a half-written line waits.
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        std::io::Write::write_all(&mut f, b"t|Info|application|Session mode: Pve\nt|Info|appli").unwrap();
        drop(f);
        assert_eq!(w.poll(&root), Some(GameMode::Pve));
        // The same mode again is not a change.
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        std::io::Write::write_all(&mut f, b"cation|Session mode: Pve\n").unwrap();
        drop(f);
        assert_eq!(w.poll(&root), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
