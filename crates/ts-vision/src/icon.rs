//! Item icon comparison.
//!
//! Many items share a short name ("Bandage", "M62", "GEN M3"…), and OCR on the
//! icon text is sometimes garbled. Comparing the captured icon with the
//! reference icon of each text candidate tells them apart: colours and shapes
//! differ even when names match.
//!
//! Both images are resampled to [`ICON_CELL_PX`] pixels per grid cell. The
//! comparison ignores the frame, the top band (short name) and the bottom band
//! (stack count, found-in-raid mark), and uses a zero-mean normalised cross
//! correlation per colour channel: the highlight the game draws on the hovered
//! cell changes brightness and contrast, not the correlation.

use ts_capture::Frame;
use ts_core::RgbImage;
use ts_platform::Rect;

/// Pixels per grid cell of the reference icons (tarkov.dev grid images).
pub const ICON_CELL_PX: u32 = 64;
/// Ignored frame around the icon, in reference pixels.
const BORDER: usize = 3;
/// Ignored top band (short name), in reference pixels.
const TOP_BAND: usize = 14;
/// Ignored bottom band (counts, found-in-raid mark), in reference pixels.
const BOTTOM_BAND: usize = 14;

/// Captured icon, resampled and ready to compare.
#[derive(Debug, Clone, PartialEq)]
pub struct IconSample {
    width: usize,
    height: usize,
    rgb: Vec<[f32; 3]>,
    mask: Vec<bool>,
}

impl IconSample {
    /// Samples the item at `rect` (desktop pixels) in `frame`, whose size is
    /// `cells` grid cells. `None` if the item is not fully inside the frame.
    pub fn from_frame(frame: &Frame, rect: Rect, cells: (u32, u32)) -> Option<IconSample> {
        let local = frame.to_local(rect)?;
        if local.width() != rect.width() || local.height() != rect.height() || local.width() < 8 || local.height() < 8 {
            return None;
        }
        let (x0, y0) = (local.left as u32, local.top as u32);
        let at = |x: usize, y: usize| {
            let [r, g, b] = frame.rgb(x0 + x as u32, y0 + y as u32);
            [f32::from(r), f32::from(g), f32::from(b)]
        };
        Some(Self::build(at, local.width() as usize, local.height() as usize, cells))
    }

    /// Samples an RGB image covering `cells` grid cells.
    pub fn from_image(img: &RgbImage, cells: (u32, u32)) -> Option<IconSample> {
        if img.width < 8 || img.height < 8 {
            return None;
        }
        let at = |x: usize, y: usize| {
            let [r, g, b] = img.pixel(x as u32, y as u32);
            [f32::from(r), f32::from(g), f32::from(b)]
        };
        Some(Self::build(at, img.width as usize, img.height as usize, cells))
    }

    fn build(at: impl Fn(usize, usize) -> [f32; 3], sw: usize, sh: usize, cells: (u32, u32)) -> IconSample {
        let width = (cells.0.max(1) * ICON_CELL_PX) as usize;
        let height = (cells.1.max(1) * ICON_CELL_PX) as usize;
        let rgb = resample(&at, sw, sh, width, height);
        let mask = (0..height)
            .flat_map(|y| {
                (0..width)
                    .map(move |x| x >= BORDER && x + BORDER < width && y >= BORDER.max(TOP_BAND) && y + BORDER.max(BOTTOM_BAND) < height)
            })
            .collect();
        IconSample { width, height, rgb, mask }
    }

    /// Similarity with a reference icon, from -1 (opposite) to 1 (same). A
    /// reference drawn for the other orientation (item rotated in the stash)
    /// is compared both ways round. `None` if the reference is unusable.
    pub fn similarity(&self, reference: &RgbImage) -> Option<f32> {
        // Reference aspect ratio is the transpose of ours: the item lies rotated.
        let rotated = self.width != self.height && reference.width as usize * self.width == reference.height as usize * self.height;
        let candidates: Vec<RgbImage> =
            if rotated { vec![rotate(reference, true), rotate(reference, false)] } else { vec![reference.clone()] };
        candidates
            .iter()
            .filter_map(|r| {
                let at = |x: usize, y: usize| {
                    let [red, g, b] = r.pixel(x as u32, y as u32);
                    [f32::from(red), f32::from(g), f32::from(b)]
                };
                (r.width >= 8 && r.height >= 8).then(|| resample(&at, r.width as usize, r.height as usize, self.width, self.height))
            })
            .map(|other| zncc(&self.rgb, &other, &self.mask))
            .reduce(f32::max)
    }
}

