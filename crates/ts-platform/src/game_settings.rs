//! Lecture des fichiers de réglages du jeu.
//!
//! Le jeu enregistre ses réglages en JSON (malgré l'extension `.ini`) dans
//! `%APPDATA%\Battlestate Games\Escape from Tarkov\Settings\` :
//! - `Game.ini` → `"Language": "fr"` : **langue réelle du jeu** ;
//! - `Graphics.ini` → `DisplaySettings.FullScreenMode`, `Resolution`, `Display`.
//!
//! Lecture seule et tolérante : si un fichier ou un champ manque (format
//! modifié par un patch…), la valeur correspondante vaut `None` et l'appelant
//! se rabat sur une autre source (réglage manuel, langue du système).

use serde::Serialize;
use std::path::{Path, PathBuf};
use ts_core::Locale;

/// Mode d'affichage Unity (`UnityEngine.FullScreenMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FullScreenMode {
    /// Plein écran exclusif : **l'overlay ne peut pas s'afficher par-dessus**.
    Exclusive,
    /// Fenêtré sans bordure (recommandé).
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

    /// L'overlay peut-il s'afficher au-dessus du jeu dans ce mode ?
    pub fn overlay_compatible(self) -> bool {
        self != FullScreenMode::Exclusive
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GameSettingsInfo {
    /// Code de langue brut tel qu'écrit par le jeu.
    pub language_code: Option<String>,
    pub language: Option<Locale>,
    pub fullscreen_mode: Option<FullScreenMode>,
    pub resolution: Option<(u32, u32)>,
    /// Indice de l'écran choisi dans le jeu.
    pub display_index: Option<u32>,
}

/// Dossier des réglages du jeu.
pub fn settings_dir() -> Option<PathBuf> {
    let base = directories::BaseDirs::new()?;
    // `config_dir` = %APPDATA% (Roaming) sous Windows.
    Some(base.config_dir().join("Battlestate Games").join("Escape from Tarkov").join("Settings"))
}

/// Lit les réglages du jeu sur cette machine.
pub fn read() -> GameSettingsInfo {
    match settings_dir() {
        Some(dir) => read_from(&dir),
        None => GameSettingsInfo::default(),
    }
}

/// Lit les réglages depuis un dossier donné (utile pour les tests).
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

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str(text) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::debug!("réglages du jeu illisibles ({}) : {e}", path.display());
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
