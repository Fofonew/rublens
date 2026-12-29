//! Capture → locate → read the name.

use crate::region::{RelRect, ScanContext, ScanGeometry};
use std::time::{Duration, Instant};
use ts_capture::{CaptureError, Frame, ScreenCapturer};
use ts_ocr::{OcrError, OcrLine, Prepare, TextRecognizer, clean_text, prepare};
use ts_platform::{Point, Rect};
use ts_vision::{InspectWindow, UiTheme, find_inspect_windows, find_item_cell, find_item_cells, find_tooltip, tooltip_over};

/// Interface element that is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Hover tooltip: full name.
    Tooltip,
    /// Title bar of an inspect window: full name.
    Inspect,
    /// Grid item: short name printed on the icon, readable at once (without
    /// waiting for the tooltip).
    Cell,
}

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    /// Hovered item: tooltip if present, else the icon's short name.
    Hover,
    /// Open inspect window: title first.
    Inspect,
    /// Immediate read (click, automatic scan): the icon's short name, with the
    /// tooltip as a fallback.
    Quick,
}

impl ScanKind {
    /// Try order: the requested element, then the others. In practice a single
    /// key is enough, whatever the screen.
    pub fn order(self) -> &'static [Target] {
        match self {
            ScanKind::Hover => &[Target::Tooltip, Target::Cell, Target::Inspect],
            ScanKind::Inspect => &[Target::Inspect, Target::Tooltip],
            ScanKind::Quick => &[Target::Cell, Target::Tooltip],
        }
    }
}

/// Chain settings (defaults measured on real captures).
#[derive(Debug, Clone, PartialEq)]
pub struct ScannerConfig {
    pub theme: UiTheme,
    pub geometry: ScanGeometry,
    /// Tooltip: white text ~20 px high at 1440p, read without upscaling.
    pub tooltip_prepare: Prepare,
    /// Inspect title: smaller text, upscaled ×2.
    pub title_prepare: Prepare,
    /// Short name on an icon: ~10 px high at 1440p, upscaled ×3.
    pub cell_prepare: Prepare,
    /// Stretches the grey levels of short names, for hovered (highlighted)
    /// cells.
    pub cell_stretch: bool,
    /// Second preparation of a short name the engine returned nothing for:
    /// Windows OCR erratically misses some short thin words ("Alkali") at
    /// one size and reads them at another.
    pub cell_retry: Option<Prepare>,
}

impl Default for ScannerConfig {
    fn default() -> Self {
        ScannerConfig {
            theme: UiTheme::default(),
            geometry: ScanGeometry::default(),
            tooltip_prepare: Prepare { upscale: 1, invert: true, padding: 6, min_channel: false },
            title_prepare: Prepare { upscale: 2, invert: true, padding: 6, min_channel: false },
            cell_prepare: Prepare { upscale: 3, invert: true, padding: 8, min_channel: true },
            cell_stretch: true,
            cell_retry: Some(Prepare { upscale: 4, invert: true, padding: 8, min_channel: true }),
        }
    }
}

/// Name read on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub target: Target,
    /// Located element (tooltip frame, title bar, item), in desktop pixels:
    /// used to place the price card without hiding it.
    pub anchor: Rect,
    pub text_rect: Rect,
    /// Raw text from the engine.
    pub raw: String,
    /// Cleaned text (slashed zero, spaces).
    pub text: String,
    /// Cleaned text, line by line: a tooltip may add lines under the name.
    pub lines: Vec<String>,
    /// The text touches the edge of the capture: the name may be truncated.
    pub clipped: bool,
    /// Grid item: size in cells (breaks ties between short names).
    pub cells: Option<(u32, u32)>,
}

/// Located element, not read yet.
#[derive(Debug, Clone)]
pub struct Located {
    pub target: Target,
    pub frame: Frame,
    pub anchor: Rect,
    /// Text region; `None` if the element is there but its name is hidden.
    pub text_rect: Option<Rect>,
    pub clipped: bool,
    pub cells: Option<(u32, u32)>,
}

impl Located {
    /// Text fingerprint: two reads with the same fingerprint give the same
    /// name (no need to run the OCR again).
    pub fn signature(&self) -> u64 {
        self.text_rect.map_or(0, |r| ts_vision::signature(&self.frame, r))
    }
}