/// Box-filter resampling (area average): no aliasing when shrinking.
fn resample(at: &impl Fn(usize, usize) -> [f32; 3], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<[f32; 3]> {
    let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    let mut out = Vec::with_capacity(dw * dh);
    for dy in 0..dh {
        let (y0, y1) = (dy as f32 * fy, (dy + 1) as f32 * fy);
        for dx in 0..dw {
            let (x0, x1) = (dx as f32 * fx, (dx + 1) as f32 * fx);
            let mut acc = [0.0f32; 3];
            let mut total = 0.0f32;
            let mut y = y0.floor() as usize;
            while (y as f32) < y1 && y < sh {
                let wy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).max(0.0);
                let mut x = x0.floor() as usize;
                while (x as f32) < x1 && x < sw {
                    let w = wy * (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.0);
                    let p = at(x, y);
                    for c in 0..3 {
                        acc[c] += p[c] * w;
                    }
                    total += w;
                    x += 1;
                }
                y += 1;
            }
            out.push(if total > 0.0 { acc.map(|v| v / total) } else { acc });
        }
    }
    out
}

/// Zero-mean normalised cross-correlation, averaged over the three channels.
fn zncc(a: &[[f32; 3]], b: &[[f32; 3]], mask: &[bool]) -> f32 {
    let mut sum = 0.0;
    for c in 0..3 {
        let pairs = || a.iter().zip(b).zip(mask).filter(|&(_, &m)| m).map(|((p, q), _)| (p[c], q[c]));
        let n = pairs().count().max(1) as f32;
        let (ma, mb) = pairs().fold((0.0, 0.0), |(sa, sb), (p, q)| (sa + p, sb + q));
        let (ma, mb) = (ma / n, mb / n);
        let (mut cov, mut va, mut vb) = (0.0f32, 0.0f32, 0.0f32);
        for (p, q) in pairs() {
            cov += (p - ma) * (q - mb);
            va += (p - ma) * (p - ma);
            vb += (q - mb) * (q - mb);
        }
        // A flat channel carries no shape: it counts as neutral.
        sum += if va < 1e-3 || vb < 1e-3 { 0.0 } else { cov / (va.sqrt() * vb.sqrt()) };
    }
    sum / 3.0
}

/// Quarter turn of an image, clockwise or counter-clockwise.
fn rotate(img: &RgbImage, clockwise: bool) -> RgbImage {
    let (w, h) = (img.width, img.height);
    let mut pixels = Vec::with_capacity(img.pixels.len());
    for y in 0..w {
        for x in 0..h {
            let p = if clockwise { img.pixel(y, h - 1 - x) } else { img.pixel(w - 1 - y, x) };
            pixels.extend_from_slice(&p);
        }
    }
    RgbImage { width: h, height: w, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_platform::Point;

    /// Test icon: a diagonal colour gradient with a bright blob, `cells`
    /// cells at `px` pixels per cell.
    fn icon(cells: (u32, u32), px: u32, seed: u32) -> RgbImage {
        let (w, h) = (cells.0 * px, cells.1 * px);
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let blob = ((u - 0.3 - 0.1 * seed as f32).powi(2) + (v - 0.55).powi(2)).sqrt() < 0.2;
                let r = if blob { 230.0 } else { 40.0 + 120.0 * u };
                let g = 60.0 + 100.0 * v * (seed as f32 + 1.0).recip();
                let b = if seed.is_multiple_of(2) { 50.0 + 150.0 * (1.0 - u) } else { 50.0 + 150.0 * v };
                pixels.extend_from_slice(&[r as u8, g as u8, b as u8]);
            }
        }
        RgbImage { width: w, height: h, pixels }
    }

    fn frame_of(img: &RgbImage, brighten: f32) -> Frame {
        let bgra = img
            .pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| {
                let f = |v: u8| (f32::from(v) * brighten + 12.0).min(255.0) as u8;
                [f(p[2]), f(p[1]), f(p[0]), 255]
            })
            .collect();
        Frame { width: img.width, height: img.height, origin: Point::new(100, 50), bgra }
    }

    #[test]
    fn same_icon_matches_even_highlighted_and_scaled() {
        // The game draws the cell at 84 px in 1440p and brightens it on hover.
        let captured = frame_of(&icon((1, 2), 84, 0), 1.15);
        let rect = Rect::from_xywh(100, 50, 84, 168);
        let sample = IconSample::from_frame(&captured, rect, (1, 2)).unwrap();
        let same = sample.similarity(&icon((1, 2), 64, 0)).unwrap();
        let other = sample.similarity(&icon((1, 2), 64, 3)).unwrap();
        assert!(same > 0.95, "same icon: {same}");
        assert!(same - other > 0.2, "same {same} vs other {other}");
    }

    #[test]
    fn a_rotated_item_matches_its_upright_reference() {
        let upright = icon((2, 1), 64, 1);
        let in_stash = rotate(&upright, true);
        let sample = IconSample::from_image(&in_stash, (1, 2)).unwrap();
        let score = sample.similarity(&upright).unwrap();
        assert!(score > 0.95, "rotated: {score}");
    }

    #[test]
    fn items_outside_the_frame_are_not_sampled() {
        let captured = frame_of(&icon((1, 1), 64, 0), 1.0);
        assert!(IconSample::from_frame(&captured, Rect::from_xywh(140, 50, 64, 64), (1, 1)).is_none());
    }

    #[test]
    fn rotation_round_trips() {
        let img = icon((2, 1), 8, 2);
        assert_eq!(rotate(&rotate(&img, true), false), img);
    }
}
