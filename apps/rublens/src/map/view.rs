//! What part of the map the window shows. Pure: tested without a window.

use eframe::egui::{Pos2, Rect, Vec2};

/// Speed of the movements toward a position (per second).
const EASE: f32 = 11.0;

/// Center (map units) and zoom (points per map unit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub center: Vec2,
    pub zoom: f32,
    target: Option<(Vec2, f32)>,
}

impl View {
    /// The whole map in `screen`.
    pub fn fit(area: Rect, screen: Vec2) -> View {
        View { center: area.center().to_vec2(), zoom: fit_zoom(area, screen), target: None }
    }

    /// Centered on `center` (map units), at rest.
    pub fn at(center: [f32; 2], zoom: f32) -> View {
        View { center: center.into(), zoom, target: None }
    }

    /// Center and zoom once the movement in progress ends.
    pub fn goal(self) -> ([f32; 2], f32) {
        let (center, zoom) = self.target.unwrap_or((self.center, self.zoom));
        (center.into(), zoom)
    }

    pub fn to_screen(self, screen: Rect, p: [f32; 2]) -> Pos2 {
        screen.center() + (Vec2::from(p) - self.center) * self.zoom
    }

    pub fn to_map(self, screen: Rect, p: Pos2) -> Vec2 {
        self.center + (p - screen.center()) / self.zoom
    }

    pub fn pan(&mut self, delta: Vec2) {
        self.target = None;
        self.center -= delta / self.zoom;
    }

    /// Zooms by `factor`; what is under `at` stays there.
    pub fn zoom_at(&mut self, screen: Rect, at: Pos2, factor: f32) {
        self.target = None;
        let fixed = self.to_map(screen, at);
        self.zoom *= factor;
        self.center = fixed - (at - screen.center()) / self.zoom;
    }

    /// Goes to `center` smoothly, at `zoom` at least.
    pub fn go_to(&mut self, center: Vec2, zoom: f32) {
        self.target = Some((center, zoom.max(self.zoom)));
    }

    /// Goes to where `area` is whole in the part `clear` of the screen, with
    /// room around, at `closest` at most.
    pub fn show(&mut self, area: Rect, screen: Rect, clear: Rect, closest: f32) {
        let zoom = (fit_zoom(area, clear.size()) * 0.6).min(closest);
        self.target = Some((area.center().to_vec2() + (screen.center() - clear.center()) / zoom, zoom));
    }

    /// Moves on by `dt` seconds; `true` while there is some way left.
    pub fn animate(&mut self, dt: f32) -> bool {
        let Some((center, zoom)) = self.target else { return false };
        let k = 1.0 - (-EASE * dt.clamp(0.0, 0.1)).exp();
        self.center += (center - self.center) * k;
        self.zoom *= (zoom / self.zoom).powf(k);
        if ((center - self.center) * self.zoom).length() < 0.4 && (zoom / self.zoom - 1.0).abs() < 0.002 {
            (self.center, self.zoom, self.target) = (center, zoom, None);
        }
        self.target.is_some()
    }

    /// Keeps the map in sight, and the zoom between the whole map and
    /// `closest` points per map unit.
    pub fn bound(&mut self, area: Rect, screen: Vec2, closest: f32) {
        let fit = fit_zoom(area, screen);
        let zoom = |z: f32| z.clamp(fit * 0.7, closest.max(fit));
        let center = |c: Vec2| Vec2::new(c.x.clamp(area.left(), area.right()), c.y.clamp(area.top(), area.bottom()));
        (self.center, self.zoom) = (center(self.center), zoom(self.zoom));
        // The target too: out of bounds, it would never be reached.
        self.target = self.target.map(|(c, z)| (center(c), zoom(z)));
    }
}

fn fit_zoom(area: Rect, screen: Vec2) -> f32 {
    (screen.x / area.width()).min(screen.y / area.height()).max(1e-4)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1000.0, 500.0) };
    const SCREEN: Rect = Rect { min: Pos2::new(0.0, 40.0), max: Pos2::new(400.0, 440.0) };

    #[test]
    fn the_whole_map_fits() {
        let v = View::fit(AREA, SCREEN.size());
        assert_eq!(v.zoom, 0.4);
        assert_eq!(v.to_screen(SCREEN, [500.0, 250.0]), SCREEN.center());
        assert_eq!(v.to_screen(SCREEN, [0.0, 250.0]).x, 0.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let mut v = View::fit(AREA, SCREEN.size());
        let at = Pos2::new(90.0, 300.0);
        let before = v.to_map(SCREEN, at);
        v.zoom_at(SCREEN, at, 3.0);
        assert!((v.to_map(SCREEN, at) - before).length() < 1e-2);
    }

    #[test]
    fn it_arrives_then_rests() {
        let mut v = View::fit(AREA, SCREEN.size());
        v.go_to(Vec2::new(100.0, 100.0), 2.0);
        let frames = (0..600).take_while(|_| v.animate(1.0 / 60.0)).count();
        assert!((10..90).contains(&frames), "{frames} frames");
        assert_eq!((v.center, v.zoom), (Vec2::new(100.0, 100.0), 2.0));
        assert!(!v.animate(0.016), "nothing left to draw");
        v.go_to(Vec2::new(200.0, 100.0), 1.0);
        while v.animate(0.016) {}
        assert_eq!(v.zoom, 2.0, "a closer look is kept");
    }

    #[test]
    fn it_rests_even_when_sent_out_of_the_map() {
        for (center, zoom) in [(Vec2::splat(-9000.0), 2.0), (Vec2::new(500.0, 250.0), 1e-3), (Vec2::splat(9e5), 1e6)] {
            // Made before the size of the window was known.
            let mut v = View::fit(AREA, Vec2::splat(50.0));
            v.go_to(center, zoom);
            let frames = (0..600).take_while(|_| {
                let moving = v.animate(1.0 / 60.0);
                v.bound(AREA, SCREEN.size(), 10.0);
                moving
            });
            assert!(frames.count() < 200, "{center:?} {zoom}");
        }
    }

    #[test]
    fn an_area_is_shown_whole() {
        let mut v = View::fit(AREA, SCREEN.size());
        let zone = Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(200.0, 150.0));
        // A panel covers the right half.
        let clear = Rect::from_min_max(SCREEN.min, Pos2::new(200.0, 440.0));
        v.show(zone, SCREEN, clear, 10.0);
        while v.animate(0.1) {}
        assert!(clear.contains(v.to_screen(SCREEN, [100.0, 100.0])) && clear.contains(v.to_screen(SCREEN, [200.0, 150.0])));
        // A single point: not closer than asked.
        v.show(Rect::from_min_max(zone.min, zone.min), SCREEN, SCREEN, 3.0);
        while v.animate(0.1) {}
        assert_eq!((v.zoom, v.center), (3.0, zone.min.to_vec2()));
    }

    #[test]
    fn the_map_cannot_be_lost() {
        let mut v = View::fit(AREA, SCREEN.size());
        v.pan(Vec2::splat(1e6));
        v.zoom_at(SCREEN, SCREEN.center(), 1e6);
        v.bound(AREA, SCREEN.size(), 10.0);
        assert_eq!((v.center, v.zoom), (Vec2::ZERO, 10.0));
    }
}
