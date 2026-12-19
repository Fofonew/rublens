//! Apparence de la carte.

/// Couleur RVBA (composantes de 0 à 1).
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

/// Couleurs, inspirées de l'interface du jeu (fond noir, liseré gris,
/// accent or).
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
}

impl Default for Palette {
    fn default() -> Self {
        Palette {
            background: Color::hex(0x0D0F10),
            border: Color::hex(0x525A5A),
            title: Color::hex(0xF4F2EC),
            text: Color::hex(0xDAD7CF),
            muted: Color::hex(0x8E9391),
            best: Color::hex(0xE2BC62),
            good: Color::hex(0x86C98A),
            bad: Color::hex(0xE27C6C),
            uncertain: Color::hex(0xE6A04A),
        }
    }
}

/// Espacements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Comfortable,
    /// Marges et interlignes réduits : carte plus petite à texte égal.
    Compact,
}

impl Density {
    /// Facteur appliqué aux marges et aux espacements.
    pub fn spacing(self) -> f32 {
        match self {
            Density::Comfortable => 1.0,
            Density::Compact => 0.6,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Police (DirectWrite se replie sur la police système si absente).
    pub font_family: String,
    /// Opacité du fond (le texte reste opaque, pour rester lisible).
    pub background_opacity: f32,
    pub density: Density,
    pub palette: Palette,
}

impl Default for Style {
    fn default() -> Self {
        Style { font_family: "Segoe UI".into(), background_opacity: 0.94, density: Density::Comfortable, palette: Palette::default() }
    }
}
