//! A game drawn smaller than its window.
//!
//! In borderless mode, the game can draw at a lower resolution than the screen
//! (2560×1440 on a 4K screen): its image is then stretched to the window, and
//! its one-pixel lines spread over two or three. Nothing that looks for these
//! lines works on that. The stretch is a plain bilinear one: every pixel of the
//! screen is a known mix of two pixels of the game on each axis, so the image
//! the game drew is found back by solving that, to a level or two.
//!
//! Everything that reads the screen then works in **pixels of the game**, from
//! the top left corner of its window: [`Stretch`] converts from and to the
//! screen, [`Unstretch`] captures.

use crate::{CaptureError, Frame, ScreenCapturer};
use ts_platform::{Point, Rect};

/// Below, the two sizes are too close for the image to be found back; above,
/// something else is wrong.
const ZOOM: std::ops::RangeInclusive<f32> = 1.1..=4.0;
/// Pixels of the game captured around a region: what is missing beyond the edge
/// of a capture is not felt further than that.
const MARGIN: i32 = 8;

/// Window of the game, and the size it draws at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    window: Rect,
    game: (u32, u32),
}

impl Stretch {
    /// `None` when the game fills its window pixel for pixel, or when the two
    /// do not have the same shape (black bars, window being resized).
    pub fn new(window: Rect, game: (u32, u32)) -> Option<Stretch> {
        if game.0 == 0 || game.1 == 0 || window.is_empty() {
            return None;
        }
        let (x, y) = (window.width() as f32 / game.0 as f32, window.height() as f32 / game.1 as f32);
        (ZOOM.contains(&x) && (x / y - 1.0).abs() < 0.005).then_some(Stretch { window, game })
    }

    /// Pixels of the screen for one of the game.
    pub fn zoom(&self) -> f32 {
        self.window.width() as f32 / self.game.0 as f32
    }

    /// The window, in pixels of the game.
    pub fn bounds(&self) -> Rect {
        Rect::from_xywh(self.window.left, self.window.top, self.game.0, self.game.1)
    }

    fn zooms(&self) -> (f64, f64) {
        (f64::from(self.window.width()) / f64::from(self.game.0), f64::from(self.window.height()) / f64::from(self.game.1))
    }

    pub fn point_to_game(&self, p: Point) -> Point {
        let (zx, zy) = self.zooms();
        let at = |v: i32, origin: i32, zoom: f64| origin + ((f64::from(v - origin) + 0.5) / zoom).floor() as i32;
        Point::new(at(p.x, self.window.left, zx), at(p.y, self.window.top, zy))
    }

    pub fn rect_to_game(&self, r: Rect) -> Rect {
        let (zx, zy) = self.zooms();
        self.map(r, 1.0 / zx, 1.0 / zy)
    }

    pub fn point_to_screen(&self, p: Point) -> Point {
        let (zx, zy) = self.zooms();
        let at = |v: i32, origin: i32, zoom: f64| origin + ((f64::from(v - origin) + 0.5) * zoom).floor() as i32;
        Point::new(at(p.x, self.window.left, zx), at(p.y, self.window.top, zy))
    }

    pub fn rect_to_screen(&self, r: Rect) -> Rect {
        let (zx, zy) = self.zooms();
        self.map(r, zx, zy)
    }

    fn map(&self, r: Rect, zx: f64, zy: f64) -> Rect {
        let at = |v: i32, origin: i32, zoom: f64| origin + (f64::from(v - origin) * zoom).round() as i32;
        let (left, top) = (self.window.left, self.window.top);
        Rect::new(at(r.left, left, zx), at(r.top, top, zy), at(r.right, left, zx), at(r.bottom, top, zy))
    }

