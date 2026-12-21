//! Preparing a text region before OCR.

use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Preparation options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prepare {
    /// Upscaling factor (1 = none). The engines read text under about twenty
    /// pixels high poorly.
    pub upscale: u32,
    /// Light text on a dark background → dark text on a light background.
    pub invert: bool,
    /// Padding added around the text, in pixels of the original image.
    pub padding: u32,
    /// Grey level = smallest component rather than luminance: white text stays
    /// light, a coloured background (icon artwork) gets darker and disappears
    /// after inversion.
    pub min_channel: bool,
}

impl Default for Prepare {
    fn default() -> Self {
        Prepare { upscale: 2, invert: true, padding: 6, min_channel: false }
    }
}

impl Prepare {
    /// Short label for measurements (`x2-inv`).
    pub fn label(&self) -> String {
        format!("x{}{}{}", self.upscale, if self.invert { "-inv" } else { "" }, if self.min_channel { "-min" } else { "" })
    }
}

/// Crops `rect` (virtual desktop coordinates) from `frame` and prepares it:
/// greyscale, optional inversion, padding in the background colour, bilinear
/// upscaling. `None` if the region is outside the image.
pub fn prepare(frame: &Frame, rect: Rect, opts: Prepare) -> Option<Frame> {
    let crop = frame.crop(rect)?;
    let (w, h) = (crop.width as usize, crop.height as usize);
    // Greyscale (luminance), inverted if requested.
    let mut gray: Vec<u8> = (0..w * h)
        .map(|i| {
            let p = &crop.bgra[i * 4..i * 4 + 3];
            let l = if opts.min_channel {
                p[0].min(p[1]).min(p[2])
            } else {
                ((u32::from(p[2]) * 299 + u32::from(p[1]) * 587 + u32::from(p[0]) * 114) / 1000) as u8
            };
            if opts.invert { 255 - l } else { l }
        })
        .collect();
    // Padding: background colour = median of the border.
    let pad = opts.padding as usize;
    let (pw, ph) = (w + 2 * pad, h + 2 * pad);
    if pad > 0 {
        let mut border: Vec<u8> = (0..w).flat_map(|x| [gray[x], gray[(h - 1) * w + x]]).collect();
        border.sort_unstable();
        let bg = border[border.len() / 2];
        let mut padded = vec![bg; pw * ph];
        for y in 0..h {
            padded[(y + pad) * pw + pad..(y + pad) * pw + pad + w].copy_from_slice(&gray[y * w..(y + 1) * w]);
        }
        gray = padded;
    }
    let k = opts.upscale.max(1) as usize;
    let (ow, oh) = (pw * k, ph * k);
    let mut bgra = Vec::with_capacity(ow * oh * 4);
    for oy in 0..oh {
        // Centre of the output pixel in the source image.
        let sy = ((oy as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (ph - 1) as f32);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(ph - 1);
        for ox in 0..ow {
            let sx = ((ox as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (pw - 1) as f32);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(pw - 1);
            let at = |x: usize, y: usize| f32::from(gray[y * pw + x]);
            let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
            let bot = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
            let v = (top * (1.0 - fy) + bot * fy).round() as u8;
            bgra.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Some(Frame { width: ow as u32, height: oh as u32, origin: Point::new(0, 0), bgra })
}

/// Stretches the grey levels of a prepared (dark text on light background)
/// image: the text becomes black and anything lighter than three quarters of
/// the way to the background becomes white. A hovered item cell has a light
/// grey background that would otherwise stay as a grey box behind the
/// letters, with white halos from their outline, and the engine fails.
pub fn stretch_levels(img: &mut Frame) {
    let mut hist = [0u32; 256];
    for p in img.bgra.as_chunks::<4>().0 {
        hist[usize::from(p[0])] += 1;
    }
    let total: u32 = hist.iter().sum();
    let percentile = |q: f32| {
        let target = (total as f32 * q) as u32;
        let mut acc = 0;
        hist.iter()
            .position(|&n| {
                acc += n;
                acc > target
            })
            .unwrap_or(255) as f32
    };
    let (lo, median) = (percentile(0.02), percentile(0.5));
    let hi = lo + (median - lo) * 0.75;
    if hi - lo < 16.0 {
        return; // flat image: nothing to stretch
    }
    for p in img.bgra.as_chunks_mut::<4>().0 {
        let v = ((f32::from(p[0]) - lo) * 255.0 / (hi - lo)).clamp(0.0, 255.0).round() as u8;
        p[..3].fill(v);
    }
}

/// The image `times` times side by side. Windows OCR finds no text at all in a
/// two-letter word on its own ("EC"), but reads a line of them.
pub fn repeat_across(image: &Frame, times: u32) -> Frame {
    let row = image.width as usize * 4;
    let bgra = image.bgra.chunks_exact(row.max(1)).flat_map(|line| line.repeat(times as usize)).collect();
    Frame { width: image.width * times, height: image.height, origin: image.origin, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_side_by_side() {
        // 2×2, value = pixel index.
        let bgra = (0..4u8).flat_map(|i| [i, i, i, 255]).collect();
        let f = Frame { width: 2, height: 2, origin: ts_platform::Point::new(0, 0), bgra };
        let r = repeat_across(&f, 3);
        assert_eq!((r.width, r.height), (6, 2));
        let row = |y: u32| (0..6).map(|x| r.rgb(x, y)[0]).collect::<Vec<_>>();
        assert_eq!(row(0), [0, 1, 0, 1, 0, 1]);
        assert_eq!(row(1), [2, 3, 2, 3, 2, 3]);
    }

    #[test]
    fn stretching_turns_a_hover_highlight_white() {
        // Inverted hovered cell: grey background (165), white halos (240),
        // dark letters (20).
        let values: Vec<u8> = [165u8; 60].into_iter().chain([240; 20]).chain([20; 20]).collect();
        let mut img =
            Frame { width: 100, height: 1, origin: Point::new(0, 0), bgra: values.iter().flat_map(|&v| [v, v, v, 255]).collect() };
        stretch_levels(&mut img);
        assert_eq!(img.rgb(0, 0), [255, 255, 255], "background");
        assert_eq!(img.rgb(70, 0), [255, 255, 255], "halo");
        assert_eq!(img.rgb(90, 0), [0, 0, 0], "letters");
        // A flat image is left alone.
        let mut flat = Frame { width: 2, height: 1, origin: Point::new(0, 0), bgra: vec![200, 200, 200, 255, 205, 205, 205, 255] };
        stretch_levels(&mut flat);
        assert_eq!(flat.rgb(0, 0), [200, 200, 200]);
    }

    #[test]
    fn invert_pad_and_upscale() {
        // 2×1: one white pixel, one black pixel.
        let f = Frame { width: 2, height: 1, origin: Point::new(10, 10), bgra: vec![255, 255, 255, 255, 0, 0, 0, 255] };
        // Without upscaling: exact inversion, padding in the background colour.
        let out = prepare(&f, Rect::new(10, 10, 12, 11), Prepare { upscale: 1, invert: true, padding: 1, min_channel: false }).unwrap();
        assert_eq!((out.width, out.height), (4, 3));
        assert_eq!(out.rgb(1, 1), [0, 0, 0]); // white becomes black
        assert_eq!(out.rgb(2, 1), [255, 255, 255]);
        assert_eq!(out.rgb(0, 0), [255, 255, 255]); // padding
        // Upscaled ×2 (bilinear): doubled size, contrast kept.
        let big = prepare(&f, Rect::new(10, 10, 12, 11), Prepare { upscale: 2, invert: true, padding: 1, min_channel: false }).unwrap();
        assert_eq!((big.width, big.height), (8, 6));
        assert!(big.rgb(2, 2)[0] < big.rgb(5, 2)[0]);
        assert!(prepare(&f, Rect::new(0, 0, 5, 5), Prepare::default()).is_none());
    }
}
