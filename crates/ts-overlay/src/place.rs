//! Placement of the card around the element read, and of the fixed panel.

use ts_platform::{Point, Rect};

/// Preferred side of the card relative to the element read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// Above: for a tooltip, the card hides neither the item nor the cursor,
    /// which are below.
    #[default]
    Above,
    Below,
    Left,
    Right,
    /// Left or right, on the side with the most room, aligned to the top:
    /// next to the top-left or top-right corner of an inspection window,
    /// without covering it.
    Beside,
}

/// Top-left corner of the card (`size` in pixels).
///
/// The preferred side is tried first, then the others; the first position
/// that fits entirely in `bounds` without covering the anchor wins. Failing
/// that, the first one is brought back inside `bounds`.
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

/// Position of the fixed panel. `x` and `y` (from 0 to 1) place the panel
/// edge closest to the edge of `bounds`: a panel docked right (`x` ≥ 0.5)
/// grows to the left, a panel docked at the bottom grows upwards.
pub fn panel_position(size: (u32, u32), bounds: Rect, x: f32, y: f32) -> Point {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let edge = |frac: f32, start: i32, len: u32, own: i32| {
        let p = start + (frac.clamp(0.0, 1.0) * len as f32).round() as i32;
        let p = if frac >= 0.5 { p - own } else { p };
        p.min(start + len as i32 - own).max(start)
    };
    Point::new(edge(x, bounds.left, bounds.width(), w), edge(y, bounds.top, bounds.height(), h))
}

/// Inverse of [`panel_position`]: fractions that give back `rect`.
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
        // Title bar on the left of the screen: the card sticks to the right.
        let bar = Rect::new(400, 300, 1300, 327);
        assert_eq!(place((300, 150), bar, SCREEN, 6, Side::Beside), Point::new(1306, 300));
        // Bar on the right: on the left, at the top.
        let bar = Rect::new(2400, 300, 3300, 327);
        assert_eq!(place((300, 150), bar, SCREEN, 6, Side::Beside), Point::new(2094, 300));
    }

    #[test]
    fn panel_round_trip() {
        let b = Rect::new(0, 0, 3440, 1440);
        // Docked top right: the right edge stays in place whatever the
        // width.
        let p = panel_position((300, 200), b, 0.98, 0.1);
        assert_eq!(p, Point::new(3371 - 300, 144));
        let wide = panel_position((420, 200), b, 0.98, 0.1);
        assert_eq!(wide.x + 420, p.x + 300);
        let (fx, fy) = panel_fractions(Rect::from_xywh(p.x, p.y, 300, 200), b);
        assert_eq!(panel_position((300, 200), b, fx, fy), p);
        // Docked bottom left.
        let p = panel_position((300, 200), b, 0.02, 0.95);
        assert_eq!(p, Point::new(69, 1368 - 200));
        // Never outside the area.
        let p = panel_position((300, 200), b, 1.0, 1.0);
        assert_eq!(p, Point::new(3140, 1240));
    }
}