    /// The image the game drew, from a capture of the screen inside the window.
    pub fn restore(&self, screen: &Frame) -> Frame {
        let (across, down) = self.axes(screen.rect());
        let (w, h) = (across.len(), down.len());
        let channels: Vec<f32> =
            screen.bgra.as_chunks::<4>().0.iter().flat_map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]).collect();
        let rows = down.solve(&channels, screen.width as usize * 3);
        let mut bgra = Vec::with_capacity(w * h * 4);
        for row in rows.chunks_exact(screen.width as usize * 3) {
            for p in across.solve(row, 3).as_chunks::<3>().0 {
                let level = |v: f32| v.round().clamp(0.0, 255.0) as u8;
                bgra.extend([level(p[0]), level(p[1]), level(p[2]), 255]);
            }
        }
        let origin = Point::new(self.window.left + across.first as i32, self.window.top + down.first as i32);
        Frame { width: w as u32, height: h as u32, origin, bgra }
    }

    /// The image the screen shows of what the game drew: what [`restore`]
    /// (Self::restore) undoes. `game` covers `screen`.
    pub fn show(&self, game: &Frame, screen: Rect) -> Frame {
        let (across, down) = self.axes(screen);
        let (left, top) = (game.origin.x - self.window.left, game.origin.y - self.window.top);
        let at = |v: usize, origin: i32, len: u32| (v as i32 - origin).clamp(0, len as i32 - 1) as u32;
        let mut bgra = Vec::with_capacity(across.mix.len() * down.mix.len() * 4);
        for &(y, fy) in &down.mix {
            let (y0, y1) = (at(down.first + y, top, game.height), at(down.first + y + 1, top, game.height));
            for &(x, fx) in &across.mix {
                let (x0, x1) = (at(across.first + x, left, game.width), at(across.first + x + 1, left, game.width));
                let corners = [game.rgb(x0, y0), game.rgb(x1, y0), game.rgb(x0, y1), game.rgb(x1, y1)];
                let [r, g, b] = std::array::from_fn(|c| {
                    let v = |i: usize| f32::from(corners[i][c]);
                    ((v(0) * (1.0 - fx) + v(1) * fx) * (1.0 - fy) + (v(2) * (1.0 - fx) + v(3) * fx) * fy).round() as u8
                });
                bgra.extend([b, g, r, 255]);
            }
        }
        Frame { width: screen.width(), height: screen.height(), origin: Point::new(screen.left, screen.top), bgra }
    }

    /// Difference left (levels, root mean square) once this capture of the
    /// window is restored then stretched again.
    pub fn error(&self, screen: &Frame) -> f32 {
        let again = self.show(&self.restore(screen), screen.rect());
        let (shown, again) = (screen.bgra.as_chunks::<4>().0, again.bgra.as_chunks::<4>().0);
        root_mean(shown.iter().zip(again).map(|(a, b)| green(a) - green(b)), shown.len())
    }

    /// Whether a capture of the window shows a stretched game, and from which
    /// size: the usual ones are tried, `hint` first (the one in the settings of
    /// the game, which may not be what it does). `None` when the capture is too
    /// plain to tell.
    pub fn seen(window: Rect, hint: Option<(u32, u32)>, screen: &Frame) -> Option<Option<Stretch>> {
        let shown = screen.bgra.as_chunks::<4>().0;
        let detail = root_mean(shown.windows(2).map(|p| green(&p[0]) - green(&p[1])), shown.len());
        if detail < MIN_DETAIL {
            return None;
        }
        let limit = MAX_ERROR.min(detail * MAX_SHARE);
        let sizes = hint.into_iter().chain(SIZES).filter_map(|size| Stretch::new(window, size));
        let best = sizes.map(|s| (s.error(screen), s)).min_by(|a, b| a.0.total_cmp(&b.0));
        Some(best.filter(|(error, _)| *error <= limit).map(|(_, s)| s))
    }

    fn axes(&self, screen: Rect) -> (Axis, Axis) {
        let (zx, zy) = self.zooms();
        let (left, top) = (self.window.left, self.window.top);
        (
            Axis::new((screen.left - left) as usize..(screen.right - left) as usize, zx, self.game.0 as usize),
            Axis::new((screen.top - top) as usize..(screen.bottom - top) as usize, zy, self.game.1 as usize),
        )
    }
}

/// Sizes a game is set to when it does not fill the screen.
const SIZES: [(u32, u32); 20] = [
    (1280, 720),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (2048, 1152),
    (2560, 1440),
    (3200, 1800),
    (1280, 800),
    (1440, 900),
    (1680, 1050),
    (1920, 1200),
    (2560, 1600),
    (2560, 1080),
    (3440, 1440),
    (3840, 1600),
    (1024, 768),
    (1280, 960),
    (1400, 1050),
    (1600, 1200),
    (1280, 1024),
];

/// Most a stretched image may differ once restored and stretched again: 0.14
/// level on a real one, only rounding; and as a share of its detail.
const MAX_ERROR: f32 = 0.7;
const MAX_SHARE: f32 = 0.06;
/// Difference between neighbors under which an image is too plain to tell.
const MIN_DETAIL: f32 = 4.0;

fn green(pixel: &[u8; 4]) -> f32 {
    f32::from(pixel[1])
}

fn root_mean(differences: impl Iterator<Item = f32>, count: usize) -> f32 {
    (differences.map(|d| d * d).sum::<f32>() / count.max(1) as f32).sqrt()
}

/// One axis of the stretch: which two pixels of the game make each pixel of the
/// screen, and the system to solve (least squares, tridiagonal).
struct Axis {
    /// First pixel of the game.
    first: usize,
    /// For each pixel of the screen: a pixel of the game, from `first`, and the
    /// share of the next one.
    mix: Vec<(usize, f32)>,
    /// Elimination done once for all the lines: what follows, and the pivots.
    next: Vec<f32>,
    pivot: Vec<f32>,
    beside: Vec<f32>,
}

