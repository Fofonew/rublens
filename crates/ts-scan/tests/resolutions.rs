//! The same scenes at every size of screen and of game.
//!
//! The captures are at 1440p. For the other sizes of the game, its interface is
//! drawn again: texts and icons resized, lines one pixel wide as the game makes
//! them. The game is then shown as is, or stretched to a larger screen.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use ts_capture::{CaptureError, Frame, ScreenCapturer, Stretch, Unstretch};
use ts_core::{Catalog, DataOrigin, FleaMarket, GameMode, Item, ItemFlags, Locale};
use ts_ocr::{OcrError, OcrOutput, TextRecognizer};
use ts_platform::game::ui_scale_for;
use ts_platform::{Point, Rect};
use ts_scan::{ScanContext, ScanTimings, Scanner, ScannerConfig, Target};

/// Names must be read in the font of the game: this one reads nothing.
struct NoOcr;

impl TextRecognizer for NoOcr {
    fn name(&self) -> String {
        "none".into()
    }
    fn recognize(&mut self, _: &Frame) -> Result<OcrOutput, OcrError> {
        Ok(OcrOutput { lines: vec![] })
    }
}

/// The screen: what the game draws, stretched to its window or not.
struct Screen {
    game: Frame,
    stretch: Option<Stretch>,
}

impl ScreenCapturer for Screen {
    fn name(&self) -> &'static str {
        "screen"
    }
    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError> {
        match self.stretch {
            Some(s) => Ok(s.show(&self.game, region)),
            None => self.game.crop(region).ok_or(CaptureError::OutsideScreen(region)),
        }
    }
}

fn catalog(items: &[(&str, &str)]) -> Arc<Catalog> {
    let item = |&(name, short): &(&str, &str)| Item {
        id: name.into(),
        name: name.into(),
        short_name: short.into(),
        normalized_name: name.into(),
        width: 1,
        height: 1,
        base_price: 0,
        flags: ItemFlags::empty(),
        last_low_price: None,
        avg24h_price: None,
        low24h_price: None,
        high24h_price: None,
        change_last48h_percent: None,
        last_offer_count: None,
        updated: None,
        min_level_for_flea: None,
        sell_to_trader: vec![],
        grid_image_link: None,
        icon_link: None,
        background_color: None,
        wiki_page: None,
        ammo: None,
        pack_of: None,
        default_preset: None,
    };
    let items = items.iter().map(item).collect();
    Arc::new(Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Network, 0, items, vec![], FleaMarket::default()))
}

fn known() -> Arc<Catalog> {
    catalog(&[
        (".45 ACP Match FMJ ammo pack (50 pcs)", "FMJ"),
        (".45 ACP Lasermatch FMJ ammo pack (50 pcs)", "Lasermatch"),
        (".45 ACP AP", "AP"),
        (".45 ACP FMJ", "FMJ"),
        ("9x19mm AP 6.3", "AP 6.3"),
        ("Salewa first aid kit", "Salewa"),
        ("IFAK individual first aid kit", "IFAK"),
    ])
}

fn fixture(name: &str) -> Frame {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ts-vision/tests/fixtures").join(name);
    Frame::load_png(&path, Point::new(0, 0)).expect("fixture")
}

fn fill(f: &mut Frame, r: Rect, [red, green, blue]: [u8; 3]) {
    for y in r.top..r.bottom {
        for x in r.left..r.right {
            let i = ((y as u32 * f.width + x as u32) * 4) as usize;
            f.bgra[i..i + 4].copy_from_slice(&[blue, green, red, 255]);
        }
    }
}

/// The inside of a tooltip of a 1440p capture, drawn by a game of this size
/// with its top left corner at `at`; returns its frame.
fn draw_tooltip(game: &mut Frame, capture: &Frame, tooltip: Rect, at: Point) -> Rect {
    let zoom = ui_scale_for(game.width, game.height) * 0.75;
    let size = |v: u32| (v as f32 * zoom).round() as u32;
    let r = Rect::from_xywh(at.x, at.y, size(tooltip.width()), size(tooltip.height()));
    fill(game, r, [82, 89, 90]);
    fill(game, Rect::new(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1), [0, 0, 0]);
    // The text, away from the edges: each pixel is the mean of what it covers.
    for y in r.top + 3..r.bottom - 3 {
        for x in r.left + 3..r.right - 3 {
            let from = |v: i32, start: i32| (v - start) as f32 / zoom;
            let (x0, y0) = (from(x, r.left), from(y, r.top));
            let steps = 4;
            let mut sum = [0.0_f32; 3];
            for (i, j) in (0..steps).flat_map(|j| (0..steps).map(move |i| (i, j))) {
                let at = |v: f32, k: i32| v + (k as f32 + 0.5) / steps as f32 / zoom - 0.5;
                let (sx, sy) = (at(x0, i).max(0.0), at(y0, j).max(0.0));
                let (fx, fy) = (sx.fract(), sy.fract());
                let v = |dx: u32, dy: u32| {
                    let edge = |v: u32, len: u32| v.min(len - 1);
                    capture.rgb(
                        tooltip.left as u32 + edge(sx as u32 + dx, tooltip.width()),
                        tooltip.top as u32 + edge(sy as u32 + dy, tooltip.height()),
                    )
                };
                let corners =
                    [(v(0, 0), (1.0 - fx) * (1.0 - fy)), (v(1, 0), fx * (1.0 - fy)), (v(0, 1), (1.0 - fx) * fy), (v(1, 1), fx * fy)];
                for (rgb, share) in corners {
                    (0..3).for_each(|c| sum[c] += f32::from(rgb[c]) * share);
                }
            }
            fill(game, Rect::from_xywh(x, y, 1, 1), sum.map(|v| (v / (steps * steps) as f32).round() as u8));
        }
    }
    r
}

