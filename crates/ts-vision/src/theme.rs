//! Couleurs de l'interface du jeu.

use serde::{Deserialize, Serialize};

/// Plage de couleurs (bornes incluses), composante par composante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRange {
    pub r: (u8, u8),
    pub g: (u8, u8),
    pub b: (u8, u8),
}

impl ColorRange {
    #[inline]
    pub fn contains(&self, [r, g, b]: [u8; 3]) -> bool {
        (self.r.0..=self.r.1).contains(&r) && (self.g.0..=self.g.1).contains(&g) && (self.b.0..=self.b.1).contains(&b)
    }
}

/// Couleurs de l'interface relevées sur Tarkov 1.3.5 (SDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTheme {
    /// Liseré de l'infobulle.
    pub tooltip_border: [u8; 3],
    /// Fond de l'infobulle : composantes au plus égales à cette valeur.
    pub tooltip_fill_max: u8,
    /// Fond de la barre de titre des fenêtres d'inspection.
    pub title_bar: [u8; 3],
    /// Bouton de fermeture (rouge sombre) des fenêtres d'inspection.
    pub close_button: ColorRange,
    /// Liseré des objets dans les grilles (inventaire, coffres, butin).
    pub grid_border: ColorRange,
    /// Écart toléré sur chaque composante pour les couleurs exactes.
    pub tolerance: u8,
}

impl Default for UiTheme {
    fn default() -> Self {
        UiTheme {
            tooltip_border: [82, 89, 90],
            tooltip_fill_max: 8,
            title_bar: [25, 27, 27],
            close_button: ColorRange { r: (45, 120), g: (0, 26), b: (0, 26) },
            // Relevé sur des captures 1440p : de (73, 81, 84) à (85, 92, 90).
            grid_border: ColorRange { r: (64, 98), g: (72, 104), b: (74, 106) },
            tolerance: 4,
        }
    }
}

impl UiTheme {
    #[inline]
    pub(crate) fn near(&self, px: [u8; 3], target: [u8; 3]) -> bool {
        px.iter().zip(target).all(|(&a, b)| a.abs_diff(b) <= self.tolerance)
    }

    #[inline]
    pub(crate) fn is_tooltip_border(&self, px: [u8; 3]) -> bool {
        self.near(px, self.tooltip_border)
    }

    #[inline]
    pub(crate) fn is_tooltip_fill(&self, px: [u8; 3]) -> bool {
        px.iter().all(|&c| c <= self.tooltip_fill_max)
    }

    #[inline]
    pub(crate) fn is_title_bar(&self, px: [u8; 3]) -> bool {
        self.near(px, self.title_bar)
    }

    /// Gris-bleu des liserés : vert au-dessus du rouge, vert et bleu proches.
    #[inline]
    pub(crate) fn is_grid_border(&self, px: [u8; 3]) -> bool {
        self.grid_border.contains(px) && px[1] >= px[0].saturating_add(3) && px[1].abs_diff(px[2]) <= 9
    }

    #[inline]
    pub(crate) fn is_close_red(&self, px: [u8; 3]) -> bool {
        // Rouge franc : R nettement au-dessus de G et B.
        self.close_button.contains(px) && px[0] >= px[1].saturating_mul(3) && px[0] >= px[2].saturating_mul(3)
    }
}
