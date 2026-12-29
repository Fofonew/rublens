//! Loyalty levels on the two screens that show every trader: the list of the
//! traders, and the row of portraits at the top of the page of one of them. A
//! portrait has a badge (I, II, III, or a crown for the last level) and a name.
//!
//! Measured on 3440×1440 captures of 1.3.5 (page) and 1.4.0 (list).

use crate::Frame;
use crate::letters::{TextLine, text_lines};
use ts_platform::Rect;

/// Part of the screen looked at: each side of its middle, and what is left out
/// at the top and at the bottom, at 1080p.
const HALF: f32 = 960.0;
const TOP: f32 = 46.5;
/// Narrower badges (in pixels) are not read: a crown looks like strokes there.
const MIN_BADGE: u32 = 13;
/// Inside of a badge, from its top left corner, at 1080p.
const BADGE: (f32, f32, f32, f32) = (1.5, 1.5, 17.25, 18.75);
/// Light background of the badge, and what a mark is compared to it.
const LIGHT: f32 = 140.0;
const DARK: f32 = 0.72;
/// Fewer portraits than this is something else.
const MIN_PORTRAITS: usize = 5;
/// Level of the crown.
const CROWN: u8 = 4;

/// How a screen draws a portrait, at 1080p.
struct Style {
    /// Badge, from the top left corner of the portrait.
    badge: (f32, f32),
    width: f32,
    /// Top and bottom of the name, from the top of the portrait.
    name: (f32, f32),
    /// Size of the name, compared to the name in a tooltip.
    letters: f32,
}

/// Page of a trader: from the left of the interface, in one row.
const PAGE: Style = Style { badge: (2.25, 1.5), width: 110.0, name: (89.25, 108.25), letters: 1.0 };
const PAGE_LEFT: f32 = 12.75;
const PAGE_TOP: f32 = 57.75;
const PAGE_PITCH: f32 = 125.0;
const PAGE_MAX: i32 = 15;

/// List of the traders: rows centered on the screen, one to three.
const LIST: Style = Style { badge: (1.5, 1.0), width: 130.0, name: (131.0, 154.0), letters: LIST_LETTERS };
const LIST_LETTERS: f32 = 1.3;
const LIST_PITCH: (f32, f32) = (169.7, 214.5);
/// Top of the portraits, from the middle of their row.
const LIST_TOP: f32 = -87.5;
/// Portraits tried on each side of the middle.
const LIST_SIDE: i32 = 4;

/// One trader.
#[derive(Debug, Clone, PartialEq)]
pub struct Portrait {
    /// Loyalty level, 1 to 4.
    pub level: u8,
    pub name: Vec<TextLine>,
    /// Scale to read the name with.
    pub name_scale: f32,
}

/// Part of the game window where the traders are. Its middle is that of the
/// window: the list is centered there, whatever the shape of the screen.
pub fn traders_area(window: Rect, scale: f32) -> Rect {
    let px = |v: f32| (v * scale).round() as i32;
    let middle = (window.left + window.right) / 2;
    Rect::new(
        (middle - px(HALF)).max(window.left),
        window.top + px(TOP),
        (middle + px(HALF)).min(window.right),
        (window.bottom - px(TOP)).max(window.top + px(TOP)),
    )
}

/// The traders on screen, from the image of [`traders_area`]. Empty on any
/// other screen. A locked trader has no badge, and is left out.
pub fn find_traders(frame: &Frame, scale: f32) -> Vec<Portrait> {
    let px = |v: f32| (v * scale).round() as i32;
    let screen_top = frame.origin.y - px(TOP);
    let page: Vec<Portrait> =
        (0..PAGE_MAX).map_while(|i| portrait(frame, scale, &PAGE, PAGE_LEFT + i as f32 * PAGE_PITCH, screen_top + px(PAGE_TOP))).collect();
    if page.len() >= MIN_PORTRAITS {
        return page;
    }
    let screen_middle = frame.origin.y + frame.height as i32 / 2;
    // Rows are half a row apart when their number is even, and portraits too.
    let list = |rows: i32| -> Vec<Portrait> {
        let places = (0..rows).flat_map(|row| (-2 * LIST_SIDE..=2 * LIST_SIDE).map(move |half| (row, half)));
        places
            .filter_map(|(row, half)| {
                let row_middle = (row as f32 - (rows - 1) as f32 / 2.0) * LIST_PITCH.1;
                let x = HALF + half as f32 / 2.0 * LIST_PITCH.0 - LIST.width / 2.0;
                portrait(frame, scale, &LIST, x, screen_middle + px(row_middle + LIST_TOP))
            })
            .collect()
    };
    let best = (1..=3).map(list).max_by_key(Vec::len).unwrap_or_default();
    if best.len() < MIN_PORTRAITS { Vec::new() } else { best }
}

