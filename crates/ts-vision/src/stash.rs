//! The stash on the inventory screen: which rows are visible, the count of a
//! stack, the found in raid tick.
//!
//! The scroll bar tells which rows are visible, so nothing has to be stitched
//! from one image to the next. Measured on 3440×1440 captures of 1.3.5, with a
//! stash scrolled by 0, 3, 14 and 15 rows.

use crate::Frame;
use crate::cell::CELL_PX;
use crate::digits;
use ts_platform::{Point, Rect};

/// Columns of the stash, whatever its size.
pub const COLUMNS: i32 = 10;
/// Right border of the grid from the middle of the screen, at 1080p.
const RIGHT: f32 = 935.25;
/// Top of the scroll bar, and lowest point where it is seen, at 1080p.
const BAR_TOP: f32 = 81.0;
const BAR_BOTTOM: f32 = 948.0;
/// The bar is within this distance after the grid, at 1080p.
const BAR_REACH: f32 = 12.0;
/// Top border of the first row when nothing is scrolled, at 1080p.
const FIRST_ROW: f32 = 79.5;
/// Rows that the length of the handle stands for.
const HANDLE_ROWS: f32 = 15.13;
/// Shortest handle, at 1080p.
const MIN_HANDLE: f32 = 24.0;
/// How much brighter the borders are than what is between them.
const MIN_CONTRAST: f32 = 8.0;
/// The same around one empty cell, on each side: about 7 on
/// real captures, 0 inside a window.
const MIN_BORDER: f32 = 3.0;

/// Visible part of the stash.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StashGrid {
    /// Top left corner of the first whole row on screen.
    pub origin: Point,
    /// Side of a cell, border included.
    pub pitch: f32,
    /// Row of the stash at `origin`, counted from 0.
    pub first_row: i32,
    /// Whole rows on screen.
    pub rows: i32,
}

impl StashGrid {
    /// Row and column of an item, if it sits on the grid. What is in a window
    /// opened over the stash does not.
    pub fn place(&self, item: Rect) -> Option<(i32, i32)> {
        let index = |v: i32| {
            let cells = v as f32 / self.pitch;
            ((cells - cells.round()).abs() * self.pitch <= 0.04 * self.pitch).then_some(cells.round() as i32)
        };
        // The borders are outside of the item.
        let (col, row) = (index(item.left - 1 - self.origin.x)?, index(item.top - 1 - self.origin.y)?);
        ((0..COLUMNS).contains(&col) && (0..self.rows).contains(&row)).then_some((row + self.first_row, col))
    }

    /// Cell on screen, without its borders.
    pub fn cell(&self, row: i32, col: i32) -> Rect {
        let at = |origin: i32, n: i32| origin + (n as f32 * self.pitch).round() as i32;
        let row = row - self.first_row;
        Rect::new(at(self.origin.x, col) + 1, at(self.origin.y, row) + 1, at(self.origin.x, col + 1), at(self.origin.y, row + 1))
    }
}

/// Part of the screen to capture for [`find_stash`].
pub fn stash_area(game: Rect, scale: f32) -> Rect {
    let px = |v: f32| (v * scale).round() as i32;
    let right = (game.left + game.right) / 2 + px(RIGHT);
    let left = right - (COLUMNS as f32 * CELL_PX * scale).round() as i32;
    let area = Rect::new(left - 2, game.top + px(FIRST_ROW) - 2, right + px(BAR_REACH), game.top + px(BAR_BOTTOM));
    area.intersect(&game).unwrap_or(area)
}

