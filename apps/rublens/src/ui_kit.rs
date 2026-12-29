//! What the application's egui windows (settings, ammo chart) share: colors,
//! fonts, and the shortcuts read from egui events.

use eframe::egui::{self, Color32, Stroke};
use ts_config::Hotkey;

pub const GOLD: Color32 = Color32::from_rgb(0xF0, 0xB9, 0x4E);
pub const BLUE: Color32 = Color32::from_rgb(0x4C, 0x9B, 0xDB);
pub const CORAL: Color32 = Color32::from_rgb(0xE8, 0x70, 0x5C);
pub const GREEN: Color32 = Color32::from_rgb(0x5A, 0xCB, 0x7C);
pub const WARNING: Color32 = Color32::from_rgb(0xF0, 0xA0, 0x50);
pub const TEXT: Color32 = Color32::from_rgb(0xE4, 0xE9, 0xEA);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xAB, 0xB3);
/// Bars at the top and the bottom of the windows.
pub const BAR: Color32 = Color32::from_rgb(0x10, 0x1A, 0x20);
/// Behind the panels.
pub const GROUND: Color32 = Color32::from_rgb(0x15, 0x21, 0x28);
pub const PANEL: Color32 = Color32::from_rgb(0x1D, 0x2D, 0x37);
/// Text fields, and what lies deeper than a panel.
pub const FIELD: Color32 = Color32::from_rgb(0x12, 0x1C, 0x22);
pub const BORDER: Color32 = Color32::from_rgb(0x38, 0x4D, 0x59);
/// Behind what is selected.
pub const SELECTED: Color32 = Color32::from_rgb(0x4A, 0x40, 0x26);
const RADIUS: f32 = 6.0;

/// Colors, fonts and spacing of a window.
pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals(visuals());
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.text_styles.insert(egui::TextStyle::Heading, display(20.0));
    });
}

/// Font of the titles.
pub fn display(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(DISPLAY.into()))
}

/// Name of a page: a gold line over the one that is open.
pub fn tab(ui: &mut egui::Ui, open: bool, text: &str, size: f32, height: f32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), display(size), Color32::PLACEHOLDER);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(galley.size().x + size * 1.2, height), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, text));
    let lit = r.hovered() || r.has_focus();
    if open || lit {
        ui.painter().rect_filled(rect, 0.0, GOLD.gamma_multiply(if open { 0.12 } else { 0.05 }));
    }
    if open {
        ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 2.5)), 0.0, GOLD);
    }
    let color = if open || lit { Color32::WHITE } else { MUTED };
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// On-off switch and its text.
pub struct Switch<'a> {
    on: &'a mut bool,
    text: egui::WidgetText,
}

impl<'a> Switch<'a> {
    pub fn new(on: &'a mut bool, text: impl Into<egui::WidgetText>) -> Self {
        Switch { on, text: text.into() }
    }
}

impl egui::Widget for Switch<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        const SIZE: egui::Vec2 = egui::vec2(28.0, 15.0);
        const GAP: f32 = 8.0;
        let width = (ui.available_width() - SIZE.x - GAP).max(20.0);
        let text = self.text.text().to_owned();
        let galley = self.text.into_galley(ui, None, width, egui::TextStyle::Button);
        let height = galley.size().y.max(ui.spacing().interact_size.y);
        let (rect, mut r) = ui.allocate_exact_size(egui::vec2(SIZE.x + GAP + galley.size().x, height), egui::Sense::click());
        if r.clicked() {
            *self.on = !*self.on;
            r.mark_changed();
        }
        let on = *self.on;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, &text));
        let p = ui.painter();
        let slot = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - SIZE.y / 2.0), SIZE);
        let edge = if r.has_focus() || r.hovered() {
            TEXT
        } else if on {
            GOLD
        } else {
            BORDER
        };
        p.rect(slot, SIZE.y / 2.0, if on { SELECTED } else { FIELD }, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        // No animation: another page would start with switches sliding.
        let x = if on { slot.right() - SIZE.y / 2.0 } else { slot.left() + SIZE.y / 2.0 };
        p.circle_filled(egui::pos2(x, slot.center().y), 4.8, if on { GOLD } else { MUTED });
        p.galley(egui::pos2(slot.right() + GAP, rect.center().y - galley.size().y / 2.0), galley, ui.visuals().text_color());
        r
    }
}

/// Shorthand for a [`Switch`].
pub fn switch(ui: &mut egui::Ui, on: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(Switch::new(on, text))
}

/// Page in the menu on the side: its name, and what it holds.
pub fn page(ui: &mut egui::Ui, open: bool, name: &str, about: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, name));
    let lit = r.hovered() || r.has_focus();
    let p = ui.painter();
    if open {
        p.rect(rect, RADIUS, GOLD.gamma_multiply(0.12), Stroke::new(1.0, GOLD.gamma_multiply(0.45)), egui::StrokeKind::Inside);
        let line = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, RADIUS), egui::vec2(2.5, rect.height() - 2.0 * RADIUS));
        p.rect_filled(line, 0.0, GOLD);
    } else if lit {
        p.rect_filled(rect, RADIUS, PANEL);
    }
    let at = |y| egui::pos2(rect.left() + 12.0, rect.top() + y);
    let color = if open || lit { Color32::WHITE } else { TEXT };
    p.text(at(15.0), egui::Align2::LEFT_CENTER, name, display(14.0), color);
    p.text(at(32.0), egui::Align2::LEFT_CENTER, about, egui::FontId::proportional(11.5), MUTED);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Background of a panel, with its colored line at the top.
