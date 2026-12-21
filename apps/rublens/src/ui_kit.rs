//! What the application's egui windows (settings, ammo chart) share: colors,
//! fonts, and the shortcuts read from egui events.

use eframe::egui::{self, Color32, Stroke};
use ts_config::Hotkey;

pub const GOLD: Color32 = Color32::from_rgb(0xE2, 0xBC, 0x62);

/// Icon of the windows (title bar, taskbar): the one of the notification area.
pub fn window_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    match ts_overlay::app_icon(SIZE, &ts_overlay::Style::default()) {
        Ok(rgba) => egui::IconData { rgba, width: SIZE, height: SIZE },
        Err(e) => {
            tracing::warn!("window icon unavailable: {e}");
            egui::IconData::default()
        }
    }
}

/// System fonts added to egui's own:
/// - Segoe UI first (the card's font), for the ruble sign (₽);
/// - Segoe UI Symbol as the last fallback, for the arrows and pictograms
///   (↖, ⚠…) that no other font has.
///
/// A missing font is reported and skipped: egui keeps its own fonts.
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from).join("Fonts");
    for (file, name, first) in [("segoeui.ttf", "segoe-ui", true), ("seguisym.ttf", "segoe-ui-symbol", false)] {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                let proportional = fonts.families.entry(egui::FontFamily::Proportional).or_default();
                if first {
                    proportional.insert(0, name.to_owned());
                } else {
                    proportional.push(name.to_owned());
                }
                fonts.families.entry(egui::FontFamily::Monospace).or_default().push(name.to_owned());
            }
            Err(e) => tracing::warn!("font {file} not found ({e}): some symbols will show as squares"),
        }
    }
    fonts
}

pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.selection.bg_fill = Color32::from_rgb(0x6B, 0x5A, 0x2E);
    v.selection.stroke = Stroke::new(1.0, GOLD);
    v.hyperlink_color = GOLD;
    v.panel_fill = Color32::from_rgb(0x16, 0x18, 0x19);
    v.window_fill = Color32::from_rgb(0x16, 0x18, 0x19);
    v
}

/// Shortcut pressed in `ev` (key or mouse button), if it is one. Key repeats
/// do not count.
pub fn event_hotkey(ev: &egui::Event) -> Option<Hotkey> {
    let (name, modifiers) = match ev {
        egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => (key_name(*key)?, modifiers),
        egui::Event::PointerButton { button, pressed: true, modifiers, .. } => {
            let name = match button {
                egui::PointerButton::Primary => "MouseLeft",
                egui::PointerButton::Secondary => "MouseRight",
                egui::PointerButton::Middle => "MouseMiddle",
                egui::PointerButton::Extra1 => "MouseX1",
                egui::PointerButton::Extra2 => "MouseX2",
            };
            (name.to_owned(), modifiers)
        }
        _ => return None,
    };
    format!("{}{name}", mods(*modifiers)).parse().ok()
}

/// "Ctrl+Shift+" from the modifier state.
fn mods(m: egui::Modifiers) -> String {
    let mut s = String::new();
    if m.ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    s
}

/// Key name understood by [`Hotkey`], from an egui key.
fn key_name(key: egui::Key) -> Option<String> {
    use egui::Key as K;
    let alias = match key {
        K::ArrowUp => "Up",
        K::ArrowDown => "Down",
        K::ArrowLeft => "Left",
        K::ArrowRight => "Right",
        K::OpenBracket => "LeftBracket",
        K::CloseBracket => "RightBracket",
        K::Backtick => "Backquote",
        K::Plus | K::Equals => "Equals",
        _ => "",
    };
    let name = if alias.is_empty() { key.name() } else { alias };
    ts_config::Key::from_name(name).map(|k| k.name())
}