/// Finds the stash in a capture of [`stash_area`]. `None` on another screen.
pub fn find_stash(frame: &Frame, scale: f32) -> Option<StashGrid> {
    let pitch = CELL_PX * scale;
    let px = |v: f32| (v * scale).round() as i32;
    let (w, h) = (frame.width as i32, frame.height as i32);
    let (left, right) = (2, 2 + (COLUMNS as f32 * pitch).round() as i32);
    if w <= right || h < (3.0 * pitch) as i32 {
        return None;
    }
    let level = |x: i32, y: i32| f32::from(frame.rgb(x as u32, y as u32).into_iter().min().unwrap_or(0));

    // Handle of the scroll bar: the longest light run on the right of the grid.
    let light = |x: i32, y: i32| {
        let [r, g, b] = frame.rgb(x as u32, y as u32);
        r > 150 && g > 160 && b > 165
    };
    let run = |x: i32| {
        let (mut best, mut start) = ((0, 0), None);
        for y in 0..=h {
            match (y < h && light(x, y), start) {
                (true, None) => start = Some(y),
                (false, Some(s)) => {
                    best = best.max((y - s, s));
                    start = None;
                }
                _ => {}
            }
        }
        best
    };
    let (length, top) = (right + 1..w).map(run).max()?;
    if length < px(MIN_HANDLE) {
        return None;
    }

    // Borders between the cells, at the same distance from each other.
    let mean = |n: i32, f: &dyn Fn(i32) -> f32| (0..n).step_by(3).map(f).sum::<f32>() / ((n + 2) / 3) as f32;
    let column = |x: i32| mean(h, &|y| level(x, y));
    let line = |i: i32| left + (i as f32 * pitch).round() as i32;
    let on = (0..=COLUMNS).map(|i| (-1..=1).map(|d| column(line(i) + d)).fold(0.0, f32::max)).sum::<f32>() / (COLUMNS + 1) as f32;
    let off = (0..COLUMNS).map(|i| column(line(i) + (pitch * 0.25) as i32)).sum::<f32>() / COLUMNS as f32;
    if on - off < MIN_CONTRAST {
        return None;
    }
    let row: Vec<f32> = (0..h).map(|y| mean(right - left - 4, &|x| level(left + 2 + x, y))).collect();
    let score = |phase: i32| {
        let lines: Vec<f32> =
            (0..).map(|i| phase + (i as f32 * pitch).round() as i32).take_while(|&y| y < h).map(|y| row[y as usize]).collect();
        lines.iter().sum::<f32>() / lines.len() as f32
    };
    let scores: Vec<f32> = (0..pitch as i32).map(score).collect();
    let phase = (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b]))?;
    let average = scores.iter().sum::<f32>() / scores.len() as f32;
    if scores[phase] - average < MIN_CONTRAST {
        return None;
    }

    let bar_top = px(BAR_TOP) - (px(FIRST_ROW) - 2);
    let scrolled = (top - bar_top).max(0) as f32 / length as f32 * HANDLE_ROWS;
    let first_row = (scrolled + (phase as f32 - 2.0) / pitch).round() as i32;
    Some(StashGrid {
        origin: Point::new(frame.origin.x + left, frame.origin.y + phase as i32),
        pitch,
        first_row,
        rows: ((h - phase as i32) as f32 / pitch) as i32,
    })
}

/// Nothing in this cell, and no window over it: a plain dark square between
/// the borders of the grid.
pub fn is_empty(frame: &Frame, cell: Rect) -> bool {
    let Some(r) = frame.to_local(cell) else { return false };
    let inset = (r.width() / 14).max(2) as i32;
    let (mut low, mut high) = ([255u8; 3], [0u8; 3]);
    for y in (r.top + inset..r.bottom - inset).step_by(2) {
        for x in (r.left + inset..r.right - inset).step_by(2) {
            let c = frame.rgb(x as u32, y as u32);
            for i in 0..3 {
                low[i] = low[i].min(c[i]);
                high[i] = high[i].max(c[i]);
            }
        }
    }
    if !(0..3).all(|i| high[i] - low[i] <= 26 && high[i] <= 90) {
        return false;
    }
    // A window has no border there.
    let level = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, frame.width as i32 - 1), y.clamp(0, frame.height as i32 - 1));
        frame.rgb(x as u32, y as u32).into_iter().map(f32::from).sum::<f32>() / 3.0
    };
    let along = |from: i32, to: i32, f: &dyn Fn(i32) -> f32| {
        let (from, to) = (from + inset, to - inset);
        (from..to).step_by(2).map(f).sum::<f32>() / ((to - from + 1) / 2).max(1) as f32
    };
    let column = |x: i32| along(r.top, r.bottom, &|y| level(x, y));
    let row = |y: i32| along(r.left, r.right, &|x| level(x, y));
    let side = |line: &dyn Fn(i32) -> f32, at: i32| (at - 1..=at + 1).map(line).fold(0.0, f32::max);
    let inside = column((r.left + r.right) / 2);
    [side(&column, r.left - 1), side(&column, r.right), side(&row, r.top - 1), side(&row, r.bottom)]
        .into_iter()
        .all(|border| border - inside >= MIN_BORDER)
}

