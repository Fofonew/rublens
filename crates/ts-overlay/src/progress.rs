//! Loading bar: a thin line along the bottom of the item being read, so the
//! player sees that something is happening before the card shows.

use crate::style::Color;
use ts_platform::Rect;

/// One sweep of the moving segment.
pub const PERIOD_MS: u64 = 1000;
/// Length of the moving segment, as a share of the bar.
const SEGMENT: f32 = 0.35;
/// Opacity of the track under the segment.
const TRACK_ALPHA: f32 = 0.45;

/// Bar for an item at `cell` (desktop pixels), at UI scale `scale`: inside
/// the item frame, along its bottom edge. `None` if the item is too small.
pub fn bar_rect(cell: Rect, scale: f32) -> Option<Rect> {
    let inset = (2.0 * scale).round().max(1.0) as i32;
    let thickness = (3.0 * scale).round().max(2.0) as i32;
    let r = Rect::new(cell.left + inset, cell.bottom - inset - thickness, cell.right - inset, cell.bottom - inset);
    (r.right - r.left >= 8 && r.bottom > r.top).then_some(r)
}

/// Draws the bar at animation `phase` (0 to 1) into premultiplied BGRA
/// `pixels` of size `width × height`.
pub fn draw_bar(pixels: &mut [u8], width: u32, height: u32, phase: f32, accent: Color) {
    let w = width as f32;
    // The segment enters on the left and leaves on the right.
    let eased = phase.clamp(0.0, 1.0);
    let eased = eased * eased * (3.0 - 2.0 * eased);
    let start = (eased * (1.0 + SEGMENT) - SEGMENT) * w;
    let end = start + SEGMENT * w;
    for y in 0..height {
        for x in 0..width {
            // Coverage of this pixel by the segment, for smooth edges.
            let (x0, x1) = (x as f32, x as f32 + 1.0);
            let cover = (x1.min(end) - x0.max(start)).clamp(0.0, 1.0);
            let a = cover * accent.a + (1.0 - cover) * TRACK_ALPHA;
            let (r, g, b) = (accent.r * cover, accent.g * cover, accent.b * cover);
            let i = ((y * width + x) * 4) as usize;
            pixels[i] = (b * 255.0).round() as u8;
            pixels[i + 1] = (g * 255.0).round() as u8;
            pixels[i + 2] = (r * 255.0).round() as u8;
            pixels[i + 3] = (a * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_sits_inside_the_bottom_of_the_item() {
        let cell = Rect::new(100, 200, 184, 284);
        let bar = bar_rect(cell, 1.333).unwrap();
        assert!(bar.left > cell.left && bar.right < cell.right);
        assert!(bar.bottom < cell.bottom && bar.top > cell.top + 70);
        assert_eq!(bar.bottom - bar.top, 4);
        assert!(bar_rect(Rect::new(0, 0, 6, 6), 1.0).is_none());
    }

    #[test]
    fn the_segment_moves_across_the_track() {
        let gold = Color { r: 0.9, g: 0.7, b: 0.3, a: 1.0 };
        let (w, h) = (40u32, 3u32);
        let lit = |phase: f32| {
            let mut px = vec![0u8; (w * h * 4) as usize];
            draw_bar(&mut px, w, h, phase, gold);
            // Columns of the first row where the segment is drawn.
            (0..w).filter(|&x| px[(x * 4 + 3) as usize] > 200).collect::<Vec<_>>()
        };
        let middle = lit(0.5);
        assert!(!middle.is_empty() && middle.len() < w as usize / 2);
        let late = lit(0.8);
        assert!(late.first() > middle.first(), "the segment moves right");
        // Track only, at the start of a sweep.
        assert!(lit(0.0).is_empty());
        // Premultiplied: colour never exceeds alpha.
        let mut px = vec![0u8; (w * h * 4) as usize];
        draw_bar(&mut px, w, h, 0.5, gold);
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }
}
