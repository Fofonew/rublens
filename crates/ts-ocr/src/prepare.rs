//! Préparation d'une zone de texte avant OCR.

use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Options de préparation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prepare {
    /// Facteur d'agrandissement (1 = aucun). Les moteurs lisent mal les
    /// textes de moins d'une vingtaine de pixels de haut.
    pub upscale: u32,
    /// Texte clair sur fond sombre → texte sombre sur fond clair.
    pub invert: bool,
    /// Marge ajoutée autour du texte, en pixels de l'image d'origine.
    pub padding: u32,
    /// Niveau de gris = plus petite composante plutôt que luminance : un texte
    /// blanc reste clair, un fond coloré (dessin d'icône) s'assombrit et
    /// disparaît après inversion.
    pub min_channel: bool,
}

impl Default for Prepare {
    fn default() -> Self {
        Prepare { upscale: 2, invert: true, padding: 6, min_channel: false }
    }
}

impl Prepare {
    /// Libellé court pour les mesures (`x2-inv`).
    pub fn label(&self) -> String {
        format!("x{}{}{}", self.upscale, if self.invert { "-inv" } else { "" }, if self.min_channel { "-min" } else { "" })
    }
}

/// Découpe `rect` (coordonnées du bureau virtuel) dans `frame` et la prépare :
/// niveaux de gris, inversion éventuelle, marge de la couleur du fond,
/// agrandissement bilinéaire. `None` si la zone est hors de l'image.
pub fn prepare(frame: &Frame, rect: Rect, opts: Prepare) -> Option<Frame> {
    let crop = frame.crop(rect)?;
    let (w, h) = (crop.width as usize, crop.height as usize);
    // Niveaux de gris (luminance), inversés si demandé.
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
    // Marge : couleur du fond = médiane du bord.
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
        // Centre du pixel de sortie dans l'image source.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invert_pad_and_upscale() {
        // 2×1 : un pixel blanc, un pixel noir.
        let f = Frame { width: 2, height: 1, origin: Point::new(10, 10), bgra: vec![255, 255, 255, 255, 0, 0, 0, 255] };
        // Sans agrandissement : inversion exacte, marge couleur du fond.
        let out = prepare(&f, Rect::new(10, 10, 12, 11), Prepare { upscale: 1, invert: true, padding: 1, min_channel: false }).unwrap();
        assert_eq!((out.width, out.height), (4, 3));
        assert_eq!(out.rgb(1, 1), [0, 0, 0]); // le blanc devient noir
        assert_eq!(out.rgb(2, 1), [255, 255, 255]);
        assert_eq!(out.rgb(0, 0), [255, 255, 255]); // marge
        // Agrandi ×2 (bilinéaire) : dimensions doublées, contraste conservé.
        let big = prepare(&f, Rect::new(10, 10, 12, 11), Prepare { upscale: 2, invert: true, padding: 1, min_channel: false }).unwrap();
        assert_eq!((big.width, big.height), (8, 6));
        assert!(big.rgb(2, 2)[0] < big.rgb(5, 2)[0]);
        assert!(prepare(&f, Rect::new(0, 0, 5, 5), Prepare::default()).is_none());
    }
}
