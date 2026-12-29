//! Does the read depend on where the cursor is in the item?
//!
//! Every item of a full-screen capture is found first, as for the stash
//! prices. Then the cursor is put at random points of each one: the same frame
//! and the same name must come out everywhere.

use anyhow::Result;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use ts_capture::Frame;
use ts_core::Catalog;
use ts_platform::{Point, Rect};
use ts_scan::{Confidence, MatchPolicy, ScanContext, ScanTimings, Scanner, ScannerConfig, Target, identify_short};

pub fn run(catalog: &std::sync::Arc<Catalog>, files: &[std::path::PathBuf], points: u32, seed: u64, verbose: bool) -> Result<()> {
    let ocr = ts_scan::open_ocr(catalog.locale())?;
    let mut scanner = Scanner::new(ocr.engine, ScannerConfig::default());
    scanner.know(catalog);
    let mut rng = crate::noise::Rng::new(seed);
    for file in files {
        one(catalog, &mut scanner, file, points, &mut rng, verbose)?;
    }
    Ok(())
}

fn one<R: ts_ocr::TextRecognizer>(
    catalog: &Catalog,
    scanner: &mut Scanner<R>,
    file: &Path,
    points: u32,
    rng: &mut crate::noise::Rng,
    verbose: bool,
) -> Result<()> {
    let frame = Frame::load_png(file, Point::new(0, 0))?;
    let ui_scale = ts_platform::game::ui_scale_for(frame.width, frame.height);
    let items = scanner.locate_all(&frame, ui_scale);
    let policy = MatchPolicy::default();
    // The text is the same for the same frame: read once.
    let mut names: HashMap<Rect, (String, bool)> = HashMap::new();
    let (mut good, mut total, mut unread) = (0, 0, 0);
    let mut wrong: BTreeMap<String, u32> = BTreeMap::new();
    for item in &items {
        let r = item.anchor;
        let mut t = ScanTimings::default();
        let mut name = |scanner: &mut Scanner<R>, found: &ts_scan::Located| {
            names
                .entry(found.anchor)
                .or_insert_with(|| match scanner.read(found, &mut t) {
                    Ok(read) => match identify_short(catalog, &read.text, read.cells, &policy) {
                        Some(i) => {
                            let item = catalog.item(i.item_index).map(|i| i.display_name()).unwrap_or_default();
                            (format!("\"{}\" → {item}", read.text), i.confidence == Confidence::High)
                        }
                        None => (format!("\"{}\" → unknown", read.text), false),
                    },
                    Err(e) => (e.to_string(), false),
                })
                .clone()
        };
        let (expected, sure) = name(scanner, item);
        if !sure {
            unread += 1;
        }
        if verbose || !sure {
            println!(
                "  {} {}×{} at {},{}: {expected}",
                if sure { "ok" } else { "??" },
                item.cells.map_or(0, |c| c.0),
                item.cells.map_or(0, |c| c.1),
                r.left,
                r.top
            );
        }
        for _ in 0..points {
            total += 1;
            let at = Point::new(r.left + rng.below(r.width() as usize) as i32, r.top + rng.below(r.height() as usize) as i32);
            let ctx = ScanContext { cursor: at, bounds: frame.rect(), ui_scale };
            let found = scanner.locate(&mut crate::Still(&frame), &ctx, &[Target::Cell], &mut ScanTimings::default())?;
            let near = |a: Rect| [a.left - r.left, a.top - r.top, a.right - r.right, a.bottom - r.bottom].iter().all(|d| d.abs() <= 2);
            match found {
                Some(f) if near(f.anchor) => good += 1,
                other => {
                    let what = other.map_or("nothing".to_owned(), |f| {
                        format!(
                            "frame {}×{} at {},{}: {}",
                            f.anchor.width(),
                            f.anchor.height(),
                            f.anchor.left,
                            f.anchor.top,
                            name(scanner, &f).0
                        )
                    });
                    *wrong.entry(format!("{expected} at {},{} ({}×{}) gives {what}", r.left, r.top, r.width(), r.height())).or_default() +=
                        1;
                }
            }
        }
    }
    for (line, n) in &wrong {
        println!("  {n:>3}× {line}");
    }
    println!("{}: {} items, {unread} names in doubt, {good}/{total} points give the right item", file.display(), items.len());
    Ok(())
}