/// Duration of each step of a scan.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ScanTimings {
    pub capture: Duration,
    pub detect: Duration,
    pub ocr: Duration,
    pub captures: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("no item, tooltip or inspect window near the cursor")]
    NothingFound,
    #[error("unreadable name")]
    Unreadable,
    #[error("region outside the game window")]
    OutOfBounds,
    #[error("capture failed: {0}")]
    Capture(#[from] CaptureError),
    #[error("OCR: {0}")]
    Ocr(#[from] OcrError),
}

pub struct Scanner<R> {
    ocr: R,
    cfg: ScannerConfig,
}

impl<R: TextRecognizer> Scanner<R> {
    pub fn new(ocr: R, cfg: ScannerConfig) -> Self {
        Scanner { ocr, cfg }
    }

    pub fn engine_name(&self) -> String {
        self.ocr.name()
    }

    pub fn config(&self) -> &ScannerConfig {
        &self.cfg
    }

    /// Captures around the cursor and reads the item name.
    ///
    /// The elements are tried in the order of `kind`. An image already
    /// captured is reused when it covers the next region. An element found
    /// but unreadable gives the next one its chance.
    pub fn scan(
        &mut self,
        capturer: &mut dyn ScreenCapturer,
        ctx: &ScanContext,
        kind: ScanKind,
        timings: &mut ScanTimings,
    ) -> Result<Reading, ScanError> {
        let mut frame: Option<Frame> = None;
        let mut error = ScanError::OutOfBounds;
        for &target in kind.order() {
            for rel in self.regions(target) {
                let Some(region) = ctx.region(rel) else { continue };
                let f = self.frame_for(&mut frame, capturer, region, timings)?;
                let Some(found) = self.locate_in(f, ctx, target, timings) else {
                    if !matches!(error, ScanError::Unreadable) {
                        error = ScanError::NothingFound;
                    }
                    continue;
                };
                let tooltip = self.tooltip_on(&found, kind.order(), &mut frame, capturer, ctx, timings)?;
                match self.read(tooltip.as_ref().unwrap_or(&found), timings) {
                    Ok(r) => return Ok(r),
                    Err(e) => error = e,
                }
                break; // found but unreadable: next element
            }
        }
        Err(error)
    }

    /// Locates without reading (automatic scan): the first element of
    /// `targets` present near the cursor. One without a text comes last: the
    /// items to sell to a trader show a price in place of their name, and only
    /// their tooltip names them.
    pub fn locate(
        &mut self,
        capturer: &mut dyn ScreenCapturer,
        ctx: &ScanContext,
        targets: &[Target],
        timings: &mut ScanTimings,
    ) -> Result<Option<Located>, ScanError> {
        let mut frame: Option<Frame> = None;
        let mut nameless = None;
        for &target in targets {
            for rel in self.regions(target) {
                let Some(region) = ctx.region(rel) else { continue };
                let f = self.frame_for(&mut frame, capturer, region, timings)?;
                if let Some(found) = self.locate_in(f, ctx, target, timings) {
                    if let Some(tooltip) = self.tooltip_on(&found, targets, &mut frame, capturer, ctx, timings)? {
                        return Ok(Some(tooltip));
                    }
                    if found.text_rect.is_some() {
                        return Ok(Some(found));
                    }
                    nameless = nameless.or(Some(found));
                    break;
                }
            }
        }
        Ok(nameless)
    }

    /// The tooltip that covers a part of the grid item found, when `targets`
    /// asks for tooltips too. It may hide an edge of the item: the frame found
    /// is then a larger one, with the name of a neighbor in its corner. The
    /// tooltip names the item under the cursor for sure.
    fn tooltip_on(
        &self,
        found: &Located,
        targets: &[Target],
        frame: &mut Option<Frame>,
        capturer: &mut dyn ScreenCapturer,
        ctx: &ScanContext,
        timings: &mut ScanTimings,
    ) -> Result<Option<Located>, ScanError> {
        if found.target != Target::Cell
            || !targets.contains(&Target::Tooltip)
            || !tooltip_over(&found.frame, found.anchor, ctx.ui_scale, &self.cfg.theme)
        {
            return Ok(None);
        }
        for rel in self.regions(Target::Tooltip) {
            let Some(region) = ctx.region(rel) else { continue };
            let f = self.frame_for(frame, capturer, region, timings)?;
            let tooltip = self.locate_in(f, ctx, Target::Tooltip, timings);
            if let Some(tooltip) = tooltip.filter(|t| t.anchor.intersect(&found.anchor).is_some()) {
                return Ok(Some(tooltip));
            }
        }
        Ok(None)
    }

    /// Locates every grid item of an already captured image. Each result only
    /// keeps the part of the image it covers.
    pub fn locate_all(&self, frame: &Frame, ui_scale: f32) -> Vec<Located> {
        find_item_cells(frame, ui_scale, &self.cfg.theme)
            .into_iter()
            .filter_map(|c| {
                Some(Located {
                    target: Target::Cell,
                    frame: frame.crop(c.rect)?,
                    anchor: c.rect,
                    text_rect: c.name,
                    clipped: false,
                    cells: Some(c.cells),
                })
            })
            .collect()
    }

    /// Frame of the tooltip in an already captured image, if one is open.
    pub fn tooltip(&self, frame: &Frame, cursor: Point, ui_scale: f32) -> Option<Rect> {
        find_tooltip(frame, cursor, ui_scale, &self.cfg.theme).map(|t| t.rect)
    }

    /// Reads the name of a located element.
    pub fn read(&mut self, found: &Located, timings: &mut ScanTimings) -> Result<Reading, ScanError> {
        let text_rect = found.text_rect.ok_or(ScanError::Unreadable)?;
        let (opts, retry) = match found.target {
            Target::Tooltip => (self.cfg.tooltip_prepare, None),
            Target::Inspect => (self.cfg.title_prepare, None),
            Target::Cell => (self.cfg.cell_prepare, self.cfg.cell_retry),
        };
        let (raw, lines) = match (self.recognize(found, text_rect, opts, timings), retry) {
            (Err(ScanError::Unreadable), Some(retry)) => match self.recognize(found, text_rect, retry, timings) {
                Err(ScanError::Unreadable) => self.recognize_repeated(found, text_rect, opts, timings)?,
                second => second?,
            },
            (first, _) => first?,
        };
        let text = lines.join(" ");
        Ok(Reading { target: found.target, anchor: found.anchor, text_rect, raw, text, lines, clipped: found.clipped, cells: found.cells })
    }

    /// Prepares the text and runs the engine: raw text and cleaned lines, or
    /// `Unreadable` when it has fewer than two letters or digits.
    fn recognize(
        &mut self,
        found: &Located,
        text_rect: Rect,
        opts: Prepare,
        timings: &mut ScanTimings,
    ) -> Result<(String, Vec<String>), ScanError> {
        let mut image = prepare(&found.frame, text_rect, opts).ok_or(ScanError::Unreadable)?;
        if found.target == Target::Cell && self.cfg.cell_stretch {
            ts_ocr::stretch_levels(&mut image);
        }
        let t = Instant::now();
        let out = self.ocr.recognize(&image);
        timings.ocr += t.elapsed();
        let out = out?;
        let lines: Vec<String> = out.lines.iter().map(|l| clean_text(&l.text)).filter(|l| !l.is_empty()).collect();
        if lines.iter().flat_map(|l| l.chars()).filter(|c| c.is_alphanumeric()).count() < 2 {
            return Err(ScanError::Unreadable);
        }
        Ok((out.text(), lines))
    }

    /// Lines of a region, in pixels from its corner of the prepared
    /// image (`opts` without padding).
    pub(crate) fn recognize_area(&mut self, frame: &Frame, rect: Rect, opts: Prepare) -> Result<Vec<OcrLine>, ScanError> {
        let image = prepare(frame, rect, opts).ok_or(ScanError::OutOfBounds)?;
        Ok(self.ocr.recognize(&image)?.lines)
    }

    /// Last try on a very short name: the engine reads it several times on one
    /// line, and the word it saw at least twice is kept.
    fn recognize_repeated(
        &mut self,
        found: &Located,
        text_rect: Rect,
        opts: Prepare,
        timings: &mut ScanTimings,
    ) -> Result<(String, Vec<String>), ScanError> {
        for (upscale, padding, times) in REPEATS {
            let mut image = prepare(&found.frame, text_rect, Prepare { upscale, padding, ..opts }).ok_or(ScanError::Unreadable)?;
            if self.cfg.cell_stretch {
                ts_ocr::stretch_levels(&mut image);
            }
            let t = Instant::now();
            let out = self.ocr.recognize(&ts_ocr::repeat_across(&image, times));
            timings.ocr += t.elapsed();
            let raw = out?.text();
            if let Some(word) = repeated_word(&clean_text(&raw)) {
                return Ok((raw, vec![word]));
            }
        }
        Err(ScanError::Unreadable)
    }

    /// Looks for `target` in an already captured image and reads its text.
    pub fn read_frame(
        &mut self,
        frame: &Frame,
        ctx: &ScanContext,
        target: Target,
        timings: &mut ScanTimings,
    ) -> Result<Reading, ScanError> {
        let found = self.locate_in(frame, ctx, target, timings).ok_or(ScanError::NothingFound)?;
        self.read(&found, timings)
    }

    fn locate_in(&self, frame: &Frame, ctx: &ScanContext, target: Target, timings: &mut ScanTimings) -> Option<Located> {
        let t = Instant::now();
        let theme = &self.cfg.theme;
        let found = match target {
            Target::Tooltip => find_tooltip(frame, ctx.cursor, ctx.ui_scale, theme).map(|b| (b.rect, Some(b.text), false, None)),
            Target::Inspect => {
                let windows = find_inspect_windows(frame, ctx.ui_scale, theme);
                pick_window(&windows, ctx.cursor, ctx.ui_scale)
                    .map(|w| (w.title_bar, Some(w.title_text), title_clipped(w, frame.rect()), None))
            }
            Target::Cell => find_item_cell(frame, ctx.cursor, ctx.ui_scale, theme).map(|c| (c.rect, c.name, false, Some(c.cells))),
        };
        timings.detect += t.elapsed();
        let (anchor, text_rect, clipped, cells) = found?;
        Some(Located { target, frame: frame.clone(), anchor, text_rect, clipped, cells })
    }

    /// Captures `region`, unless the previous image already covers it.
    fn frame_for<'a>(
        &self,
        frame: &'a mut Option<Frame>,
        capturer: &mut dyn ScreenCapturer,
        region: Rect,
        timings: &mut ScanTimings,
    ) -> Result<&'a Frame, ScanError> {
        if !frame.as_ref().is_some_and(|f| covers(f.rect(), region)) {
            let t = Instant::now();
            *frame = Some(capturer.capture(region)?);
            timings.capture += t.elapsed();
            timings.captures += 1;
        }
        Ok(frame.as_ref().expect("image captured above"))
    }

    /// Regions to try for `target`: the grid item is first searched near the
    /// cursor (fast capture), then further away (large items).
    fn regions(&self, target: Target) -> Vec<RelRect> {
        let g = &self.cfg.geometry;
        match target {
            Target::Tooltip => vec![g.tooltip],
            Target::Inspect => vec![g.inspect],
            Target::Cell => vec![g.cell, g.cell_wide],
        }
    }
}

