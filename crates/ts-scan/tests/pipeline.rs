//! Full chain on crops of real captures (1440p, English).

use std::path::PathBuf;
use ts_capture::{CaptureError, Frame, ScreenCapturer};
use ts_ocr::{OcrError, OcrLine, OcrOutput, TextRecognizer};
use ts_platform::{Point, Rect};
use ts_scan::{Located, ScanContext, ScanError, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};

const SCALE: f32 = 4.0 / 3.0;

fn fixture(name: &str) -> Frame {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ts-vision/tests/fixtures").join(name);
    Frame::load_png(&path, Point::new(0, 0)).expect("fixture")
}

/// Frozen "screen": returns crops of an image.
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

/// Fake OCR: returns a fixed text and records the image sizes.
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

/// Fake OCR that returns its texts in turn, then nothing.
struct SequenceOcr {
    texts: Vec<&'static str>,
    seen: Vec<(u32, u32)>,
}

impl TextRecognizer for SequenceOcr {
    fn name(&self) -> String {
        "sequence".into()
    }
    fn recognize(&mut self, image: &Frame) -> Result<OcrOutput, OcrError> {
        self.seen.push((image.width, image.height));
        let text = if self.texts.is_empty() { "" } else { self.texts.remove(0) };
        Ok(OcrOutput { lines: vec![OcrLine { text: text.into(), left: 0.0, top: 0.0, width: 1.0, height: 1.0 }] })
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
fn an_item_to_sell_is_found_by_its_tooltip() {
    // Its frame shows a price in place of the name.
    let frame = fixture("tooltip_sell.png");
    let c = ctx(&frame, Point::new(95, 145));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "x", seen: vec![] }, ScannerConfig::default());
    let mut locate = |targets: &[Target]| scanner.locate(&mut screen, &c, targets, &mut ScanTimings::default()).unwrap().unwrap();
    let cell = locate(&[Target::Cell]);
    assert_eq!((cell.target, cell.text_rect), (Target::Cell, None));
    let found = locate(&[Target::Cell, Target::Tooltip]);
    assert_eq!(found.target, Target::Tooltip);
    assert!(found.text_rect.is_some());
}

#[test]
fn a_tooltip_over_the_edge_of_an_item_names_it() {
    // It hides the top edge of a silencer: the frame found takes in the row
    // above, and the name read was the one of another item.
    let frame = fixture("tooltip_over_edge.png");
    let c = ctx(&frame, Point::new(73, 125));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(FakeOcr { text: "Rotor 43 .366 TKM sound suppressor", seen: vec![] }, ScannerConfig::default());
    let mut t = ScanTimings::default();
    let cell = scanner.locate(&mut screen, &c, &[Target::Cell], &mut t).unwrap().unwrap();
    assert_eq!(cell.cells, Some((2, 2)), "the silencer is 2×1");
    let found = scanner.locate(&mut screen, &c, &[Target::Cell, Target::Tooltip], &mut t).unwrap().unwrap();
    assert_eq!((found.target, found.anchor), (Target::Tooltip, Rect::new(84, 59, 456, 112)));
    assert_eq!(scanner.scan(&mut screen, &c, ScanKind::Quick, &mut t).unwrap().target, Target::Tooltip);

    // Next to it, an item the tooltip does not touch is read by its name.
    let c = ScanContext { cursor: Point::new(570, 60), ..c };
    let found = scanner.locate(&mut screen, &c, &[Target::Cell, Target::Tooltip], &mut t).unwrap().unwrap();
    assert_eq!((found.target, found.cells), (Target::Cell, Some((1, 1))));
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

#[test]
fn an_empty_short_name_read_is_tried_again_at_another_size() {
    // Windows OCR returns nothing for some thin short names ("Alkali") at one
    // size and reads them at another.
    let frame = fixture("tooltip_salewa.png");
    let cell = Located {
        target: Target::Cell,
        frame,
        anchor: Rect::new(113, 52, 324, 105),
        text_rect: Some(Rect::new(120, 58, 200, 72)),
        clipped: false,
        cells: Some((1, 2)),
    };
    let mut scanner = Scanner::new(SequenceOcr { texts: vec!["", "Alkali"], seen: vec![] }, ScannerConfig::default());
    let r = scanner.read(&cell, &mut ScanTimings::default()).unwrap();
    assert_eq!(r.text, "Alkali");

    // Without the second size, the name stays unreadable.
    let config = ScannerConfig { cell_retry: None, ..ScannerConfig::default() };
    let mut scanner = Scanner::new(SequenceOcr { texts: vec!["", "Alkali"], seen: vec![] }, config);
    let err = scanner.read(&cell, &mut ScanTimings::default()).unwrap_err();
    assert!(matches!(err, ScanError::Unreadable), "{err}");

    // Tooltips are read once.
    let tooltip = Located { target: Target::Tooltip, ..cell };
    let mut scanner = Scanner::new(SequenceOcr { texts: vec!["", "Salewa"], seen: vec![] }, ScannerConfig::default());
    assert!(scanner.read(&tooltip, &mut ScanTimings::default()).is_err());
}

/// With the real Windows engine (skipped if no OCR pack is installed).
#[cfg(windows)]
#[test]
fn real_ocr_reads_the_tooltip() {
    let Ok(choice) = ts_scan::open_ocr(ts_core::Locale::En) else {
        eprintln!("no Windows OCR engine: test skipped");
        return;
    };
    let frame = fixture("tooltip_salewa.png");
    let c = ctx(&frame, Point::new(100, 117));
    let mut screen = StillScreen(frame);
    let mut scanner = Scanner::new(choice.engine, ScannerConfig::default());
    let r = scanner.scan(&mut screen, &c, ScanKind::Hover, &mut ScanTimings::default()).unwrap();
    assert!(r.text.to_lowercase().contains("salewa"), "read: {}", r.text);
}
