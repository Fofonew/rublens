//! The game's own logs: which mode (PvP, PvE or seasonal PvP) the player picked,
//! and which raid they are in.
//!
//! When the player picks a mode in the main menu, the game writes
//! `Session mode: Regular`, `Pve` or `PvpSeason` to its `application` log.
//! Following that file (read only, a few kilobytes) keeps the prices in the
//! player's mode without any action from them. TarkovMonitor does the same.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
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

/// The game's `Logs` folder: in the folder `chosen` in the settings if it is
/// there, else the one of the game that runs, else of the install used last.
pub fn logs_dir(chosen: &str) -> Option<PathBuf> {
    logs_in(chosen)
        .or_else(|| logs_under(&crate::game::running_game_dir()?))
        .or_else(|| used_last(install_dirs().iter().filter_map(|d| logs_under(d))))
}

/// `Logs` of an install folder. Steam puts the game in a `build` folder.
fn logs_under(install: &Path) -> Option<PathBuf> {
    used_last([install.join("Logs"), install.join("build").join("Logs")].into_iter().filter(|d| d.is_dir()))
}

/// A player who went from the launcher to Steam may have kept both installs.
fn used_last(folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let last_use = |logs: &PathBuf| latest_application_log(logs).and_then(|f| std::fs::metadata(f).ok()?.modified().ok());
    folders.map(|d| (last_use(&d), d)).max_by_key(|(used, _)| *used).map(|(_, d)| d)
}

/// Keeps the `Logs` folder found, and looks again now and then: another install
/// of the game may have been started since.
#[derive(Debug, Default)]
pub struct LogsFolder {
    found: Option<PathBuf>,
    looked: Option<Instant>,
}

impl LogsFolder {
    const AGAIN: Duration = Duration::from_secs(10);

    pub fn get(&mut self, chosen: &str) -> Option<&Path> {
        if self.looked.is_none_or(|t| t.elapsed() >= Self::AGAIN) {
            self.looked = Some(Instant::now());
            let found = logs_dir(chosen);
            if found != self.found {
                tracing::info!("game logs: {found:?}");
                self.found = found;
            }
        }
        self.found.as_deref()
    }

    /// The folder in the settings changed.
    pub fn forget(&mut self) {
        self.looked = None;
    }
}

/// `Logs` folder of a folder typed by the player: the one of the game, or
/// `Logs` itself.
pub fn logs_in(chosen: &str) -> Option<PathBuf> {
    let dir = typed_dir(chosen)?;
    if let Some(logs) = logs_under(&dir) {
        return Some(logs);
    }
    let is_logs = dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Logs"));
    (is_logs && dir.is_dir()).then_some(dir)
}

/// Folder typed or pasted by the player: Explorer copies paths in quotes.
/// `None` if nothing is typed.
pub fn typed_dir(text: &str) -> Option<PathBuf> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '"');
    (!text.is_empty()).then(|| text.into())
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

/// Follows the newest application log: each call gives what the game wrote
/// since the previous one.
#[derive(Debug, Default)]
struct LogTail {
    file: Option<PathBuf>,
    offset: u64,
    modified: Option<SystemTime>,
}

struct Written {
    text: String,
    /// The game was started again: the text is the start of another log.
    new_session: bool,
}

impl LogTail {
    fn read(&mut self, logs: &Path) -> Option<Written> {
        let file = latest_application_log(logs)?;
        let new_session = self.file.as_ref() != Some(&file);
        if new_session {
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
        Some(Written { text: String::from_utf8_lossy(&bytes[..complete]).into_owned(), new_session })
    }
}

/// The raid the player is in, or is loading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Raid {
    /// Map, as the game names it (`bigmap`, or `customs_preset` until the
    /// server is known).
    pub map: String,
    /// Short identifier of the raid, different for each player of it. Unknown
    /// until the server is found, and in offline raids.
    pub id: Option<String>,
    /// Session on the server: its name, its number and its start. Known with
    /// `id`, but nothing in it is about the player.
    pub session: Option<String>,
    /// Local time the loading began (`2026-12-29 10:07`).
    pub since: String,
    /// The player is on the map.
    pub started: bool,
}

