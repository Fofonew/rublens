//! Capture regions relative to the cursor.

use ts_platform::{Point, Rect};

/// Region relative to the cursor, in pixels of a 1080p interface.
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

    /// Region in desktop pixels for a given cursor and UI scale.
    pub fn around(self, cursor: Point, scale: f32) -> Rect {
        let s = |v: f32| (v * scale).round();
        Rect::from_xywh(
            cursor.x + s(self.left as f32) as i32,
            cursor.y + s(self.top as f32) as i32,
            s(self.width as f32).max(1.0) as u32,
            s(self.height as f32).max(1.0) as u32,
        )
    }

    /// Smallest region that contains both.
    pub fn union(self, other: RelRect) -> RelRect {
        let left = self.left.min(other.left);
        let top = self.top.min(other.top);
        let right = (self.left + self.width as i32).max(other.left + other.width as i32);
        let bottom = (self.top + self.height as i32).max(other.top + other.height as i32);
        RelRect::new(left, top, (right - left) as u32, (bottom - top) as u32)
    }
}

/// Where to look for each interface element around the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanGeometry {
    /// Tooltip: anchored at ~(+10, −49) from the cursor, up to ~600 px wide
    /// for long names; the game may shift it near the edges.
    pub tooltip: RelRect,
    /// Inspect window: the cursor is inside the window, the title bar is above
    /// it; weapon windows are wide.
    pub inspect: RelRect,
    /// Grid item, first attempt: up to ~2.5 cells around the cursor (a capture
    /// of a few ms at 1440p).
    pub cell: RelRect,
    /// Grid item, second attempt: the largest items (7 cells).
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

/// Screen state at the time of a scan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanContext {
    /// Cursor position (physical pixels of the virtual desktop).
    pub cursor: Point,
    /// Limit of any capture: the game's client area, else the screen under the
    /// cursor. Never another screen.
    pub bounds: Rect,
    /// Game UI scale relative to 1080p.
    pub ui_scale: f32,
}

impl ScanContext {
    /// Region to capture, limited to [`ScanContext::bounds`].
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
        // −660 × 4/3 = −880 → clipped to 0; 1320 × 4/3 = 1760 → right edge at 980.
        assert_eq!(r, Rect::new(0, 0, 980, 197));
    }

    #[test]
    fn union_covers_both() {
        let u = RelRect::new(-10, -10, 20, 20).union(RelRect::new(0, -50, 100, 10));
        assert_eq!(u, RelRect::new(-10, -50, 110, 60));
    }
}