/// The portrait whose left is at `x`, at 1080p from the left of the interface,
/// and whose top is at `top` on the screen.
fn portrait(frame: &Frame, scale: f32, style: &Style, x: f32, top: i32) -> Option<Portrait> {
    let middle = (frame.origin.x * 2 + frame.width as i32) / 2;
    let px = |v: f32| (v * scale).round() as i32;
    let at = |left: f32, up: f32, right: f32, down: f32| {
        Rect::new(middle + px(x + left - HALF), top + px(up), middle + px(x + right - HALF), top + px(down))
    };
    let (bx, by) = style.badge;
    let level = badge_level(frame, at(bx + BADGE.0, by + BADGE.1, bx + BADGE.2, by + BADGE.3))?;
    let name_scale = scale * style.letters;
    let name = text_lines(frame, at(2.0, style.name.0, style.width - 2.0, style.name.1), name_scale);
    (!name.is_empty()).then_some(Portrait { level, name, name_scale })
}

/// Reads a badge: strokes to count, or a crown, dark on a light background.
fn badge_level(frame: &Frame, badge: Rect) -> Option<u8> {
    if badge.width() < MIN_BADGE {
        return None;
    }
    let r = frame.to_local(badge).filter(|r| r.width() == badge.width() && r.height() == badge.height())?;
    let level = |x: i32, y: i32| f32::from(frame.rgb(x as u32, y as u32).into_iter().min().unwrap_or(0));
    let height = r.height() as f32;
    let row = |part: f32| r.top + (height * part) as i32;
    // Mean of each column between two heights.
    let columns = |from: f32, to: f32| -> Vec<f32> {
        let rows = row(from)..row(to).max(row(from) + 1);
        let count = rows.len() as f32;
        (r.left..r.right).map(|x| rows.clone().map(|y| level(x, y)).sum::<f32>() / count).collect()
    };
    let background = |c: &[f32]| c.iter().copied().fold(0.0, f32::max);
    // The strokes are the same from top to bottom; a crown is full at its foot.
    let (upper, lower) = (columns(0.4, 0.55), columns(0.62, 0.72));
    let light = background(&upper).min(background(&lower));
    // Light on both sides of the mark.
    let (first, last) = (upper.first()?.min(*lower.first()?), upper.last()?.min(*lower.last()?));
    if light < LIGHT || first < light * DARK || last < light * DARK {
        return None;
    }
    let runs = |c: &[f32]| -> Vec<usize> { c.split(|v| *v >= light * DARK).map(<[f32]>::len).filter(|&n| n > 0).collect() };
    let (upper, lower) = (runs(&upper), runs(&lower));
    let width = r.width() as usize;
    let thin = |runs: &[usize]| runs.iter().all(|&n| n * 5 <= width);
    if upper.len() == lower.len() && (1..=3).contains(&upper.len()) && thin(&upper) && thin(&lower) {
        return Some(upper.len() as u8);
    }
    let foot = runs(&columns(0.7, 0.8));
    foot.iter().chain(&lower).any(|&n| n * 5 >= width * 2).then_some(CROWN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::letters::tests::resized;
    use crate::letters::{NameRead, Names, TextSize};
    use ts_platform::Point;

    const NAMES: [&str; 11] =
        ["Prapor", "Therapist", "Fence", "Skier", "Peacekeeper", "Mechanic", "Ragman", "Jaeger", "Ref", "Lightkeeper", "BTR Driver"];

    fn fixture(name: &str) -> Frame {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        Frame::load_png(&path, Point::new(0, 0)).expect("fixture")
    }

    /// The part looked at of a screen of this height, with a picture at `left`, `top`.
    fn screen_with(f: &Frame, zoom: f32, height: f32, left: f32, top: f32) -> Frame {
        let px = |v: f32| (v * zoom).round() as usize;
        let (width, height) = (px(1920.0), px(height - 2.0 * TOP));
        let (left, top) = (px(left), px(top - TOP));
        let mut bgra = vec![0; width * height * 4];
        let row = f.width as usize * 4;
        for (y, line) in f.bgra.chunks_exact(row).enumerate() {
            let at = ((top + y) * width + left) * 4;
            bgra[at..at + row].copy_from_slice(line);
        }
        Frame { width: width as u32, height: height as u32, origin: Point::new(0, px(TOP) as i32), bgra }
    }

    /// The page of a trader, from a capture at 1440p.
    fn page(f: &Frame, scale: f32) -> Frame {
        screen_with(&resized(f, scale * 0.75), scale, 1080.0, 0.0, TOP)
    }

    /// The list of the traders, from a capture at 1080p: badges and names only.
    fn list(scale: f32, height: f32) -> Frame {
        let top = 341.0 + (height - 1080.0) / 2.0;
        screen_with(&resized(&fixture("traders_list.png"), scale), scale, height, 960.0 - 427.5, top)
    }

    fn read(f: &Frame, scale: f32) -> Vec<(Option<usize>, u8)> {
        let names = Names::new(NAMES);
        let name = |p: &Portrait| names.read(f, &p.name, p.name_scale, TextSize::Full, None).filter(NameRead::is_sure).map(|r| r.index);
        find_traders(f, scale).iter().map(|p| (name(p), p.level)).collect()
    }

    /// Replaces the mark of a badge with strokes, as wide as the one of "I".
    fn draw(f: &mut Frame, portrait: i32, strokes: i32) {
        let x = 17 + (portrait as f32 * PAGE_PITCH * 4.0 / 3.0).round() as i32;
        for y in 20..46 {
            for dx in 6..27 {
                let dark = (24..=37).contains(&y) && (0..strokes).any(|s| (0..2).contains(&(dx - (18 - strokes * 3 + s * 6))));
                let i = ((y * f.width as i32 + x + dx) * 4) as usize;
                f.bgra[i..i + 3].fill(if dark { 20 } else { 215 });
            }
        }
    }

    #[test]
    fn every_trader_is_read_at_any_resolution() {
        let f = fixture("traders.png");
        let expected: Vec<_> = (0..9).map(|i| (Some(i), if i == 2 { 1 } else { 4 })).collect();
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            assert_eq!(read(&page(&f, scale), scale), expected, "{scale}");
        }
    }

    #[test]
    fn the_list_of_traders_is_read_at_any_resolution() {
        // Ref is locked.
        let expected: Vec<_> = (0..8).map(|i| (Some(i), if i == 2 { 1 } else { 2 })).collect();
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            // 16:9, 16:10 and 4:3.
            for height in [1080.0, 1200.0, 1440.0] {
                assert_eq!(read(&list(scale, height), scale), expected, "{scale} {height}");
            }
        }
    }

    #[test]
    fn strokes_are_counted() {
        let mut f = fixture("traders.png");
        for (portrait, strokes) in [(0, 2), (1, 3), (3, 1), (4, 2)] {
            draw(&mut f, portrait, strokes);
        }
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let levels: Vec<u8> = read(&page(&f, scale), scale).iter().map(|r| r.1).collect();
            assert_eq!(levels, [2, 3, 1, 1, 2, 4, 4, 4, 4], "{scale}");
        }
    }

    #[test]
    fn a_small_window_never_gives_a_wrong_level() {
        let f = fixture("traders.png");
        for scale in [0.667, 0.711, 0.75, 0.8, 0.833, 0.9] {
            for (trader, level) in read(&page(&f, scale), scale) {
                assert_eq!(level, if trader == Some(2) { 1 } else { 4 }, "{scale} {trader:?}");
            }
            // A badge on its own: the row stops at the first one not read.
            let small = page(&f, scale);
            for i in 0..9 {
                let top = small.origin.y + ((PAGE_TOP - TOP) * scale).round() as i32;
                let found = portrait(&small, scale, &PAGE, PAGE_LEFT + i as f32 * PAGE_PITCH, top);
                assert!(found.is_none_or(|p| p.level == if i == 2 { 1 } else { 4 }), "{scale} {i}");
            }
        }
        assert_eq!(read(&page(&f, 0.9), 0.9).len(), 9);
    }

    #[test]
    fn another_screen_has_no_trader() {
        let mut f = fixture("traders.png");
        // Four portraits are not a row of traders.
        for y in 0..f.height {
            for x in 17 + 4 * 166..f.width {
                let i = ((y * f.width + x) * 4) as usize;
                f.bgra[i..i + 3].fill(200);
            }
        }
        assert!(find_traders(&page(&f, 4.0 / 3.0), 4.0 / 3.0).is_empty());
        f.bgra.fill(255);
        assert!(find_traders(&page(&f, 4.0 / 3.0), 4.0 / 3.0).is_empty());
    }
}