/// Sizes of the game, and of the screens it can fill.
const GAMES: [(u32, u32); 12] = [
    (1280, 720),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (1920, 1200),
    (1600, 1200),
    (2560, 1080),
    (2560, 1440),
    (2560, 1600),
    (3440, 1440),
    (3200, 1800),
    (3840, 2160),
];
const SCREENS: [(u32, u32); 7] = [(1920, 1080), (1920, 1200), (2560, 1440), (2560, 1600), (3440, 1440), (3840, 1600), (3840, 2160)];

#[test]
fn a_tooltip_is_read_at_every_size() {
    let known = known();
    let scenes = [
        ("tooltip_salewa.png", Rect::new(113, 52, 324, 105), "Salewa first aid kit"),
        ("tooltip_short.png", Rect::new(25, 18, 170, 71), ".45 ACP AP"),
    ];
    let scenes = scenes.map(|(file, tooltip, name)| (fixture(file), tooltip, name));
    let next = AtomicUsize::new(0);
    let work = || {
        let (mut wrong, mut stretched) = (Vec::new(), 0);
        while let Some(&size) = GAMES.get(next.fetch_add(1, Ordering::Relaxed)) {
            for (capture, tooltip, name) in &scenes {
                let mut game =
                    Frame { width: size.0, height: size.1, origin: Point::new(0, 0), bgra: vec![40; (size.0 * size.1 * 4) as usize] };
                let scale = ui_scale_for(size.0, size.1);
                let cursor = Point::new(size.0 as i32 / 2 + 7, size.1 as i32 / 2 + 5);
                let at = Point::new(cursor.x + (10.0 * scale) as i32, cursor.y - (49.0 * scale) as i32);
                let drawn = draw_tooltip(&mut game, capture, *tooltip, at);
                let shown = std::iter::once(None)
                    .chain(SCREENS.iter().filter_map(|&(w, h)| Stretch::new(Rect::from_xywh(0, 0, w, h), size).map(Some)));
                for stretch in shown {
                    stretched += usize::from(stretch.is_some());
                    let mut capturer = Unstretch { inner: Screen { game: game.clone(), stretch }, stretch };
                    // The cursor comes from the screen.
                    let cursor = stretch.map_or(cursor, |s| s.point_to_game(s.point_to_screen(cursor)));
                    let ctx = ScanContext { cursor, bounds: game.rect(), ui_scale: scale };
                    let mut scanner = Scanner::new(NoOcr, ScannerConfig::default());
                    scanner.know(&known);
                    let mut t = ScanTimings::default();
                    let found = scanner.locate(&mut capturer, &ctx, &[Target::Tooltip], &mut t).unwrap();
                    let read = found.as_ref().and_then(|f| scanner.read(f, &mut t).ok()).map(|r| r.text);
                    if found.map(|f| f.anchor) != Some(drawn) || read.as_deref() != Some(*name) {
                        wrong.push(format!("{name}, game {size:?}, zoom {:.2}: {read:?}", stretch.map_or(1.0, |s| s.zoom())));
                    }
                }
            }
        }
        (wrong, stretched)
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 6);
    let results: Vec<(Vec<String>, usize)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let stretched: usize = results.iter().map(|r| r.1).sum();
    let wrong: Vec<String> = results.into_iter().flat_map(|r| r.0).collect();
    assert!(stretched >= 20, "{stretched} stretched cases");
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// Capture sent by a player: a game at 2560×1440 on a 4K screen. Nothing was
/// found there.
#[test]
fn a_1440p_game_on_a_4k_screen() {
    let picture = fixture("stretched_4k.png");
    let window = Rect::from_xywh(0, 0, 3840, 2160);
    // At its place, to a multiple of three pixels: the stretch repeats itself.
    let at = Rect::from_xywh(2001, 901, picture.width, picture.height);
    let picture = Frame { origin: Point::new(at.left, at.top), ..picture };
    let stretch = Stretch::new(window, (2560, 1440)).unwrap();
    // Even when the settings of the game say that it fills the screen.
    assert_eq!(Stretch::seen(window, Some((3840, 2160)), &picture), Some(Some(stretch)));
    let game = stretch.restore(&picture);
    let mut scanner = Scanner::new(NoOcr, ScannerConfig::default());
    scanner.know(&known());
    let cursor = stretch.point_to_game(Point::new(at.left + 215, at.top + 180));
    let ctx = ScanContext { cursor, bounds: game.rect(), ui_scale: 4.0 / 3.0 };
    let mut read = |target| scanner.read_frame(&game, &ctx, target, &mut ScanTimings::default()).unwrap();
    assert_eq!(read(Target::Tooltip).text, ".45 ACP Match FMJ ammo pack (50 pcs)");
    let cell = read(Target::Cell);
    assert_eq!((cell.text.as_str(), cell.cells), ("FMJ", Some((1, 1))));
    // As it is on the screen, the tooltip is not there.
    let ctx = ScanContext { cursor: Point::new(at.left + 215, at.top + 180), bounds: picture.rect(), ui_scale: 2.0 };
    assert!(scanner.read_frame(&picture, &ctx, Target::Tooltip, &mut ScanTimings::default()).is_err());
}
