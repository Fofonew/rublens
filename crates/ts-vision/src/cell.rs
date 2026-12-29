//! Grid item (inventory, container, loot) and its short name.
//!
//! In 1.3.5, each item placed in a grid has a blue-grey border (≈ RGB 80, 88,
//! 88), on a 63 px grid in 1080p; its short name is written in white, outlined
//! in black, in the top-right corner. Reading this name does not require
//! waiting for the tooltip: it is the fastest read.
//!
//! From the cursor, we collect candidate borders on the left, on the right,
//! then above and below. A pair is kept only if the gap is a whole number of
//! cells: a grey line in an icon drawing almost never lands exactly.

use crate::theme::UiTheme;
use serde::Serialize;
use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Side of a cell in 1080p (border included).
pub const CELL_PX: f32 = 63.0;
/// Largest item size searched around the cursor, in cells.
pub const MAX_CELLS: u32 = 7;

/// Item found under the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ItemCell {
    /// Item frame (between the borders), desktop pixels.
    pub rect: Rect,
    /// Size in cells (width, height).
    pub cells: (u32, u32),
    /// Short name text (top-right corner), if visible.
    pub name: Option<Rect>,
}

/// Looks for the grid item under the cursor.
///
/// `scale` is the interface scale (1.0 in 1080p, 1.333 in 1440p).
pub fn find_item_cell(frame: &Frame, cursor: Point, scale: f32, theme: &UiTheme) -> Option<ItemCell> {
    let scale = scale.max(0.5);
    let local = Point::new(cursor.x - frame.origin.x, cursor.y - frame.origin.y);
    if local.x < 0 || local.y < 0 || local.x >= frame.width as i32 || local.y >= frame.height as i32 {
        return None;
    }
    let pitch = CELL_PX * scale;
    let reach = (pitch * MAX_CELLS as f32) as i32;
    let (w, h) = (frame.width as i32, frame.height as i32);
    let half = (9.0 * scale).round() as i32;

    // Vertical borders near the cursor row. Close to the top or the bottom of
    // the item, rows around the cursor belong to a neighbor that may have no
    // border there: the rows on one side only are tried too. What a neighbor
    // suggests does not pass the last check, and the item is the smallest frame.
    let within = |rows: std::ops::Range<i32>| -> Option<(i32, i32, i32, i32, u32, u32)> {
        let col = |x: i32| fraction(rows.clone(), |y| border(frame, theme, x, y)) >= 0.9;
        let lefts = candidates((local.x - reach).max(0)..=local.x, true, col);
        let rights = candidates(local.x..=(local.x + reach).min(w - 1), false, col);
        let (left, right, cols) = best_pair(&lefts, &rights, pitch)?;

        // Horizontal borders across the whole width found.
        let row = |y: i32| fraction(left + 2..right - 1, |x| border(frame, theme, x, y)) >= 0.85;
        let tops = candidates((local.y - reach).max(0)..=local.y, true, row);
        let bottoms = candidates(local.y..=(local.y + reach).min(h - 1), false, row);
        let (top, bottom, rows) = best_pair(&tops, &bottoms, pitch)?;

        // The vertical borders must span the whole height (a tooltip may hide
        // part of them).
        let full = |x: i32| fraction(top + 1..bottom, |y| border(frame, theme, x, y));
        (full(left) >= 0.5 && full(right) >= 0.5).then_some((left, top, right, bottom, cols, rows))
    };
    // A few pixels off the cursor, not to start on the border itself.
    let gap = (2.0 * scale).round() as i32;
    let (left, top, right, bottom, cols, rows) =
        [local.y - half..local.y + half, local.y + gap..local.y + gap + 2 * half, local.y - gap - 2 * half..local.y - gap]
            .into_iter()
            .filter_map(within)
            .min_by_key(|(left, top, right, bottom, ..)| (right - left) * (bottom - top))?;

    let rect = Rect::new(left + 1 + frame.origin.x, top + 1 + frame.origin.y, right + frame.origin.x, bottom + frame.origin.y);
    let name = name_text(frame, Rect::new(left + 1, top + 1, right, bottom), scale)
        .map(|r| Rect::new(r.left + frame.origin.x, r.top + frame.origin.y, r.right + frame.origin.x, r.bottom + frame.origin.y));
    Some(ItemCell { rect, cells: (cols, rows), name })
}

