//! Placement de la carte autour de l'élément lu, et du panneau fixe.

use ts_platform::{Point, Rect};

/// Côté préféré de la carte par rapport à l'élément lu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// Au-dessus : pour une infobulle, la carte ne cache ni l'objet ni le
    /// curseur, qui sont dessous.
    #[default]
    Above,
    Below,
    Left,
    Right,
    /// À gauche ou à droite, du côté où il y a le plus de place, aligné en
    /// haut : collé au coin haut-gauche ou haut-droit d'une fenêtre
    /// d'inspection, sans la recouvrir.
    Beside,
}

/// Coin haut-gauche de la carte (`size` en pixels).
///
/// Le côté préféré est essayé d'abord, puis les autres ; la première position
/// qui tient entièrement dans `bounds` sans recouvrir l'ancre l'emporte. À
/// défaut, la première est ramenée dans `bounds`.
pub fn place(size: (u32, u32), anchor: Rect, bounds: Rect, gap: i32, side: Side) -> Point {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let clamp_x = |x: i32| x.min(bounds.right - w).max(bounds.left);
    let clamp_y = |y: i32| y.min(bounds.bottom - h).max(bounds.top);
    let at = |s: Side| match s {
        Side::Above => Point::new(clamp_x(anchor.left), anchor.top - gap - h),
        Side::Below => Point::new(clamp_x(anchor.left), anchor.bottom + gap),
        Side::Left => Point::new(anchor.left - gap - w, clamp_y(anchor.top)),
        Side::Right | Side::Beside => Point::new(anchor.right + gap, clamp_y(anchor.top)),
    };
    let fits = |p: &Point| {
        let r = Rect::from_xywh(p.x, p.y, size.0, size.1);
        r.left >= bounds.left
            && r.top >= bounds.top
            && r.right <= bounds.right
            && r.bottom <= bounds.bottom
            && r.intersect(&anchor).is_none()
    };
    let order = order(side, anchor, bounds);
    order.iter().map(|&s| at(s)).find(fits).unwrap_or_else(|| {
        let p = at(order[0]);
        Point::new(clamp_x(p.x), clamp_y(p.y))
    })
}

fn order(side: Side, anchor: Rect, bounds: Rect) -> [Side; 4] {
    match side {
        Side::Above => [Side::Above, Side::Right, Side::Left, Side::Below],
        Side::Below => [Side::Below, Side::Right, Side::Left, Side::Above],
        Side::Right => [Side::Right, Side::Left, Side::Above, Side::Below],
        Side::Left => [Side::Left, Side::Right, Side::Above, Side::Below],
        Side::Beside if bounds.right - anchor.right >= anchor.left - bounds.left => [Side::Right, Side::Left, Side::Above, Side::Below],
        Side::Beside => [Side::Left, Side::Right, Side::Above, Side::Below],
    }
}

/// Position du panneau fixe. `x` et `y` (de 0 à 1) placent le bord du
/// panneau le plus proche du bord de `bounds` : un panneau calé à droite
/// (`x` ≥ 0,5) grandit vers la gauche, un panneau calé en bas vers le haut.
pub fn panel_position(size: (u32, u32), bounds: Rect, x: f32, y: f32) -> Point {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let edge = |frac: f32, start: i32, len: u32, own: i32| {
        let p = start + (frac.clamp(0.0, 1.0) * len as f32).round() as i32;
        let p = if frac >= 0.5 { p - own } else { p };
        p.min(start + len as i32 - own).max(start)
    };
    Point::new(edge(x, bounds.left, bounds.width(), w), edge(y, bounds.top, bounds.height(), h))
}

/// Inverse de [`panel_position`] : fractions qui redonnent `rect`.
pub fn panel_fractions(rect: Rect, bounds: Rect) -> (f32, f32) {
    let c = rect.center();
    let b = bounds.center();
    let fx = if c.x >= b.x { rect.right - bounds.left } else { rect.left - bounds.left } as f32 / bounds.width().max(1) as f32;
    let fy = if c.y >= b.y { rect.bottom - bounds.top } else { rect.top - bounds.top } as f32 / bounds.height().max(1) as f32;
    (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 3440, 1440);

    #[test]
    fn above_the_tooltip_by_default() {
        let tooltip = Rect::new(1013, 635, 1300, 688);
        let p = place((300, 150), tooltip, SCREEN, 6, Side::Above);
        assert_eq!(p, Point::new(1013, 635 - 6 - 150));
    }

    #[test]
    fn to_the_right_near_the_top() {
        let tooltip = Rect::new(500, 10, 800, 63);
        let p = place((300, 150), tooltip, SCREEN, 6, Side::Above);
        assert_eq!(p, Point::new(806, 10));
    }

    #[test]
    fn slides_left_at_the_right_edge() {
        let tooltip = Rect::new(3300, 600, 3440, 653);
        let p = place((300, 150), tooltip, SCREEN, 6, Side::Above);
        assert_eq!(p, Point::new(3140, 444));
    }

    #[test]
    fn never_leaves_the_bounds() {
        let huge = Rect::new(0, 0, 3440, 1440);
        let p = place((300, 150), huge, SCREEN, 6, Side::Beside);
        assert!(p.x >= 0 && p.y >= 0 && p.x + 300 <= 3440 && p.y + 150 <= 1440);
    }

    #[test]
    fn beside_an_inspect_window_takes_the_roomier_side_at_the_top() {
        // Barre de titre à gauche de l'écran : la carte se colle à droite.
        let bar = Rect::new(400, 300, 1300, 327);
        assert_eq!(place((300, 150), bar, SCREEN, 6, Side::Beside), Point::new(1306, 300));
        // Barre à droite : à gauche, en haut.
        let bar = Rect::new(2400, 300, 3300, 327);
        assert_eq!(place((300, 150), bar, SCREEN, 6, Side::Beside), Point::new(2094, 300));
    }

    #[test]
    fn panel_round_trip() {
        let b = Rect::new(0, 0, 3440, 1440);
        // Calé en haut à droite : le bord droit reste en place quelle que
        // soit la largeur.
        let p = panel_position((300, 200), b, 0.98, 0.1);
        assert_eq!(p, Point::new(3371 - 300, 144));
        let wide = panel_position((420, 200), b, 0.98, 0.1);
        assert_eq!(wide.x + 420, p.x + 300);
        let (fx, fy) = panel_fractions(Rect::from_xywh(p.x, p.y, 300, 200), b);
        assert_eq!(panel_position((300, 200), b, fx, fy), p);
        // Calé en bas à gauche.
        let p = panel_position((300, 200), b, 0.02, 0.95);
        assert_eq!(p, Point::new(69, 1368 - 200));
        // Jamais hors de la zone.
        let p = panel_position((300, 200), b, 1.0, 1.0);
        assert_eq!(p, Point::new(3140, 1240));
    }
}