/// What one line changes to the raid.
fn follow_raid(raid: &mut Option<Raid>, line: &str) {
    if !line.contains("|application|") {
        return;
    }
    let after = |mark: &str, end: &[char]| -> Option<&str> {
        let (_, rest) = line.split_once(mark)?;
        rest.split(end).next().filter(|v| !v.is_empty())
    };
    if let Some(scene) = after("scene preset path:maps/", &['.', ' ']) {
        let since = line.get(..16).unwrap_or_default().to_owned();
        *raid = Some(Raid { map: scene.to_owned(), id: None, session: None, since, started: false });
    } else if line.contains("|TRACE-NetworkGameCreate profileStatus") {
        if let (Some(raid), Some(location)) = (raid.as_mut(), after("Location: ", &[','])) {
            raid.map = location.to_owned();
            raid.id = after("shortId: ", &['\'', ',', ' ']).map(str::to_owned);
            raid.session = after(" Sid: ", &['\'', ',', ' ']).map(str::to_owned);
        }
    } else if line.contains("|GameStarted:") {
        if let Some(raid) = raid {
            raid.started = true;
        }
    } else if line.contains("|PrepareSelectedProfileLocally ") || line.contains("|CompleteSelectedProfile ") {
        // The game loads the character again when it is back in the menu.
        *raid = None;
    }
}

/// Nothing written for this long: the raid of the log is over. A raid lasts less
/// than an hour, and the game may write nothing until its end.
const RAID_SILENCE: Duration = Duration::from_secs(2 * 3600);

fn is_over(written: SystemTime) -> bool {
    written.elapsed().is_ok_and(|silent| silent > RAID_SILENCE)
}

/// Follows the application log: mode picked by the player, and raid.
#[derive(Debug, Default)]
pub struct GameWatcher {
    tail: LogTail,
    /// Last mode the game reported.
    mode: Option<GameMode>,
    raid: Option<Raid>,
}