/// Every grid item of an image: a whole stash, a container, a backpack.
///
/// The cell detector runs on points half a cell apart. The same item is found
/// from several points, sometimes with a frame one pixel off, and a point next
/// to a border can give a frame around several items: of two overlapping
/// frames, the smaller one is the item.
pub fn find_item_cells(frame: &Frame, scale: f32, theme: &UiTheme) -> Vec<ItemCell> {
    let step = ((CELL_PX * scale.max(0.5)) / 2.0) as i32;
    let rows: Vec<i32> = (step / 2..frame.height as i32).step_by(step as usize).collect();
    let row = |y: i32| -> Vec<ItemCell> {
        let mut found: Vec<ItemCell> = Vec::new();
        for x in (step / 2..frame.width as i32).step_by(step as usize) {
            // One cell is a whole item: nothing more to find in it.
            let at = Point::new(x + frame.origin.x, y + frame.origin.y);
            if found.last().is_some_and(|c| c.cells == (1, 1) && c.rect.contains(at)) {
                continue;
            }
            found.extend(find_item_cell(frame, at, scale, theme));
        }
        found
    };
    // Rows are independent: a few threads keep the whole screen under the time
    // of a couple of frames.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 4);
    let mut found: Vec<ItemCell> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                let rows = &rows;
                s.spawn(move || rows.iter().skip(t).step_by(threads).flat_map(|&y| row(y)).collect::<Vec<_>>())
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    let area = |r: Rect| u64::from(r.width()) * u64::from(r.height());
    found.sort_by_key(|c| (area(c.rect), c.rect.top, c.rect.left));
    let mut kept: Vec<ItemCell> = Vec::new();
    for c in found {
        let overlaps = |k: &ItemCell| k.rect.intersect(&c.rect).is_some_and(|i| area(i) * 4 > area(k.rect));
        if !kept.iter().any(overlaps) {
            kept.push(c);
        }
    }
    kept.sort_by_key(|c| (c.rect.top, c.rect.left));
    kept
}

/// Short name area (local): at the top of the item, the bright text aligned
/// right. We start from the right edge and walk back over the bright columns
/// as long as the gaps stay those of a word (letters, spaces).
fn name_text(frame: &Frame, item: Rect, scale: f32) -> Option<Rect> {
    let band_h = (13.0 * scale).round() as i32;
    let band = Rect::new(item.left, item.top, item.right, (item.top + band_h).min(item.bottom));
    let lit = |x: i32| (band.top..band.bottom).any(|y| bright(frame.rgb(x as u32, y as u32)));
    // Tag set by the player (red, blue… background) left of the name: we stop
    // at its colored background.
    let tag_min = ((band.bottom - band.top) as f32 * 0.4) as usize;
    let tag = |x: i32| (band.top..band.bottom).filter(|&y| saturated(frame.rgb(x as u32, y as u32))).count() >= tag_min;
    // Space between two words ("Razor HD Gen.2"): ~7 px in 1440p, ~13 when the
    // dot before it is too dim to count ("Out. Méd").
    let max_gap = (11.0 * scale).round() as i32;
    let start_within = (12.0 * scale).round() as i32;

    let first = (band.left..band.right).rev().take(start_within as usize).find(|&x| lit(x))?;
    let (mut leftmost, mut gap) = (first, 0);
    for x in (band.left..first).rev() {
        if tag(x) {
            break;
        }
        if lit(x) {
            leftmost = x;
            gap = 0;
        } else {
            gap += 1;
            if gap > max_gap {
                break;
            }
        }
    }
    if first - leftmost < (4.0 * scale) as i32 {
        return None;
    }
    let rows: Vec<i32> = (band.top..band.bottom).filter(|&y| (leftmost..=first).any(|x| bright(frame.rgb(x as u32, y as u32)))).collect();
    let (&y0, &y1) = (rows.first()?, rows.last()?);
    // One or two pixels of margin: the black outline of the letters helps OCR.
    let m = (1.5 * scale).round() as i32;
    Rect::new(leftmost - m, y0 - m, first + m + 1, y1 + m + 1).intersect(&band)
}

