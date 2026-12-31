use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2};
use std::sync::Arc;

pub mod color {
    use eframe::egui::Color32;

    pub const WINDOW: Color32 = Color32::from_rgb(0x07, 0x08, 0x0A);
    pub const PANEL: Color32 = Color32::from_rgb(0x10, 0x11, 0x11);
    pub const RAISED: Color32 = Color32::from_rgb(0x1B, 0x1C, 0x1E);
    pub const HOVER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 13);
    pub const PRESSED: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 20);
    pub const BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 20);
    pub const TEXT: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9C, 0x9C, 0x9D);
    pub const ACCENT: Color32 = Color32::from_rgb(0xE3, 0xBD, 0x63);
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x18, 0x19, 0x1A);
    pub const SELECTION: Color32 = Color32::from_rgba_unmultiplied_const(0xE3, 0xBD, 0x63, 36);
    pub const SUCCESS: Color32 = Color32::from_rgb(0x59, 0xD4, 0x99);
    pub const INFO: Color32 = Color32::from_rgb(0x56, 0xC2, 0xFF);
    pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0x63, 0x63);
    pub const WARNING: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x3D);
    pub const SHADOW: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 140);
    pub const BACKDROP: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 160);
}

pub mod data {
    use eframe::egui::Color32;

    pub const SERIES: [Color32; ts_config::settings::MAX_AMMO_CALIBERS] =
        [Color32::from_rgb(0x33, 0x8C, 0xED), Color32::from_rgb(0xE7, 0x66, 0x24), Color32::from_rgb(0x00, 0xA8, 0x88)];
    pub const NEUTRAL: Color32 = Color32::from_rgb(0x9A, 0x9C, 0x96);
    pub const BACKGROUND: Color32 = Color32::from_rgba_unmultiplied_const(0x9A, 0x9C, 0x96, 64);

    pub const MATES: [Color32; 10] = [
        Color32::from_rgb(0x4F, 0xC3, 0xF7),
        Color32::from_rgb(0xFF, 0x8A, 0x65),
        Color32::from_rgb(0x81, 0xD9, 0x84),
        Color32::from_rgb(0xF0, 0x7A, 0xC8),
        Color32::from_rgb(0xB3, 0x9D, 0xFF),
        Color32::from_rgb(0x4D, 0xD0, 0xC1),
        Color32::from_rgb(0xFF, 0x70, 0x70),
        Color32::from_rgb(0xC6, 0xE0, 0x5A),
        Color32::from_rgb(0x90, 0xA8, 0xFF),
        Color32::from_rgb(0xF5, 0xB0, 0xB0),
    ];

    pub const QUEST: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);

    pub mod shape {
        use super::Color32;

        pub const PMC: Color32 = Color32::from_rgb(0x5A, 0xCB, 0x7C);
        pub const SCAV: Color32 = Color32::from_rgb(0x6C, 0xA8, 0xE8);
        pub const TRANSIT: Color32 = Color32::from_rgb(0xE8, 0x92, 0x3C);
        pub const DANGER: Color32 = Color32::from_rgb(0xF0, 0x55, 0x55);
        pub const LOCK: Color32 = Color32::from_rgb(0xE8, 0xC0, 0x90);
        pub const SWITCH: Color32 = Color32::from_rgb(0xC0, 0x8C, 0xF5);
        pub const BTR: Color32 = Color32::from_rgb(0xDA, 0xD7, 0xCF);
        pub const CONTAINER: Color32 = Color32::from_rgb(0xB8, 0xB0, 0xA0);
    }

    pub mod pin {
        use super::Color32;

        pub const EXTRACT_PMC: Color32 = Color32::from_rgb(0x2B, 0xA8, 0x6A);
        pub const EXTRACT_SCAV: Color32 = Color32::from_rgb(0x3C, 0x9A, 0xDD);
        pub const EXTRACT_SHARED: Color32 = Color32::from_rgb(0x40, 0xB5, 0xBF);
        pub const TRANSIT: Color32 = Color32::from_rgb(0xCF, 0x59, 0x59);
        pub const SPAWN_PMC: Color32 = Color32::from_rgb(0x22, 0x80, 0xC3);
        pub const SPAWN_SCAV: Color32 = Color32::from_rgb(0x6B, 0x7F, 0x8E);
        pub const BOSS: Color32 = Color32::from_rgb(0xB2, 0x34, 0x34);
        pub const LOCK: Color32 = Color32::from_rgb(0x9A, 0x74, 0x48);
        pub const SWITCH: Color32 = Color32::from_rgb(0x9C, 0x5F, 0xC4);
        pub const HAZARD: Color32 = Color32::from_rgb(0xD0, 0x4A, 0x3A);
        pub const GUN: Color32 = Color32::from_rgb(0xC8, 0x6A, 0x24);
        pub const BTR: Color32 = Color32::from_rgb(0x5E, 0x6F, 0x7A);
        pub const CONTAINER: Color32 = Color32::from_rgb(0x6F, 0x6A, 0x5E);
    }
}

pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

pub mod size {
    pub const CONTROL: f32 = 28.0;
    pub const ROW: f32 = 32.0;
    pub const ROW_DENSE: f32 = 24.0;
    pub const BAR: f32 = 32.0;
    pub const TOOLBAR: f32 = 44.0;
    pub const ICON: f32 = 16.0;
    pub const KEYCAP: f32 = 20.0;
    pub const SWITCH: super::Vec2 = super::Vec2::new(28.0, 16.0);
    pub const RAIL: f32 = 4.0;
    pub const HANDLE: f32 = 12.0;
    pub const BORDER: f32 = 1.0;
    pub const MARK: f32 = 2.0;
    pub const FOCUS: f32 = 1.5;
    pub const LABEL: f32 = 232.0;
    pub const FIELD: f32 = 232.0;
    pub const NUMBER: f32 = 72.0;
    pub const SLIDER: f32 = 152.0;
    pub const CONTENT: f32 = 640.0;
    pub const DIALOG: f32 = 360.0;
}

pub mod radius {
    pub const CONTROL: f32 = 6.0;
    pub const PANEL: f32 = 10.0;
    pub const DIALOG: f32 = 12.0;
}

pub mod motion {
    pub const FADE: f32 = 0.12;
    pub const TOOLTIP_DELAY: f32 = 0.3;
}

const TEXT_SIZE: f32 = 13.0;
const TITLE_SIZE: f32 = 15.0;
const SMALL_SIZE: f32 = 12.0;
const DISABLED_ALPHA: f32 = 0.39;
const STRONG: &str = "strong";

pub fn body() -> FontId {
    FontId::proportional(TEXT_SIZE)
}

pub fn strong() -> FontId {
    FontId::new(TEXT_SIZE, FontFamily::Name(STRONG.into()))
}

pub fn title() -> FontId {
    FontId::new(TITLE_SIZE, FontFamily::Name(STRONG.into()))
}

pub fn small() -> FontId {
    FontId::proportional(SMALL_SIZE)
}

pub fn mono() -> FontId {
    FontId::monospace(SMALL_SIZE)
}

pub fn border() -> Stroke {
    Stroke::new(size::BORDER, color::BORDER)
}

pub fn outline(opacity: f32) -> Color32 {
    Color32::BLACK.gamma_multiply(opacity)
}

pub fn shadow() -> egui::Shadow {
    egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: color::SHADOW }
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(visuals());
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Small, small()),
            (TextStyle::Heading, title()),
            (TextStyle::Monospace, mono()),
        ]
        .into();
        s.drag_value_text_style = TextStyle::Monospace;
        s.animation_time = motion::FADE;
        s.interaction.tooltip_delay = motion::TOOLTIP_DELAY;
        s.interaction.selectable_labels = false;
        let spacing = &mut s.spacing;
        spacing.item_spacing = Vec2::splat(space::S);
        spacing.button_padding = Vec2::new(space::M, space::XS);
        spacing.interact_size = Vec2::splat(size::CONTROL);
        spacing.menu_margin = Margin::same(space::XS as i8);
        spacing.window_margin = Margin::same(space::S as i8);
        spacing.icon_width = size::ICON;
        spacing.tooltip_width = size::DIALOG;
        spacing.indent = space::XL;
    });
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = color::WINDOW;
    v.window_fill = color::RAISED;
    v.window_stroke = border();
    v.window_corner_radius = CornerRadius::same(radius::DIALOG as u8);
    v.menu_corner_radius = CornerRadius::same(radius::PANEL as u8);
    v.window_shadow = shadow();
    v.popup_shadow = shadow();
    v.extreme_bg_color = color::WINDOW;
    v.faint_bg_color = color::PANEL;
    v.hyperlink_color = color::TEXT;
    v.warn_fg_color = color::WARNING;
    v.error_fg_color = color::ERROR;
    v.weak_text_color = Some(color::TEXT_SECONDARY);
    v.selection.bg_fill = color::SELECTION;
    v.selection.stroke = Stroke::new(size::BORDER, color::ACCENT);
    v.text_cursor.stroke = Stroke::new(size::FOCUS, color::ACCENT);
    v.text_cursor.blink = false;
    v.indent_has_left_vline = false;
    v.disabled_alpha = DISABLED_ALPHA;
    let accent = Stroke::new(size::BORDER, color::ACCENT);
    let w = &mut v.widgets;
    for (state, fill, stroke, text) in [
        (&mut w.noninteractive, color::PANEL, border(), color::TEXT),
        (&mut w.inactive, color::RAISED, border(), color::TEXT),
        (&mut w.hovered, color::RAISED.blend(color::HOVER), border(), color::TEXT),
        (&mut w.active, color::RAISED.blend(color::PRESSED), accent, color::TEXT),
        (&mut w.open, color::RAISED.blend(color::PRESSED), accent, color::TEXT),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = stroke;
        state.fg_stroke = Stroke::new(size::BORDER, text);
        state.corner_radius = CornerRadius::same(radius::CONTROL as u8);
        state.expansion = 0.0;
    }
    v
}

