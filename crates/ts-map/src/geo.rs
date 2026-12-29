//! From game coordinates to map coordinates.
//!
//! The game counts in meters: `x` and `z` on the ground, `y` up. Each map is
//! drawn turned by a multiple of 90 degrees, within known bounds.

use serde::{Deserialize, Serialize};

/// A position in the game, in meters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Vec3 { x, y, z }
    }

    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// Affine transform from the ground of the game to a map, with uniform scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    cos: f32,
    sin: f32,
    /// Map units per meter.
    scale: f32,
    offset: [f32; 2],
}

impl Projection {
    /// Fits the ground area `bounds` (two opposite `[x, z]` corners), turned by
    /// `rotation` degrees, into an image of `size`, centered and undistorted.
    pub fn fit(bounds: [[f32; 2]; 2], rotation: f32, size: [f32; 2]) -> Self {
        let (cos, sin) = turn(rotation);
        let a = rotate(cos, sin, bounds[0]);
        let b = rotate(cos, sin, bounds[1]);
        let (min_x, max_x) = (a[0].min(b[0]), a[0].max(b[0]));
        let (min_y, max_y) = (a[1].min(b[1]), a[1].max(b[1]));
        let (w, h) = ((max_x - min_x).max(1e-3), (max_y - min_y).max(1e-3));
        let scale = (size[0] / w).min(size[1] / h);
        // The image goes down, the turned coordinates go up.
        let offset = [size[0] / 2.0 - scale * (min_x + max_x) / 2.0, size[1] / 2.0 + scale * (min_y + max_y) / 2.0];
        Projection { cos, sin, scale, offset }
    }

    /// Tiled maps: `transform` is `[scale, margin x, scale, margin y]`, in
    /// pixels of the zoom level 0.
    pub fn tiles(transform: [f32; 4], rotation: f32) -> Self {
        let (cos, sin) = turn(rotation);
        Projection { cos, sin, scale: transform[0], offset: [transform[1], transform[3]] }
    }

    pub fn to_map(&self, p: Vec3) -> [f32; 2] {
        let r = rotate(self.cos, self.sin, [p.x, p.z]);
        [self.scale * r[0] + self.offset[0], self.offset[1] - self.scale * r[1]]
    }

    /// Ground position (`[x, z]`) under a point of the map.
    pub fn to_ground(&self, m: [f32; 2]) -> [f32; 2] {
        rotate(self.cos, -self.sin, [(m[0] - self.offset[0]) / self.scale, (self.offset[1] - m[1]) / self.scale])
    }

    /// Map units per meter.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Direction on the map (radians, 0 = up, clockwise) of someone facing
    /// `heading` in the game.
    pub fn heading_on_map(&self, heading: f32) -> f32 {
        // Heading 0 looks along +z, a quarter turn looks along +x.
        let r = rotate(self.cos, self.sin, [heading.sin(), heading.cos()]);
        r[0].atan2(r[1])
    }
}

/// Exact for the quarter turns the maps use.
fn turn(degrees: f32) -> (f32, f32) {
    match degrees.rem_euclid(360.0).round() as i32 {
        0 | 360 => (1.0, 0.0),
        90 => (0.0, 1.0),
        180 => (-1.0, 0.0),
        270 => (0.0, -1.0),
        _ => (degrees.to_radians().cos(), degrees.to_radians().sin()),
    }
}

fn rotate(cos: f32, sin: f32, p: [f32; 2]) -> [f32; 2] {
    [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2
    }

    #[test]
    fn a_point_of_the_map_leads_back_to_the_ground() {
        for map in crate::meta::all() {
            let p = map.projection([1000.0, 800.0]);
            let [x, z] = p.to_ground(p.to_map(Vec3::new(123.0, 5.0, -45.0)));
            assert!((x - 123.0).abs() < 0.05 && (z + 45.0).abs() < 0.05, "{}: {x}, {z}", map.key);
        }
    }

    #[test]
    fn a_half_turned_map_puts_the_corners_in_the_corners() {
        let p = Projection::fit([[100.0, -50.0], [-100.0, 50.0]], 180.0, [400.0, 200.0]);
        // Turned by 180 degrees: +x is on the left, +z at the bottom.
        assert!(near(p.to_map(Vec3::new(100.0, 0.0, -50.0)), [0.0, 0.0]));
        assert!(near(p.to_map(Vec3::new(-100.0, 0.0, 50.0)), [400.0, 200.0]));
        assert!(near(p.to_map(Vec3::new(0.0, 9.0, 0.0)), [200.0, 100.0]), "the height does not matter");
        assert_eq!(p.scale(), 2.0);
    }

    #[test]
    fn another_proportion_is_centered_not_stretched() {
        let p = Projection::fit([[10.0, -10.0], [-10.0, 10.0]], 0.0, [200.0, 100.0]);
        assert_eq!(p.scale(), 5.0);
        assert!(near(p.to_map(Vec3::new(-10.0, 0.0, 10.0)), [50.0, 0.0]));
    }

    #[test]
    fn the_heading_follows_the_direction_walked_on_the_map() {
        for rotation in [0.0, 90.0, 180.0, 270.0] {
            let p = Projection::fit([[100.0, -100.0], [-100.0, 100.0]], rotation, [200.0, 200.0]);
            for heading in [0.0, 0.4, FRAC_PI_2, 2.5, PI, -1.0] {
                let from = p.to_map(Vec3::default());
                let to = p.to_map(Vec3::new(heading.sin() * 10.0, 0.0, heading.cos() * 10.0));
                let walked = (to[0] - from[0]).atan2(from[1] - to[1]);
                let shown = p.heading_on_map(heading);
                let gap = (walked - shown).rem_euclid(2.0 * PI);
                assert!(gap < 1e-3 || gap > 2.0 * PI - 1e-3, "rotation {rotation}, heading {heading}: {walked} / {shown}");
            }
        }
    }
}
