//! Appearance of the card.

/// RGBA color (channels from 0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// `0xRRGGBB`, opaque.
    pub const fn hex(rgb: u32) -> Self {
        Color { r: ((rgb >> 16) & 0xFF) as f32 / 255.0, g: ((rgb >> 8) & 0xFF) as f32 / 255.0, b: (rgb & 0xFF) as f32 / 255.0, a: 1.0 }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Color { a, ..self }
    }
}

/// Colors, those of the windows of the application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Color,
    pub border: Color,
    pub title: Color,
    pub text: Color,
    pub muted: Color,
    pub best: Color,
    pub good: Color,
    pub bad: Color,
    pub uncertain: Color,
    /// Still needed for a quest or the hideout.
    pub needed: Color,
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            background: Color::hex(0x101111),
            border: Color::hex(0x232424),
            title: Color::hex(0xF4F4F5),
            text: Color::hex(0xF4F4F5),
            muted: Color::hex(0x9C9C9D),
            best: Color::hex(0xE3BD63),
            good: Color::hex(0x59D499),
            bad: Color::hex(0xFF6363),
            uncertain: Color::hex(0x56C2FF),
            needed: Color::hex(0xC4B2F7),
        }
    }
}

/// Spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Comfortable,
    /// Reduced margins and line spacing: smaller card for the same text.
    Compact,
}

impl Density {
    /// Factor applied to margins and spacing.
    pub fn spacing(self) -> f32 {
        match self {
            Density::Comfortable => 1.0,
            Density::Compact => 0.6,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Font (DirectWrite falls back to the system font if missing).
    pub font_family: String,
    /// Background opacity (the text stays opaque, to stay readable).
    pub background_opacity: f32,
    pub density: Density,
    pub palette: Palette,
}

impl Default for Style {
    fn default() -> Self {
        Style { font_family: "Bahnschrift".into(), background_opacity: 0.94, density: Density::Comfortable, palette: Palette::default() }
    }
}
