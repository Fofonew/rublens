//! Hover tooltip.
//!
//! In 1.3.5, the tooltip is a pure black rectangle with a one-pixel grey
//! border, holding the full item name in white. It is anchored to the cursor:
//! in 1080p, its left edge is ~10 px right of the cursor and its bottom edge
//! ~10 px above it (height ~40 px). Near the screen edges, the game may shift
//! it: so we search an area around the cursor, and keep the candidate closest
//! to the expected position.

use crate::theme::UiTheme;
use serde::Serialize;
use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Tooltip found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TooltipBox {
    /// Whole frame, border included.
    pub rect: Rect,
    /// Inside (text area), border excluded.
    pub text: Rect,
}

/// Expected offset of the top-left corner from the cursor, in 1080p.
const ANCHOR_DX: f32 = 10.0;
const ANCHOR_DY: f32 = -49.0;

/// Search area around the cursor, in 1080p.
fn search_area(cursor: Point, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round() as i32;
    Rect::new(cursor.x - s(650.0), cursor.y - s(140.0), cursor.x + s(650.0), cursor.y + s(140.0))
}

/// Looks for the tooltip near the cursor.
///
/// `scale` is the interface scale (1.0 in 1080p, 1.333 in 1440p).
pub fn find_tooltip(frame: &Frame, cursor: Point, scale: f32, theme: &UiTheme) -> Option<TooltipBox> {
    let area = frame.to_local(search_area(cursor, scale))?;
    let scale = scale.max(0.5);
    let min_w = (24.0 * scale) as u32;
    let min_h = (16.0 * scale) as u32;
    let max_h = (420.0 * scale) as u32;
    let expected = Point::new(cursor.x + (ANCHOR_DX * scale) as i32, cursor.y + (ANCHOR_DY * scale) as i32);

    let mut best: Option<(i64, TooltipBox)> = None;
    let (x_end, y_end) = (area.right as u32, area.bottom as u32);
    for y in area.top as u32..y_end.saturating_sub(1) {
        let mut x = area.left as u32;
        while x < x_end {
            if !theme.is_tooltip_border(frame.rgb(x, y)) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < x_end && theme.is_tooltip_border(frame.rgb(x, y)) {
                x += 1;
            }
            let x1 = x - 1; // last pixel of the top border
            if x1 - x0 + 1 < min_w {
                continue;
            }
            if let Some(b) = check_box(frame, theme, x0, y, x1, min_h, max_h) {
                let r = Rect::new(b.left + frame.origin.x, b.top + frame.origin.y, b.right + frame.origin.x, b.bottom + frame.origin.y);
                let found = TooltipBox { rect: r, text: Rect::new(r.left + 1, r.top + 1, r.right - 1, r.bottom - 1) };
                let d = i64::from((r.left - expected.x).abs()) + i64::from((r.top - expected.y).abs());
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, found));
                }
            }
        }
    }
    best.map(|(_, b)| b)
}

/// Does a tooltip seem to cover a part of `area`? Quick test on that part alone:
/// the top or the bottom edge of a tooltip, with its black margin next to it.
/// `find_tooltip` tells for sure.
pub fn tooltip_over(frame: &Frame, area: Rect, scale: f32, theme: &UiTheme) -> bool {
    let Some(area) = frame.to_local(area) else { return false };
    let min_run = ((8.0 * scale) as i32).max(4);
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let rgb = |x: i32, y: i32| frame.rgb((area.left + x) as u32, (area.top + y) as u32);
    // Rows of the margin looked at on each side of the edge.
    const MARGIN: i32 = 3;
    let black = |x0: i32, x1: i32, y: i32| {
        (0..height).contains(&y) && (x0..x1).filter(|&x| theme.is_tooltip_fill(rgb(x, y))).count() as i32 * 10 >= (x1 - x0) * 9
    };
    (0..height).any(|y| {
        let mut x = 0;
        while x < width {
            let x0 = x;
            while x < width && theme.is_tooltip_border(rgb(x, y)) {
                x += 1;
            }
            // The corner belongs to the side edge, not to the margin.
            if x - x0 >= min_run && [-1, 1].iter().any(|side| (1..=MARGIN).all(|d| black(x0 + 1, x - 1, y + side * d))) {
                return true;
            }
            x += 1;
        }
        false
    })
}

