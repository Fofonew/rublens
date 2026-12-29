//! Reading of the game's settings files.
//!
//! The game stores its settings as JSON (despite the `.ini` extension) in
//! `%APPDATA%\Battlestate Games\Escape from Tarkov\Settings\`:
//! - `Game.ini` → `"Language": "fr"`: **actual game language**;
//! - `Graphics.ini` → `DisplaySettings.FullScreenMode`, `Resolution`, `Display`.
//!
//! Read-only and tolerant: if a file or a field is missing (format changed by
//! a patch…), the matching value is `None` and the caller falls back to
//! another source (manual setting, system language).

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use ts_core::Locale;

/// Unity display mode (`UnityEngine.FullScreenMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FullScreenMode {
    /// Exclusive fullscreen: **the overlay cannot show on top of it**.
    Exclusive,
    /// Borderless windowed (recommended).
    Borderless,
    MaximizedWindow,
    Windowed,
}

impl FullScreenMode {
    fn from_unity(v: i64) -> Option<Self> {
        match v {
            0 => Some(FullScreenMode::Exclusive),
            1 => Some(FullScreenMode::Borderless),
            2 => Some(FullScreenMode::MaximizedWindow),
            3 => Some(FullScreenMode::Windowed),
            _ => None,
        }
    }

    /// Can the overlay show on top of the game in this mode?
    pub fn overlay_compatible(self) -> bool {
        self != FullScreenMode::Exclusive
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GameSettingsInfo {
    /// Raw language code as written by the game.
    pub language_code: Option<String>,
    pub language: Option<Locale>,
    pub fullscreen_mode: Option<FullScreenMode>,
    pub resolution: Option<(u32, u32)>,
    /// Index of the monitor chosen in the game.
    pub display_index: Option<u32>,
}

/// Folder of the game settings.
pub fn settings_dir() -> Option<PathBuf> {
    let base = directories::BaseDirs::new()?;
    // `config_dir` = %APPDATA% (Roaming) on Windows.
    Some(base.config_dir().join("Battlestate Games").join("Escape from Tarkov").join("Settings"))
}

/// Reads the game settings on this machine.
pub fn read() -> GameSettingsInfo {
    match settings_dir() {
        Some(dir) => read_from(&dir),
        None => GameSettingsInfo::default(),
    }
}

/// Reads the settings from a given folder (useful for tests).
pub fn read_from(dir: &Path) -> GameSettingsInfo {
    let mut info = GameSettingsInfo::default();
    if let Some(game) = read_json(&dir.join("Game.ini")) {
        parse_game(&game, &mut info);
    }
    if let Some(gfx) = read_json(&dir.join("Graphics.ini")) {
        parse_graphics(&gfx, &mut info);
    }
    info
}

/// Follows the language of the game: it can be changed without restarting it,
/// and the game writes its settings at once.
#[derive(Debug, Default)]
pub struct LanguageWatcher {
    read_at: Option<SystemTime>,
}

impl LanguageWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Language in the settings of the game, when the file changed since the
    /// last call. A file caught while it is written is read again next time.
    pub fn poll(&mut self, dir: &Path) -> Option<Locale> {
        let modified = std::fs::metadata(dir.join("Game.ini")).and_then(|m| m.modified()).ok()?;
        if self.read_at == Some(modified) {
            return None;
        }
        let mut info = GameSettingsInfo::default();
        parse_game(&read_json(&dir.join("Game.ini"))?, &mut info);
        self.read_at = Some(modified);
        info.language
    }
}

/// Follows the size the game draws at, which can be smaller than its window.
#[derive(Debug, Default)]
pub struct ResolutionWatcher {
    read_at: Option<SystemTime>,
    size: Option<(u32, u32)>,
}

impl ResolutionWatcher {
    /// Size in the settings of the game, read again when the file changes.
    pub fn poll(&mut self, dir: &Path) -> Option<(u32, u32)> {
        let file = dir.join("Graphics.ini");
        let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if modified != self.read_at
            && let Some(json) = read_json(&file)
        {
            let mut info = GameSettingsInfo::default();
            parse_graphics(&json, &mut info);
            (self.read_at, self.size) = (modified, info.resolution);
        }
        self.size
    }
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str(text) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::debug!("unreadable game settings ({}): {e}", path.display());
            None
        }
    }
}

