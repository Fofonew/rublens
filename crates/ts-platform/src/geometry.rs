//! Géométrie écran en pixels physiques (coordonnées du bureau virtuel).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Point { x, y }
    }
}

/// Rectangle demi-ouvert : `left <= x < right`, `top <= y < bottom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Rect { left, top, right, bottom }
    }

    pub fn from_xywh(x: i32, y: i32, w: u32, h: u32) -> Self {
        Rect {
            left: x,
            top: y,
            right: x.saturating_add(w.min(i32::MAX as u32) as i32),
            bottom: y.saturating_add(h.min(i32::MAX as u32) as i32),
        }
    }

    pub fn width(&self) -> u32 {
        (self.right - self.left).max(0) as u32
    }

    pub fn height(&self) -> u32 {
        (self.bottom - self.top).max(0) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }

    /// Intersection ; `None` si elle est vide.
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let r = Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (!r.is_empty()).then_some(r)
    }

    pub fn center(&self) -> Point {
        Point::new(self.left + self.width() as i32 / 2, self.top + self.height() as i32 / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_and_containment() {
        let a = Rect::from_xywh(0, 0, 100, 100);
        let b = Rect::from_xywh(50, 50, 100, 100);
        assert_eq!(a.intersect(&b), Some(Rect::new(50, 50, 100, 100)));
        assert_eq!(a.intersect(&Rect::from_xywh(200, 200, 10, 10)), None);
        assert!(a.contains(Point::new(0, 0)));
        assert!(!a.contains(Point::new(100, 50)));
    }

    #[test]
    fn degenerate_rects_are_empty() {
        assert!(Rect::new(10, 10, 10, 50).is_empty());
        assert!(Rect::new(10, 10, 5, 5).is_empty());
        assert_eq!(Rect::new(10, 10, 5, 5).width(), 0);
    }
}