/// How a very short name is repeated: upscaling, padding and number of copies.
/// The copies must be about a space apart, or they are taken for columns. The
/// engine reads "EC" the first way, and "BP" or "BT" only the second.
const REPEATS: [(u32, u32, u32); 2] = [(3, 2, 4), (4, 4, 6)];

/// Word of two letters or digits at least, present twice or more.
fn repeated_word(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let count = |w: &str| words.iter().filter(|o| **o == w).count();
    let best = words.iter().filter(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 2).max_by_key(|w| count(w))?;
    (count(best) >= 2).then(|| (*best).to_owned())
}

fn covers(outer: Rect, inner: Rect) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// Target window: among those whose bar is above the cursor and covers its
/// x coordinate, the lowest one (the front one of a cascade). Otherwise, the
/// bar nearest to the cursor.
fn pick_window(windows: &[InspectWindow], cursor: Point, scale: f32) -> Option<&InspectWindow> {
    let tol = (4.0 * scale).round() as i32;
    windows
        .iter()
        .filter(|w| {
            let b = w.title_bar;
            b.left - tol <= cursor.x && cursor.x <= b.right + tol && b.top - tol <= cursor.y
        })
        .max_by_key(|w| w.title_bar.top)
        .or_else(|| {
            windows.iter().min_by_key(|w| {
                let c = w.title_bar.center();
                let (dx, dy) = (i64::from(c.x - cursor.x), i64::from(c.y - cursor.y));
                dx * dx + dy * dy
            })
        })
}

