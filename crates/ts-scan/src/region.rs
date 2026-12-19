//! Zones de capture relatives au curseur.

use ts_platform::{Point, Rect};

/// Zone relative au curseur, en pixels d'une interface 1080p.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl RelRect {
    pub const fn new(left: i32, top: i32, width: u32, height: u32) -> Self {
        RelRect { left, top, width, height }
    }

    /// Zone en pixels du bureau pour un curseur et une échelle d'UI donnés.
    pub fn around(self, cursor: Point, scale: f32) -> Rect {
        let s = |v: f32| (v * scale).round();
        Rect::from_xywh(
            cursor.x + s(self.left as f32) as i32,
            cursor.y + s(self.top as f32) as i32,
            s(self.width as f32).max(1.0) as u32,
            s(self.height as f32).max(1.0) as u32,
        )
    }

    /// Plus petite zone contenant les deux.
    pub fn union(self, other: RelRect) -> RelRect {
        let left = self.left.min(other.left);
        let top = self.top.min(other.top);
        let right = (self.left + self.width as i32).max(other.left + other.width as i32);
        let bottom = (self.top + self.height as i32).max(other.top + other.height as i32);
        RelRect::new(left, top, (right - left) as u32, (bottom - top) as u32)
    }
}

/// Où chercher chaque élément d'interface autour du curseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanGeometry {
    /// Infobulle : ancrée à ~(+10, −49) du curseur, jusqu'à ~600 px de large
    /// pour les noms longs ; le jeu peut la décaler près des bords.
    pub tooltip: RelRect,
    /// Fenêtre d'inspection : le curseur est dans la fenêtre, la barre de
    /// titre est au-dessus de lui ; les fenêtres d'armes sont larges.
    pub inspect: RelRect,
    /// Objet de grille, premier essai : jusqu'à ~2,5 cases autour du curseur
    /// (capture de quelques ms en 1440p).
    pub cell: RelRect,
    /// Objet de grille, second essai : les plus grands objets (7 cases).
    pub cell_wide: RelRect,
}

impl Default for ScanGeometry {
    fn default() -> Self {
        ScanGeometry {
            tooltip: RelRect::new(-660, -150, 1320, 260),
            inspect: RelRect::new(-1000, -720, 2000, 880),
            cell: RelRect::new(-170, -170, 340, 340),
            cell_wide: RelRect::new(-450, -450, 900, 900),
        }
    }
}

/// État de l'écran au moment d'un scan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanContext {
    /// Position du curseur (pixels physiques du bureau virtuel).
    pub cursor: Point,
    /// Limite de toute capture : la zone cliente du jeu, sinon l'écran sous
    /// le curseur. Jamais un autre écran.
    pub bounds: Rect,
    /// Échelle de l'UI du jeu par rapport au 1080p.
    pub ui_scale: f32,
}

impl ScanContext {
    /// Zone à capturer, limitée à [`ScanContext::bounds`].
    pub fn region(&self, rel: RelRect) -> Option<Rect> {
        rel.around(self.cursor, self.ui_scale).intersect(&self.bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_and_stays_inside_bounds() {
        let ctx = ScanContext { cursor: Point::new(100, 50), bounds: Rect::new(0, 0, 3440, 1440), ui_scale: 4.0 / 3.0 };
        let r = ctx.region(RelRect::new(-660, -150, 1320, 260)).unwrap();
        // −660 × 4/3 = −880 → rogné à 0 ; 1320 × 4/3 = 1760 → droite à 980.
        assert_eq!(r, Rect::new(0, 0, 980, 197));
    }

    #[test]
    fn union_covers_both() {
        let u = RelRect::new(-10, -10, 20, 20).union(RelRect::new(0, -50, 100, 10));
        assert_eq!(u, RelRect::new(-10, -50, 110, 60));
    }
}
