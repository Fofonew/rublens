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

/// Colors, those of the windows of the application (night blue, gold accent).
/// The background stays darker: it lies over the game.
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
            background: Color::hex(0x101A20),
            border: Color::hex(0x425966),
            title: Color::hex(0xFFFFFF),
            text: Color::hex(0xE4E9EA),
            muted: Color::hex(0x9AABB3),
            best: Color::hex(0xF0B94E),
            good: Color::hex(0x86C98A),
            bad: Color::hex(0xE27C6C),
            // Blue, far from the gold of sure reads and the red of errors.
            uncertain: Color::hex(0x72A7E6),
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