pub fn panel_shape(rect: egui::Rect, accent: Color32) -> egui::Shape {
    let line = egui::Rect::from_min_size(rect.min + egui::vec2(RADIUS, 0.0), egui::vec2(rect.width() - 2.0 * RADIUS, 2.0));
    egui::Shape::Vec(vec![
        egui::epaint::RectShape::new(rect, RADIUS, PANEL, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside).into(),
        egui::Shape::rect_filled(line, 0.0, accent),
    ])
}

/// Panels one under the other, each opened by [`section`].
#[derive(Clone, Copy)]
struct Sections {
    x: egui::Rangef,
    /// Place kept for the background of the last panel, and its top.
    open: Option<(egui::layers::ShapeIdx, f32)>,
    count: usize,
}

/// Room between the edge of a panel and its content.
const PADDING: f32 = 14.0;

fn sections_id() -> egui::Id {
    egui::Id::unique("sections")
}

/// Runs `content`, whose [`section`]s become panels.
pub fn sections(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let margin = egui::Margin::symmetric(PADDING as i8, 0);
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        let state = Sections { x: ui.max_rect().x_range().expand(PADDING), open: None, count: 0 };
        ui.data_mut(|d| d.insert_temp(sections_id(), state));
        content(ui);
        close_section(ui);
        ui.data_mut(|d| d.remove::<Sections>(sections_id()));
    });
}

/// Ends the panel in progress: its height is known now.
fn close_section(ui: &mut egui::Ui) -> Option<Sections> {
    const ACCENTS: [Color32; 3] = [GOLD, BLUE, CORAL];
    let mut state = ui.data(|d| d.get_temp::<Sections>(sections_id()))?;
    if let Some((shape, top)) = state.open.take() {
        let bottom = ui.min_rect().bottom() + PADDING * 0.8;
        let rect = egui::Rect::from_x_y_ranges(state.x, top..=bottom);
        ui.painter().set(shape, panel_shape(rect, ACCENTS[(state.count - 1) % ACCENTS.len()]));
        ui.add_space(PADDING * 0.8);
    }
    Some(state)
}

/// Title of a group of settings, in a panel of its own inside [`sections`].
pub fn section(ui: &mut egui::Ui, title: &str) {
    let state = close_section(ui);
    ui.add_space(12.0);
    if let Some(mut state) = state {
        state.open = Some((ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
        state.count += 1;
        ui.data_mut(|d| d.insert_temp(sections_id(), state));
        ui.add_space(PADDING * 0.8);
    }
    ui.label(egui::RichText::new(title).font(display(17.0)).color(Color32::WHITE));
    ui.add_space(4.0);
}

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

const DISPLAY: &str = "display";

/// System fonts added to egui's own:
/// - Bahnschrift first, regular for the text and semi-bold for the titles;
/// - Segoe UI, for what it lacks;
/// - Segoe UI Symbol as the last fallback, for the arrows and pictograms
///   (↖, ⚠…) that no other font has.
///
/// A missing font is reported and skipped: the next one takes its place.
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from).join("Fonts");
    let read = |file: &str| match std::fs::read(dir.join(file)) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            tracing::warn!("font {file} not found ({e}): another one replaces it");
            None
        }
    };
    let mut text = Vec::new();
    let mut titles = Vec::new();
    if let Some(bytes) = read("bahnschrift.ttf") {
        // One file holds every weight.
        let bytes: &'static [u8] = Vec::leak(bytes);
        for (name, weight, family) in [("bahnschrift", 400.0, &mut text), ("bahnschrift-bold", 600.0, &mut titles)] {
            let coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
            // Its capitals sit high in the line.
            let tweak = egui::FontTweak { coords, y_offset_factor: 0.07, ..Default::default() };
            fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_static(bytes).tweak(tweak)));
            family.push(name.to_owned());
        }
    }
    let mut last = Vec::new();
    for (file, name, first) in [("segoeui.ttf", "segoe-ui", true), ("seguisym.ttf", "segoe-ui-symbol", false)] {
        let Some(bytes) = read(file) else { continue };
        fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        if first {
            text.push(name.to_owned());
        } else {
            last.push(name.to_owned());
        }
        fonts.families.entry(egui::FontFamily::Monospace).or_default().push(name.to_owned());
    }
    let proportional = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    text.append(proportional);
    text.append(&mut last);
    proportional.clone_from(&text);
    titles.append(&mut text);
    fonts.families.insert(egui::FontFamily::Name(DISPLAY.into()), titles);
    fonts
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0, GOLD);
    v.hyperlink_color = GOLD;
    v.panel_fill = GROUND;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = FIELD;
    let w = &mut v.widgets;
    let rgb = Color32::from_rgb;
    for (state, fill, border, text) in [
        (&mut w.noninteractive, PANEL, BORDER, TEXT),
        (&mut w.inactive, rgb(0x2B, 0x3F, 0x4B), BORDER, TEXT),
        (&mut w.hovered, rgb(0x35, 0x4D, 0x5B), rgb(0x64, 0x80, 0x8F), Color32::WHITE),
        (&mut w.active, rgb(0x40, 0x5B, 0x6A), GOLD, Color32::WHITE),
        (&mut w.open, rgb(0x2B, 0x3F, 0x4B), GOLD, Color32::WHITE),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, border);
        state.fg_stroke.color = text;
        state.corner_radius = egui::CornerRadius::same(4);
    }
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