/// Count written in the bottom right corner of an item; `None` for a single
/// item, or one with a wear or a charge ("40/40").
pub fn stack(frame: &Frame, item: Rect, scale: f32) -> Option<u32> {
    let px = |v: f32| (v * scale).round() as i32;
    let corner = Rect::new(item.left.max(item.right - px(60.0)), item.bottom - px(15.5), item.right, item.bottom);
    digits::read_count(&frame.crop(corner)?, scale)
}

/// Found in raid: a tick in a circle, in the bottom right corner or just above
/// the count.
pub fn found_in_raid(frame: &Frame, item: Rect, scale: f32) -> bool {
    // From the size of the template to the size on screen.
    let k = scale / TICK_SCALE;
    let level = |x: i32, y: i32| {
        let (x, y) = (x - frame.origin.x, y - frame.origin.y);
        let inside = x >= 0 && y >= 0 && x < frame.width as i32 && y < frame.height as i32;
        if inside { f32::from(frame.rgb(x as u32, y as u32).into_iter().max().unwrap_or(0)) } else { 0.0 }
    };
    let between = |x: f32, y: f32| {
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        (level(x, y) * (1.0 - fx) + level(x + 1, y) * fx) * (1.0 - fy) + (level(x, y + 1) * (1.0 - fx) + level(x + 1, y + 1) * fx) * fy
    };
    let template: Vec<f32> = TICK.iter().flat_map(|r| r.bytes()).map(|b| if b == b'.' { 0.0 } else { f32::from(b - b'0') }).collect();
    let columns = TICK[0].len();
    [TICK_UP, TICK_UP_COUNT].into_iter().any(|up| {
        let (left, top) = (item.right as f32 - TICK_LEFT * k, item.bottom as f32 - up * k);
        (-2..=2).any(|dy| {
            (-1..=1).any(|dx| {
                let at = |i: usize| ((i % columns) as f32 * k + left + dx as f32, (i / columns) as f32 * k + top + dy as f32);
                let seen: Vec<f32> = (0..template.len()).map(at).map(|(x, y)| between(x, y)).collect();
                digits::correlation(&seen, &template) >= TICK_LIKENESS
            })
        })
    })
}

/// Measured on 480 corners: 0.66 at worst for a tick, over a light icon; 0.52
/// at best for anything else.
const TICK_LIKENESS: f32 = 0.6;
/// Interface scale of the template (1440p), and its place from the bottom right
/// corner: alone, or above a count.
const TICK_SCALE: f32 = 4.0 / 3.0;
const TICK_LEFT: f32 = 20.0;
const TICK_UP: f32 = 19.0;
const TICK_UP_COUNT: f32 = 36.0;
/// Mean of five ticks on a dark background, in ten levels.
#[rustfmt::skip]
const TICK: [&str; 16] = [
    ".....1111........",
    "....24666421.121.",
    "..13665556542453.",
    ".136643234666874.",
    ".26631....369852.",
    "1564121...47862..",
    "165446311478862..",
    "175358644777672..",
    "175327888854572..",
    "166312688523762..",
    ".46521245225841..",
    ".1575322335662...",
    "..25865447863....",
    "...247788742.....",
    "....1223321......",
    ".................",
];

#[cfg(test)]
mod tests {
    use super::*;

    const SCALE: f32 = 4.0 / 3.0;
    const GAME: Rect = Rect::new(0, 0, 2560, 1440);

