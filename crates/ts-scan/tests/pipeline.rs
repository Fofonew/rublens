//! Chaîne complète sur des extraits de vraies captures (1440p, anglais).

use std::path::PathBuf;
use ts_capture::{CaptureError, Frame, ScreenCapturer};
use ts_ocr::{OcrError, OcrLine, OcrOutput, TextRecognizer};
use ts_platform::{Point, Rect};
use ts_scan::{ScanContext, ScanError, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};

const SCALE: f32 = 4.0 / 3.0;

fn fixture(name: &str) -> Frame {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ts-vision/tests/fixtures").join(name);
    Frame::load_png(&path, Point::new(0, 0)).expect("fixture")
}

/// « Écran » figé : renvoie des découpes d'une image.
struct StillScreen(Frame);

impl ScreenCapturer for StillScreen {
    fn name(&self) -> &'static str {
        "still"
    }
    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError> {
        let r = region.intersect(&self.0.rect()).ok_or(CaptureError::OutsideScreen(region))?;
        Ok(self.0.crop(r).expect("crop"))
    }
}

/// OCR factice : renvoie un texte fixe et mémorise la taille des images.
struct FakeOcr {
    text: &'static str,
    seen: Vec<(u32, u32)>,
}

impl TextRecognizer for FakeOcr {
    fn name(&self) -> String {
        "fake".into()
    }
    fn recognize(&mut self, image: &Frame) -> Result<OcrOutput, OcrError> {
        self.seen.push((image.width, image.height));
        Ok(OcrOutput { lines: vec![OcrLine { text: self.text.into(), left: 0.0, top: 0.0, width: 1.0, height: 1.0 }] })
    }
}

fn ctx(frame: &Frame, cursor: Point) -> ScanContext {
    ScanContext { cursor, bounds: frame.rect(), ui_scale: SCALE }
}

#[test]
fn hover_reads_the_tooltip_with_a_single_capture() {
    let frame = fixture("tooltip_salewa.png");
    let c = ctx(&frame, Point::new(100, 117));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "Salewa first aid kit", seen: vec![] }, ScannerConfig::default());
    let mut t = ScanTimings::default();
    let r = scanner.scan(&mut screen, &c, ScanKind::Hover, &mut t).unwrap();
    assert_eq!(r.target, Target::Tooltip);
    assert_eq!(r.anchor, Rect::new(113, 52, 324, 105));
    assert_eq!(r.text, "Salewa first aid kit");
    assert!(!r.clipped);
    assert_eq!(t.captures, 1);
}

#[test]
fn hover_falls_back_to_the_inspect_title() {
    let frame = fixture("inspect_single.png");
    let c = ctx(&frame, Point::new(500, 80));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "PMAG 30 5.56x45 STANAG 30-round magazine", seen: vec![] }, ScannerConfig::default());
    let mut t = ScanTimings::default();
    let r = scanner.scan(&mut screen, &c, ScanKind::Hover, &mut t).unwrap();
    assert_eq!(r.target, Target::Inspect);
    assert_eq!((r.anchor.left, r.anchor.top), (27, 20));
    assert!(!r.clipped);
}

#[test]
fn inspect_on_a_cut_window_is_flagged_clipped() {
    let frame = fixture("inspect_cut.png");
    let c = ctx(&frame, Point::new(400, 170));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "Magazine", seen: vec![] }, ScannerConfig::default());
    let r = scanner.scan(&mut screen, &c, ScanKind::Inspect, &mut ScanTimings::default()).unwrap();
    assert_eq!(r.target, Target::Inspect);
    assert!(r.clipped);
}

#[test]
fn nothing_on_screen() {
    let frame = fixture("tooltip_none.png");
    let c = ctx(&frame, Point::new(100, 117));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "x", seen: vec![] }, ScannerConfig::default());
    let err = scanner.scan(&mut screen, &c, ScanKind::Hover, &mut ScanTimings::default()).unwrap_err();
    assert!(matches!(err, ScanError::NothingFound), "{err}");
}

/// Avec le vrai moteur Windows (ignoré si aucun module OCR n'est installé).
#[cfg(windows)]
#[test]
fn real_ocr_reads_the_tooltip() {
    let Ok(choice) = ts_scan::open_ocr(ts_core::Locale::En) else {
        eprintln!("aucun moteur OCR Windows : test ignoré");
        return;
    };
    let frame = fixture("tooltip_salewa.png");
    let c = ctx(&frame, Point::new(100, 117));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(choice.engine, ScannerConfig::default());
    let r = scanner.scan(&mut screen, &c, ScanKind::Hover, &mut ScanTimings::default()).unwrap();
    assert!(r.text.to_lowercase().contains("salewa"), "lu : {}", r.text);
}