impl GameWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads what the game wrote since the last call. Returns the mode when
    /// the game reports one different from the previous report (the first
    /// report included).
    pub fn poll(&mut self, logs: &Path) -> Option<GameMode> {
        let written = self.tail.read(logs);
        // A game closed in a raid never writes the end of it.
        if self.tail.modified.is_some_and(is_over) {
            self.raid = None;
            return last_session_mode(&written?.text).and_then(|m| self.report(m));
        }
        let written = written?;
        if written.new_session {
            self.raid = None;
        }
        for line in written.text.lines() {
            follow_raid(&mut self.raid, line);
        }
        last_session_mode(&written.text).and_then(|m| self.report(m))
    }

    fn report(&mut self, mode: GameMode) -> Option<GameMode> {
        (self.mode.replace(mode) != Some(mode)).then_some(mode)
    }

    /// Mode of the running game, once it reported one.
    pub fn mode(&self) -> Option<GameMode> {
        self.mode
    }

    /// Current raid, as of the last [`poll`](Self::poll). A game that crashed
    /// leaves it as it was: check that the game still runs.
    pub fn raid(&self) -> Option<&Raid> {
        self.raid.as_ref()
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
    fn the_folder_typed_by_the_player_is_understood() {
        let game = std::env::temp_dir().join(format!("ts-game-dir-{}", std::process::id()));
        let logs = game.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        for text in [format!("{}", game.display()), format!(" \"{}\" ", game.display()), format!("{}", logs.display())] {
            assert_eq!(logs_in(&text), Some(logs.clone()), "{text}");
            assert_eq!(logs_dir(&text), Some(logs.clone()));
        }
        let missing = format!("{}", game.join("missing").display());
        for text in ["", "  ", "\"\"", &missing] {
            assert_eq!(logs_in(text), None, "{text}");
            assert_eq!(logs_dir(text), logs_dir(""), "found automatically");
        }
        let _ = std::fs::remove_dir_all(game);
    }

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

        let mut w = GameWatcher::new();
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

    /// Lines of a real raid, without the identifiers.
    const RAID: &str = "\
2026-12-29 10:06:38.120|1.4.0.1.49629|Info|application|CompleteSelectedProfile ProfileId:a AccountId:1
2026-12-29 10:07:21.140|1.4.0.1.49629|Info|application|scene preset path:maps/sandbox_preset.bundle rcid:sandbox.scenespreset.asset
2026-12-29 10:07:46.786|1.4.0.1.49629|Debug|application|TRACE-NetworkGameCreate profileStatus: 'Profileid: a, Status: Busy, RaidMode: Online, Ip: 0.0.0.0, Port: 1, Location: Sandbox_high, Sid: s, GameMode: deathmatch, shortId: 503ZMV'
2026-12-29 10:18:21.772|1.4.0.1.49629|Info|application|GameStarted:632.49(632.49) real:661.56(661.56) diff:29.07
2026-12-29 10:21:57.000|1.4.0.1.49629|Info|application|PrepareSelectedProfileLocally ProfileId:a AccountId:1
";

    #[test]
    fn a_raid_is_followed_from_the_loading_to_the_menu() {
        let mut raid = None;
        let mut states = Vec::new();
        for line in RAID.lines() {
            follow_raid(&mut raid, line);
            states.push(raid.clone());
        }
        assert_eq!(states[0], None);
        let loading = Raid { map: "sandbox_preset".into(), id: None, session: None, since: "2026-12-29 10:07".into(), started: false };
        assert_eq!(states[1], Some(loading.clone()));
        let found = Raid { map: "Sandbox_high".into(), id: Some("503ZMV".into()), session: Some("s".into()), ..loading };
        assert_eq!(states[2], Some(found.clone()), "the server gives the exact map");
        assert_eq!(states[3], Some(Raid { started: true, ..found }));
        assert_eq!(states[4], None, "back in the menu");
    }

    #[test]
    fn the_install_used_last_is_followed() {
        let root = std::env::temp_dir().join(format!("ts-installs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let hours_ago = |h: u64| SystemTime::now() - Duration::from_secs(h * 3600);
        let log = |install: &str, hours: u64| {
            let session = root.join(install).join("Logs/log_1");
            std::fs::create_dir_all(&session).unwrap();
            let file = session.join("1 application_000.log");
            // In a raid, never seen to end.
            std::fs::write(&file, RAID.lines().take(4).map(|l| format!("{l}\n")).collect::<String>()).unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(hours_ago(hours)).unwrap();
            file
        };
        let launcher = log("launcher", 24 * 20);
        log("steam/build", 1);
        let logs = |install: &str| logs_under(&root.join(install));
        assert_eq!(logs("steam"), Some(root.join("steam").join("build").join("Logs")));
        assert_eq!(logs_in(root.join("steam").to_str().unwrap()), logs("steam"));
        let both = [logs("launcher").unwrap(), logs("steam").unwrap()];
        assert_eq!(used_last(both.clone().into_iter()), logs("steam"), "the launcher one is no longer used");
        assert_eq!(used_last(both.into_iter().rev()), logs("steam"));

        let raid = |install: &str| {
            let mut w = GameWatcher::new();
            w.poll(&logs(install).unwrap());
            w.raid().map(|r| r.map.clone())
        };
        assert_eq!(raid("launcher"), None, "a raid of three weeks ago");
        assert_eq!(raid("steam").as_deref(), Some("Sandbox_high"), "the game writes nothing during a raid");
        // The log grows old while it is followed.
        let mut w = GameWatcher::new();
        std::fs::File::options().write(true).open(&launcher).unwrap().set_modified(hours_ago(1)).unwrap();
        w.poll(&logs("launcher").unwrap());
        assert!(w.raid().is_some());
        std::fs::File::options().write(true).open(&launcher).unwrap().set_modified(hours_ago(3)).unwrap();
        w.poll(&logs("launcher").unwrap());
        assert!(w.raid().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Replays the logs of this machine:
    /// `cargo test -p ts-platform real_raids -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the game"]
    fn real_raids() {
        let logs = logs_dir("").expect("game not installed");
        let (mut loaded, mut started, mut ended, mut overlaps) = (0, 0, 0, 0);
        for session in std::fs::read_dir(logs).unwrap().flatten() {
            let Some(log) = std::fs::read_dir(session.path())
                .ok()
                .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.to_string_lossy().contains(" application")))
            else {
                continue;
            };
            let mut raid: Option<Raid> = None;
            for line in String::from_utf8_lossy(&std::fs::read(log).unwrap()).lines() {
                let before = raid.clone();
                follow_raid(&mut raid, line);
                match (&before, &raid) {
                    (None, Some(_)) => loaded += 1,
                    (Some(b), Some(a)) if a.since != b.since || (b.started && !a.started) => {
                        loaded += 1;
                        overlaps += usize::from(b.started);
                    }
                    (Some(b), Some(a)) if a.started && !b.started => started += 1,
                    (Some(b), None) => ended += usize::from(b.started),
                    _ => {}
                }
            }
        }
        println!("{loaded} raids loaded, {started} started, {ended} back in the menu, {overlaps} not closed before the next");
        assert!(started > 0);
        assert_eq!(overlaps, 0);
    }
}