    fn fill(f: &mut Frame, r: Rect, [red, g, b]: [u8; 3]) {
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                let i = (((y - f.origin.y) as u32 * f.width + (x - f.origin.x) as u32) * 4) as usize;
                f.bgra[i..i + 4].copy_from_slice(&[b, g, red, 255]);
            }
        }
    }

    /// Empty stash scrolled by `rows`, with a handle of 238 pixels, as captured.
    fn stash(rows: i32) -> Frame {
        let area = stash_area(GAME, SCALE);
        let mut f = Frame {
            width: area.width(),
            height: area.height(),
            origin: Point::new(area.left, area.top),
            bgra: vec![14; (area.width() * area.height() * 4) as usize],
        };
        let (left, top) = (area.left + 2, area.top + 2);
        for i in 0..=COLUMNS {
            fill(&mut f, Rect::new(left + i * 84, area.top, left + i * 84 + 1, area.bottom), [73, 81, 84]);
        }
        for y in (top..area.bottom).step_by(84) {
            fill(&mut f, Rect::new(left, y, left + 840, y + 1), [73, 81, 84]);
        }
        let bar = 108 + (rows as f32 * 15.73).round() as i32;
        fill(&mut f, Rect::new(left + 845, bar, left + 852, (bar + 238).min(area.bottom)), [190, 206, 220]);
        f
    }

    #[test]
    fn the_scroll_bar_gives_the_first_row() {
        for rows in [0, 3, 14, 15, 40] {
            let grid = find_stash(&stash(rows), SCALE).expect("stash");
            assert_eq!((grid.first_row, grid.rows), (rows, 13));
            assert_eq!(grid.place(grid.cell(rows + 2, 9)), Some((rows + 2, 9)));
            // In a window opened over the stash.
            let c = grid.cell(rows + 2, 4);
            assert_eq!(grid.place(Rect::new(c.left + 20, c.top, c.right + 20, c.bottom)), None);
        }
    }

    #[test]
    fn another_screen_is_not_the_stash() {
        let mut no_bar = stash(0);
        let area = no_bar.rect();
        fill(&mut no_bar, Rect::new(area.right - 14, area.top, area.right, area.bottom), [14, 14, 14]);
        assert_eq!(find_stash(&no_bar, SCALE), None);
        // A light bar, but no cells.
        let mut no_grid = stash(0);
        fill(&mut no_grid, Rect::new(area.left, area.top, area.right - 14, area.bottom), [14, 14, 14]);
        assert_eq!(find_stash(&no_grid, SCALE), None);
    }

    #[test]
    fn an_empty_cell_holds_nothing_at_all() {
        let mut f = stash(0);
        let grid = find_stash(&f, SCALE).unwrap();
        let cell = grid.cell(1, 1);
        assert!(is_empty(&f, cell) && !found_in_raid(&f, cell, SCALE));
        fill(&mut f, Rect::new(cell.left + 30, cell.top + 30, cell.left + 40, cell.top + 40), [90, 60, 40]);
        assert!(!is_empty(&f, cell));
        // The black body of a window opened over the stash.
        let cell = grid.cell(2, 2);
        assert!(is_empty(&f, cell));
        fill(&mut f, Rect::new(cell.left - 20, cell.top - 20, cell.right + 20, cell.bottom - 10), [1; 3]);
        assert!(!is_empty(&f, cell));
    }

    #[test]
    fn the_tick_is_seen_alone_or_above_a_count() {
        for up in [TICK_UP, TICK_UP_COUNT] {
            let mut f = stash(0);
            let cell = find_stash(&f, SCALE).unwrap().cell(2, 3);
            for (y, row) in TICK.iter().enumerate() {
                for (x, b) in row.bytes().enumerate() {
                    let level = if b == b'.' { 40 } else { 40 + (b - b'0') * 16 };
                    let (x, y) = (cell.right - TICK_LEFT as i32 + x as i32, cell.bottom - up as i32 + y as i32);
                    fill(&mut f, Rect::new(x, y, x + 1, y + 1), [level; 3]);
                }
            }
            assert!(found_in_raid(&f, cell, SCALE), "{up}");
        }
    }
}