fn fonts() -> egui::FontDefinitions {
    const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Variable.ttf");
    const GEIST_MONO: &[u8] = include_bytes!("../assets/fonts/GeistMono-Variable.ttf");
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes, weight) in [("inter", INTER, 400.0), ("inter-strong", INTER, 600.0), ("geist-mono", GEIST_MONO, 400.0)] {
        let coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        let tweak = egui::FontTweak { coords, ..Default::default() };
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes).tweak(tweak)));
    }
    let mut last = Vec::new();
    for (name, file) in [("segoe-ui", "segoeui.ttf"), ("segoe-ui-symbol", "seguisym.ttf")] {
        match std::fs::read(system_fonts().join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
                last.push(name.to_owned());
            }
            Err(e) => tracing::warn!("font {file} not found ({e}): another one replaces it"),
        }
    }
    let default = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, first) in [
        (FontFamily::Proportional, &["inter"][..]),
        (FontFamily::Name(STRONG.into()), &["inter-strong", "inter"]),
        (FontFamily::Monospace, &["geist-mono", "inter"]),
    ] {
        let names = first.iter().map(|n| (*n).to_owned()).chain(last.clone()).chain(default.clone()).collect();
        fonts.families.insert(family, names);
    }
    fonts
}

fn system_fonts() -> std::path::PathBuf {
    std::env::var_os("WINDIR").map_or_else(|| r"C:\Windows".into(), std::path::PathBuf::from).join("Fonts")
}

pub fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    from.lerp_to_gamma(to, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let channel = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        use color::*;
        for ground in [WINDOW, PANEL, RAISED, RAISED.blend(PRESSED), WINDOW.blend(SELECTION), PANEL.blend(SELECTION)] {
            for ink in [TEXT, TEXT_SECONDARY, ACCENT, SUCCESS, INFO, ERROR, WARNING] {
                assert!(contrast(ink, ground) >= 4.5, "{ink:?} on {ground:?}: {}", contrast(ink, ground));
            }
        }
        assert!(contrast(ON_ACCENT, ACCENT) >= 4.5);
        for ink in data::SERIES {
            assert!(contrast(ink, WINDOW) >= 3.0 && contrast(ink, PANEL.blend(SELECTION)) >= 3.0, "{ink:?}");
        }
        for ink in data::MATES {
            assert!(contrast(ink, WINDOW) >= 4.5 && contrast(ink, PANEL) >= 4.5, "{ink:?}");
        }
    }

    #[test]
    fn the_overlay_has_the_colors_of_the_windows() {
        use color::*;
        let p = ts_overlay::Palette::default();
        let same = [
            (p.background, PANEL),
            (p.border, PANEL.blend(BORDER)),
            (p.title, TEXT),
            (p.text, TEXT),
            (p.muted, TEXT_SECONDARY),
            (p.best, ACCENT),
            (p.good, SUCCESS),
            (p.bad, ERROR),
            (p.uncertain, INFO),
        ];
        for (overlay, window) in same {
            let shown = [overlay.r, overlay.g, overlay.b].map(|v| (v * 255.0).round() as u8);
            let wanted = [window.r(), window.g(), window.b()];
            assert!(shown.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1), "{shown:?} is not {wanted:?}");
        }
    }

    #[test]
    fn embedded_fonts_have_the_weights_and_the_characters_used() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for font in [body(), strong(), mono()] {
                let missing: String = "Aé₽×−·…%→0123456789".chars().filter(|&c| !ui.fonts_mut(|f| f.has_glyph(&font, c))).collect();
                assert!(missing.is_empty(), "{font:?}: {missing}");
            }
            let width = |font| ui.painter().layout_no_wrap("Rublens".into(), font, color::TEXT).size().x;
            assert!(width(strong()) > width(body()), "the weight axis is applied");
        });
        out.textures_delta.clear();
    }
}
