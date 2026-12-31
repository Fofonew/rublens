use eframe::egui;
use ts_config::Hotkey;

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