/// The title may be truncated if the bar leaves the image on the left, or on
/// the right without the close button being visible.
fn title_clipped(w: &InspectWindow, frame: Rect) -> bool {
    w.title_bar.left <= frame.left || (w.close_button.is_none() && w.title_bar.right >= frame.right)
}

/// OCR engine chosen for the game language.
#[cfg(windows)]
pub struct OcrChoice {
    pub engine: ts_ocr::WinOcr,
    /// The engine cannot read the game's script: a language pack is missing.
    pub warning: Option<OcrMismatch>,
}

/// The available OCR engine reads another script than the game's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrMismatch {
    /// BCP-47 tag of the engine used instead.
    pub engine: String,
    /// The game language, whose OCR pack is missing.
    pub game: ts_core::Locale,
}

impl std::fmt::Display for OcrMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the OCR engine {} cannot read the game's script ({}): add its language pack", self.engine, self.game.native_name())
    }
}

/// Opens the Windows OCR engine best suited to the game language: the one
/// for that language, else the one of the Windows profile if it reads the
/// same script (a French engine reads English very well), else the profile
/// one with a warning that explains which pack to install.
#[cfg(windows)]
pub fn open_ocr(game: ts_core::Locale) -> Result<OcrChoice, OcrError> {
    use ts_core::{Locale, Script};
    use ts_ocr::WinOcr;

    let tags: &[&str] = match game {
        Locale::En => &["en-US", "en-GB", "en"],
        Locale::Zh => &["zh-Hans-CN", "zh-Hans", "zh-CN"],
        Locale::Pt => &["pt-BR", "pt-PT", "pt"],
        Locale::Es => &["es-ES", "es-MX", "es"],
        other => &[other.code()],
    };
    for tag in tags {
        if let Ok(engine) = WinOcr::new(tag) {
            return Ok(OcrChoice { engine, warning: None });
        }
    }
    let engine = WinOcr::from_user_profile()?;
    let engine_locale = Locale::from_tag(engine.language());
    let compatible = match (engine_locale, game.script()) {
        (Some(l), Script::Cjk) => l == game,
        (Some(l), script) => l.script() == script,
        (None, _) => false,
    };
    let warning = (!compatible).then(|| OcrMismatch { engine: engine.language().to_owned(), game });
    Ok(OcrChoice { engine, warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(left: i32, top: i32, right: i32) -> InspectWindow {
        InspectWindow {
            title_bar: Rect::new(left, top, right, top + 27),
            close_button: Some(Rect::new(right - 25, top + 3, right - 4, top + 24)),
            title_text: Rect::new(left + 35, top, right - 30, top + 27),
        }
    }

    #[test]
    fn a_word_read_several_times_is_kept_once() {
        assert_eq!(repeated_word("EC EC EC EC").as_deref(), Some("EC"));
        assert_eq!(repeated_word("EC . .EC EC").as_deref(), Some("EC"));
        // Seen once, or a stray mark: not a name.
        assert_eq!(repeated_word("EC"), None);
        assert_eq!(repeated_word(". . . ."), None);
        assert_eq!(repeated_word(""), None);
    }

    #[test]
    fn picks_the_front_window_of_a_cascade() {
        let ws = [window(100, 100, 800), window(154, 153, 854), window(208, 206, 908)];
        let w = pick_window(&ws, Point::new(500, 400), 4.0 / 3.0).unwrap();
        assert_eq!(w.title_bar.top, 206);
        // Cursor on a higher window, outside the x range of the others.
        let w = pick_window(&ws, Point::new(120, 140), 4.0 / 3.0).unwrap();
        assert_eq!(w.title_bar.top, 100);
    }

    #[test]
    fn falls_back_to_the_nearest_bar() {
        let ws = [window(100, 500, 800), window(1000, 900, 1600)];
        let w = pick_window(&ws, Point::new(950, 300), 1.0).unwrap();
        assert_eq!(w.title_bar.top, 500);
    }

    #[test]
    fn clipped_titles() {
        let frame = Rect::new(0, 0, 1000, 500);
        assert!(!title_clipped(&window(100, 100, 800), frame));
        assert!(title_clipped(&window(0, 100, 800), frame));
        let mut cut = window(500, 100, 1000);
        cut.close_button = None;
        assert!(title_clipped(&cut, frame));
    }

    #[test]
    fn order_starts_with_the_request() {
        assert_eq!(ScanKind::Hover.order()[0], Target::Tooltip);
        assert_eq!(ScanKind::Inspect.order()[0], Target::Inspect);
        assert_eq!(ScanKind::Quick.order()[0], Target::Cell);
    }
}