/// Positions where `test` is true, starting from the cursor: the first of each
/// line (a border is one or two pixels thick).
fn candidates(range: std::ops::RangeInclusive<i32>, reverse: bool, test: impl Fn(i32) -> bool) -> Vec<i32> {
    const MAX: usize = 8;
    let mut out = Vec::new();
    let mut previous = false;
    let mut visit = |p: i32| {
        let hit = test(p);
        if hit && !previous {
            out.push(p);
        }
        previous = hit;
        out.len() >= MAX
    };
    if reverse {
        for p in range.rev() {
            if visit(p) {
                break;
            }
        }
    } else {
        for p in range {
            if visit(p) {
                break;
            }
        }
    }
    out
}

/// The tightest (before, after) pair whose gap is a whole number of cells;
/// also returns that number.
fn best_pair(before: &[i32], after: &[i32], pitch: f32) -> Option<(i32, i32, u32)> {
    let mut best: Option<(i32, i32, u32)> = None;
    for &a in before {
        for &b in after {
            let cells = (b - a) as f32 / pitch;
            let n = cells.round();
            if n >= 1.0 && n <= MAX_CELLS as f32 && (cells - n).abs() <= 0.08 && best.is_none_or(|(ba, bb, _)| b - a < bb - ba) {
                best = Some((a, b, n as u32));
            }
        }
    }
    best
}

fn fraction(range: std::ops::Range<i32>, test: impl Fn(i32) -> bool) -> f32 {
    let len = range.len();
    if len == 0 {
        return 0.0;
    }
    range.filter(|&p| test(p)).count() as f32 / len as f32
}

#[inline]
fn border(frame: &Frame, theme: &UiTheme, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && (x as u32) < frame.width && (y as u32) < frame.height && theme.is_grid_border(frame.rgb(x as u32, y as u32))
}

/// Tag background: strong color.
#[inline]
fn saturated([r, g, b]: [u8; 3]) -> bool {
    let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
    hi >= 110 && hi - lo >= 90
}