fn parse_game(v: &serde_json::Value, info: &mut GameSettingsInfo) {
    if let Some(code) = v.get("Language").and_then(|l| l.as_str()) {
        info.language = Locale::from_tag(code);
        info.language_code = Some(code.to_owned());
    }
}

fn parse_graphics(v: &serde_json::Value, info: &mut GameSettingsInfo) {
    let Some(display) = v.get("DisplaySettings") else { return };
    info.fullscreen_mode = display.get("FullScreenMode").and_then(|m| m.as_i64()).and_then(FullScreenMode::from_unity);
    info.display_index = display.get("Display").and_then(|d| d.as_u64()).map(|d| d as u32);
    if let Some(res) = display.get("Resolution") {
        let w = res.get("Width").and_then(|x| x.as_u64());
        let h = res.get("Height").and_then(|x| x.as_u64());
        if let (Some(w), Some(h)) = (w, h) {
            info.resolution = Some((w as u32, h as u32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_world_samples() {
        let dir = std::env::temp_dir().join(format!("ts-game-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Game.ini"), "\u{feff}{\"Version\":1,\"Language\":\"fr\",\"FieldOfView\":75}").unwrap();
        std::fs::write(
            dir.join("Graphics.ini"),
            r#"{"DisplaySettings":{"Display":0,"FullScreenMode":1,"Resolution":{"Width":3440,"Height":1440}}}"#,
        )
        .unwrap();
        let info = read_from(&dir);
        assert_eq!(info.language, Some(Locale::Fr));
        assert_eq!(info.fullscreen_mode, Some(FullScreenMode::Borderless));
        assert_eq!(info.resolution, Some((3440, 1440)));
        assert_eq!(info.display_index, Some(0));
    }

    #[test]
    fn the_size_of_the_game_is_followed() {
        let dir = std::env::temp_dir().join(format!("ts-game-size-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |w: u32, at: u64| {
            let file = dir.join("Graphics.ini");
            std::fs::write(&file, format!(r#"{{"DisplaySettings":{{"Resolution":{{"Width":{w},"Height":1440}}}}}}"#)).unwrap();
            let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        };
        let mut watcher = ResolutionWatcher::default();
        assert_eq!(watcher.poll(&dir), None);
        write(2560, 1000);
        assert_eq!(watcher.poll(&dir), Some((2560, 1440)));
        assert_eq!(watcher.poll(&dir), Some((2560, 1440)), "kept between two changes");
        write(3440, 2000);
        assert_eq!(watcher.poll(&dir), Some((3440, 1440)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_language_changed_in_game_is_seen() {
        let dir = std::env::temp_dir().join(format!("ts-game-language-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = SystemTime::now();
        // Dated by hand: two writes can share the same instant.
        let write = |text: &str, second: u64| {
            let path = dir.join("Game.ini");
            std::fs::write(&path, text).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(start + std::time::Duration::from_secs(second)).unwrap();
        };
        let mut watcher = LanguageWatcher::new();
        write(r#"{"Language":"en"}"#, 1);
        assert_eq!(watcher.poll(&dir), Some(Locale::En));
        assert_eq!(watcher.poll(&dir), None, "nothing new");
        write(r#"{"Langu"#, 2);
        assert_eq!(watcher.poll(&dir), None, "being written");
        write(r#"{"Language":"fr"}"#, 2);
        assert_eq!(watcher.poll(&dir), Some(Locale::Fr));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(watcher.poll(&dir), None);
    }

    #[test]
    fn missing_or_garbage_files_give_nothing() {
        let dir = std::env::temp_dir().join(format!("ts-game-settings-missing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Game.ini"), "not json at all").unwrap();
        assert_eq!(read_from(&dir), GameSettingsInfo::default());
    }

    #[test]
    fn exclusive_fullscreen_is_flagged() {
        assert!(!FullScreenMode::Exclusive.overlay_compatible());
        assert!(FullScreenMode::Borderless.overlay_compatible());
    }
}