impl Axis {
    fn new(screen: std::ops::Range<usize>, zoom: f64, game: usize) -> Axis {
        let mix: Vec<(usize, f32)> = screen
            .map(|i| {
                let at = ((i as f64 + 0.5) / zoom - 0.5).clamp(0.0, (game - 1) as f64);
                let k = (at as usize).min(game.saturating_sub(2));
                (k, (at - k as f64) as f32)
            })
            .collect();
        let first = mix.first().map_or(0, |m| m.0);
        let last = mix.last().map_or(0, |m| m.0 + 1).min(game - 1);
        let mix: Vec<(usize, f32)> = mix.into_iter().map(|(k, f)| (k - first, f)).collect();
        let n = last - first + 1;
        // Hardly any weight on the solution itself: enough for a pixel at the
        // edge that nothing on the screen shows.
        let (mut diagonal, mut beside) = (vec![1e-4_f32; n], vec![0.0_f32; n]);
        for &(k, f) in &mix {
            diagonal[k] += (1.0 - f) * (1.0 - f);
            if k + 1 < n {
                diagonal[k + 1] += f * f;
                beside[k] += f * (1.0 - f);
            }
        }
        let (mut next, mut pivot) = (vec![0.0; n], vec![0.0; n]);
        for i in 0..n {
            pivot[i] = diagonal[i] - if i > 0 { beside[i - 1] * next[i - 1] } else { 0.0 };
            next[i] = beside[i] / pivot[i];
        }
        Axis { first, mix, next, pivot, beside }
    }

    fn len(&self) -> usize {
        self.pivot.len()
    }

    /// Solves for lines of `step` values, one line per pixel.
    fn solve(&self, lines: &[f32], step: usize) -> Vec<f32> {
        let n = self.len();
        let mut out = vec![0.0; n * step];
        for (line, &(k, f)) in lines.chunks_exact(step).zip(&self.mix) {
            let (here, after) = out[k * step..].split_at_mut(step);
            here.iter_mut().zip(line).for_each(|(o, v)| *o += v * (1.0 - f));
            if k + 1 < n {
                after[..step].iter_mut().zip(line).for_each(|(o, v)| *o += v * f);
            }
        }
        for i in 0..n {
            let (before, here) = out.split_at_mut(i * step);
            let (scale, back) = (1.0 / self.pivot[i], if i > 0 { self.beside[i - 1] } else { 0.0 });
            if i > 0 {
                here[..step].iter_mut().zip(&before[(i - 1) * step..]).for_each(|(o, p)| *o = (*o - back * p) * scale);
            } else {
                here[..step].iter_mut().for_each(|o| *o *= scale);
            }
        }
        for i in (0..n.saturating_sub(1)).rev() {
            let (here, after) = out[i * step..].split_at_mut(step);
            here.iter_mut().zip(&after[..step]).for_each(|(o, a)| *o -= self.next[i] * a);
        }
        out
    }
}

/// Captures in pixels of the game, stretched or not.
#[derive(Debug, Default)]
pub struct Unstretch<C> {
    pub inner: C,
    pub stretch: Option<Stretch>,
}

impl<C> Unstretch<C> {
    pub fn new(inner: C) -> Self {
        Unstretch { inner, stretch: None }
    }
}