/// Checks that a top border `[x0, x1]` at row `y` does close a black frame;
/// returns the frame in local coordinates.
fn check_box(frame: &Frame, theme: &UiTheme, x0: u32, y: u32, x1: u32, min_h: u32, max_h: u32) -> Option<Rect> {
    // Just below the border: the inner margin, black.
    let inner = (x0 + 1..x1).filter(|&x| theme.is_tooltip_fill(frame.rgb(x, y + 1))).count() as u32;
    if inner * 10 < (x1 - x0 - 1) * 8 {
        return None;
    }
    // Walk down the left edge.
    let mut y2 = y + 1;
    while y2 < frame.height && y2 - y <= max_h && theme.is_tooltip_border(frame.rgb(x0, y2)) {
        y2 += 1;
    }
    let y2 = y2 - 1; // last row of the left border = row of the bottom border
    if y2 - y + 1 < min_h || y2 - y > max_h {
        return None;
    }
    let ratio = |n: u32, d: u32| n * 10 >= d * 9;
    let bottom = (x0..=x1).filter(|&x| theme.is_tooltip_border(frame.rgb(x, y2))).count() as u32;
    let right = (y..=y2).filter(|&yy| theme.is_tooltip_border(frame.rgb(x1, yy))).count() as u32;
    (ratio(bottom, x1 - x0 + 1) && ratio(right, y2 - y + 1)).then(|| Rect::new(x0 as i32, y as i32, x1 as i32 + 1, y2 as i32 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(w: u32, h: u32, boxes: &[Rect], theme: &UiTheme) -> Frame {
        let mut f = Frame { width: w, height: h, origin: Point::new(1000, 500), bgra: vec![0; (w * h * 4) as usize] };
        // mid-grey background
        for px in f.bgra.as_chunks_mut::<4>().0 {
            *px = [60, 60, 60, 255];
        }
        let [r, g, b] = theme.tooltip_border;
        for bx in boxes {
            for y in bx.top..bx.bottom {
                for x in bx.left..bx.right {
                    let edge = y == bx.top || y == bx.bottom - 1 || x == bx.left || x == bx.right - 1;
                    let i = ((y as u32 * w + x as u32) * 4) as usize;
                    f.bgra[i..i + 4].copy_from_slice(&if edge { [b, g, r, 255] } else { [0, 0, 0, 255] });
                }
            }
        }
        f
    }

    #[test]
    fn finds_synthetic_box_and_prefers_expected_anchor() {
        let t = UiTheme::default();
        // Local cursor (100, 100); tooltip expected at (110, 51).
        let near = Rect::new(110, 51, 300, 91);
        let far = Rect::new(400, 120, 600, 160);
        let f = synthetic(700, 200, &[far, near], &t);
        let got = find_tooltip(&f, Point::new(1100, 600), 1.0, &t).unwrap();
        assert_eq!(got.rect, Rect::new(1110, 551, 1300, 591));
        assert_eq!(got.text, Rect::new(1111, 552, 1299, 590));
    }

    #[test]
    fn rejects_open_or_tiny_frames() {
        let t = UiTheme::default();
        let mut f = synthetic(400, 200, &[Rect::new(110, 51, 300, 91)], &t);
        // Erase the right border: open frame.
        for y in 51..91u32 {
            let i = ((y * 400 + 299) * 4) as usize;
            f.bgra[i..i + 4].copy_from_slice(&[60, 60, 60, 255]);
        }
        assert!(find_tooltip(&f, Point::new(1100, 600), 1.0, &t).is_none());
        let tiny = synthetic(400, 200, &[Rect::new(110, 51, 120, 60)], &t);
        assert!(find_tooltip(&tiny, Point::new(1100, 600), 1.0, &t).is_none());
    }
}