/// Text pixel: bright and lightly saturated.
#[inline]
fn bright([r, g, b]: [u8; 3]) -> bool {
    let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
    lo >= 150 && hi - lo <= 45
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: [u8; 3] = [32, 32, 30];
    const LINE: [u8; 3] = [80, 88, 88];

    /// Grid of `cols` × `rows` cells of `pitch` px, one-pixel borders, with a
    /// 2×1 item at (1, 1) and a bright "name" in its top-right corner.
    fn grid(pitch: i32, cols: i32, rows: i32) -> Frame {
        let (w, h) = (pitch * cols + 1, pitch * rows + 1);
        let mut f = Frame { width: w as u32, height: h as u32, origin: Point::new(500, 300), bgra: vec![0; (w * h * 4) as usize] };
        let mut put = |x: i32, y: i32, [r, g, b]: [u8; 3]| {
            let i = ((y * w + x) * 4) as usize;
            f.bgra[i..i + 4].copy_from_slice(&[b, g, r, 255]);
        };
        for y in 0..h {
            for x in 0..w {
                let on_line = x % pitch == 0 || y % pitch == 0;
                // No border between the two cells of the 2×1 item.
                let inside_item = x == 2 * pitch && y > pitch && y < 2 * pitch;
                put(x, y, if on_line && !inside_item { LINE } else { BG });
            }
        }
        // "Name": 3 bright strokes at the top right of the item.
        for x in [3 * pitch - 12, 3 * pitch - 9, 3 * pitch - 6, 3 * pitch - 4] {
            for y in pitch + 4..pitch + 12 {
                put(x, y, [220, 220, 220]);
            }
        }
        f
    }

    #[test]
    fn finds_a_two_by_one_item_and_its_name() {
        let pitch = 84;
        let f = grid(pitch, 5, 4);
        let t = UiTheme::default();
        // Cursor in the left half of the item.
        let c = find_item_cell(&f, Point::new(500 + pitch + 20, 300 + pitch + 40), 4.0 / 3.0, &t).unwrap();
        assert_eq!(c.cells, (2, 1));
        assert_eq!(c.rect, Rect::new(500 + pitch + 1, 300 + pitch + 1, 500 + 3 * pitch, 300 + 2 * pitch));
        let name = c.name.unwrap();
        assert!(name.right >= 500 + 3 * pitch - 4 && name.left <= 500 + 3 * pitch - 12, "{name:?}");
    }

    #[test]
    fn the_item_is_found_wherever_the_cursor_is_in_it() {
        let pitch = 84;
        let f = grid(pitch, 5, 4);
        // Above and below the 2×1 item, a cell has a border that stops at its
        // edge: rows of the item are no help to find it.
        for row in [0, 2] {
            for y in 1..pitch {
                let cursor = Point::new(500 + pitch + 40, 300 + row * pitch + y);
                let c = find_item_cell(&f, cursor, 4.0 / 3.0, &UiTheme::default()).unwrap_or_else(|| panic!("row {row}, {y}"));
                assert_eq!((c.cells, c.rect.top), ((1, 1), 300 + row * pitch + 1), "row {row}, {y}");
            }
        }
        for y in 1..pitch {
            let cursor = Point::new(500 + pitch + 40, 300 + pitch + y);
            let c = find_item_cell(&f, cursor, 4.0 / 3.0, &UiTheme::default()).unwrap();
            assert_eq!(c.cells, (2, 1), "{y}");
        }
    }

    #[test]
    fn ignores_lines_that_are_off_the_grid() {
        let pitch = 84;
        let mut f = grid(pitch, 5, 4);
        // Grey vertical line in the item drawing, off the grid.
        let w = f.width as i32;
        for y in pitch + 1..2 * pitch {
            let x = pitch + 30;
            let i = ((y * w + x) * 4) as usize;
            f.bgra[i..i + 4].copy_from_slice(&[LINE[2], LINE[1], LINE[0], 255]);
        }
        let c = find_item_cell(&f, Point::new(500 + pitch + 50, 300 + pitch + 40), 4.0 / 3.0, &UiTheme::default()).unwrap();
        assert_eq!(c.cells, (2, 1));
    }

    #[test]
    fn a_whole_grid_gives_each_item_once() {
        let pitch = 84;
        let f = grid(pitch, 5, 4);
        let cells = find_item_cells(&f, 4.0 / 3.0, &UiTheme::default());
        // 20 cells, two of them joined in the 2×1 item.
        assert_eq!(cells.len(), 19);
        let wide: Vec<_> = cells.iter().filter(|c| c.cells == (2, 1)).collect();
        assert_eq!(wide.len(), 1);
        assert!(wide[0].name.is_some());
        assert!(cells.iter().filter(|c| c.name.is_some()).count() == 1);
        // No overlap.
        for (i, a) in cells.iter().enumerate() {
            assert!(cells[i + 1..].iter().all(|b| a.rect.intersect(&b.rect).is_none()));
        }
    }

    #[test]
    fn nothing_outside_a_grid() {
        let f = Frame { width: 400, height: 300, origin: Point::new(0, 0), bgra: [30, 30, 30, 255].repeat(400 * 300) };
        assert!(find_item_cell(&f, Point::new(200, 150), 1.0, &UiTheme::default()).is_none());
    }

    #[test]
    fn a_brighter_top_border_is_still_a_border() {
        // The first row of the stash: its top line is drawn twice, brighter than
        // the others, and even more over a light background.
        let pitch = 84;
        for line in [[106, 113, 111], [128, 135, 134]] {
            let mut f = grid(pitch, 5, 4);
            for x in 0..f.width as usize {
                f.bgra[x * 4..x * 4 + 3].copy_from_slice(&[line[2], line[1], line[0]]);
            }
            let cells = find_item_cells(&f, 4.0 / 3.0, &UiTheme::default());
            assert_eq!(cells.iter().filter(|c| c.rect.top == f.origin.y + 1).count(), 5, "{line:?}");
        }
    }

    #[test]
    fn a_dim_dot_does_not_cut_the_name() {
        // "Out. Méd": the dot is too dim to count as text.
        let pitch = 84;
        let mut f = grid(pitch, 5, 4);
        let first_word = 3 * pitch - 12 - 14;
        for y in pitch + 4..pitch + 12 {
            let i = ((y * f.width as i32 + first_word) * 4) as usize;
            f.bgra[i..i + 3].copy_from_slice(&[220, 220, 220]);
        }
        let c = find_item_cell(&f, Point::new(500 + pitch + 20, 300 + pitch + 40), 4.0 / 3.0, &UiTheme::default()).unwrap();
        assert!(c.name.unwrap().left <= 500 + first_word);
    }
}