impl<C: ScreenCapturer> ScreenCapturer for Unstretch<C> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError> {
        let Some(stretch) = self.stretch else { return self.inner.capture(region) };
        if region.is_empty() {
            return Err(CaptureError::EmptyRegion);
        }
        let outside = || CaptureError::OutsideScreen(region);
        let region = region.intersect(&stretch.bounds()).ok_or_else(outside)?;
        let around = Rect::new(region.left - MARGIN, region.top - MARGIN, region.right + MARGIN, region.bottom + MARGIN);
        let screen = stretch.rect_to_screen(around).intersect(&stretch.window).ok_or_else(outside)?;
        let shown = self.inner.capture(screen)?;
        // Part of the window may be off the screen.
        shown.rect().intersect(&stretch.window).ok_or_else(outside)?;
        stretch.restore(&shown).crop(region).ok_or_else(outside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines, text-like strokes and a gradient.
    fn drawing(origin: Point, width: u32, height: u32) -> Frame {
        let mut bgra = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let line = x % 84 == 3 || y % 84 == 5;
                let stroke = (x / 2 + y / 3) % 7 == 0 && y % 84 < 20;
                let v = if line {
                    88
                } else if stroke {
                    230
                } else {
                    (x * 40 / width + y * 20 / height) as u8
                };
                bgra.extend([v, v.saturating_sub(4), v.saturating_sub(9), 255]);
            }
        }
        Frame { width, height, origin, bgra }
    }

    /// A screen that shows a stretched game.
    struct Screen(Stretch, Frame);

    impl ScreenCapturer for Screen {
        fn name(&self) -> &'static str {
            "screen"
        }

        fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError> {
            Ok(self.0.show(&self.1, region))
        }
    }

    /// Size of the game, size of its window.
    const PAIRS: [((u32, u32), (u32, u32)); 9] = [
        ((2560, 1440), (3840, 2160)),
        ((1920, 1080), (3840, 2160)),
        ((3200, 1800), (3840, 2160)),
        ((1920, 1080), (2560, 1440)),
        ((1600, 900), (1920, 1080)),
        ((1280, 720), (1920, 1080)),
        ((2560, 1080), (3440, 1440)),
        ((1920, 1200), (2560, 1600)),
        ((1024, 768), (1600, 1200)),
    ];

    #[test]
    fn the_image_of_the_game_is_found_back() {
        for (game, window) in PAIRS {
            let window = Rect::from_xywh(-1920, 200, window.0, window.1);
            let Some(stretch) = Stretch::new(window, game) else {
                assert_eq!(game, (2560, 1080), "not the same shape");
                continue;
            };
            let drawn = drawing(Point::new(window.left, window.top), game.0, game.1);
            let mut capturer = Unstretch { inner: Screen(stretch, drawn.clone()), stretch: Some(stretch) };
            // In the middle and in the corners.
            let b = stretch.bounds();
            for region in [
                Rect::from_xywh(b.left + 301, b.top + 97, 240, 160),
                Rect::from_xywh(b.left, b.top, 90, 90),
                Rect::from_xywh(b.right - 95, b.bottom - 93, 95, 93),
            ] {
                let frame = capturer.capture(region).unwrap();
                assert_eq!(frame.rect(), region, "{game:?}");
                let wanted = drawn.crop(region).unwrap();
                let worst = frame.bgra.iter().zip(&wanted.bgra).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(worst <= 4, "{game:?} {window:?}: {worst} levels");
            }
        }
    }

    #[test]
    fn a_place_goes_to_the_screen_and_back() {
        for (game, window) in PAIRS {
            let Some(s) = Stretch::new(Rect::from_xywh(1920, -40, window.0, window.1), game) else { continue };
            for p in [(0, 0), (17, 503), (1000, 700)] {
                let p = Point::new(1920 + p.0, p.1 - 40);
                assert_eq!(s.point_to_game(s.point_to_screen(p)), p);
                let r = Rect::from_xywh(p.x, p.y, 84, 168);
                assert_eq!(s.rect_to_game(s.rect_to_screen(r)), r);
            }
            assert_eq!(s.rect_to_screen(s.bounds()), Rect::from_xywh(1920, -40, window.0, window.1));
        }
    }

    #[test]
    fn a_game_as_large_as_its_window_is_not_stretched() {
        let window = Rect::from_xywh(0, 0, 3840, 2160);
        assert!(Stretch::new(window, (3840, 2160)).is_none());
        assert!(Stretch::new(window, (3840, 1600)).is_none(), "black bars");
        assert!(Stretch::new(window, (0, 0)).is_none());
        assert!(Stretch::new(Rect::from_xywh(0, 0, 1920, 1080), (2560, 1440)).is_none(), "drawn larger");
    }

    #[test]
    fn a_window_no_usual_size_fits_is_not_stretched() {
        let window = Rect::from_xywh(0, 0, 3440, 1440);
        let shown = drawing(Point::new(0, 0), 300, 200);
        assert_eq!(Stretch::seen(window, None, &shown), Some(None));
    }

    #[test]
    fn the_screen_tells_the_size_of_the_game() {
        for (game, window) in PAIRS {
            let window = Rect::from_xywh(0, 0, window.0, window.1);
            let Some(stretch) = Stretch::new(window, game) else { continue };
            let region = Rect::from_xywh(601, 400, 300, 240);
            let shown = stretch.show(&drawing(Point::new(0, 0), game.0, game.1), region);
            // Right, missing or wrong in the settings of the game.
            for hint in [Some(game), None, Some((window.width(), window.height())), Some((1600, 900))] {
                let seen = Stretch::seen(window, hint, &shown).expect("enough detail").expect("stretched");
                assert_eq!(seen.bounds(), stretch.bounds(), "{hint:?}");
            }
            let native = drawing(Point::new(0, 0), window.width(), window.height()).crop(region).unwrap();
            assert_eq!(Stretch::seen(window, Some(game), &native), Some(None), "{game:?} is wrong");
            let plain = Frame { bgra: vec![20; native.bgra.len()], ..native };
            assert_eq!(Stretch::seen(window, Some(game), &plain), None);
        }
    }
}
