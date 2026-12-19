//! Infobulle de survol.
//!
//! En 1.3.5, l'infobulle est un rectangle à fond noir pur bordé d'un liseré gris
//! d'un pixel, contenant le nom complet de l'objet en blanc. Elle est ancrée au
//! curseur : en 1080p, son bord gauche est ~10 px à droite du curseur et son
//! bord bas ~10 px au-dessus (hauteur ~40 px). Près des bords de l'écran, le
//! jeu peut la décaler : on la cherche donc dans une zone autour du curseur,
//! et on retient le candidat le plus proche de la position attendue.

use crate::theme::UiTheme;
use serde::Serialize;
use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Infobulle trouvée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TooltipBox {
    /// Cadre complet, liseré compris.
    pub rect: Rect,
    /// Intérieur (zone du texte), liseré exclu.
    pub text: Rect,
}

/// Décalage attendu du coin haut-gauche par rapport au curseur, en 1080p.
const ANCHOR_DX: f32 = 10.0;
const ANCHOR_DY: f32 = -49.0;

/// Zone de recherche autour du curseur, en 1080p.
fn search_area(cursor: Point, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round() as i32;
    Rect::new(cursor.x - s(650.0), cursor.y - s(140.0), cursor.x + s(650.0), cursor.y + s(140.0))
}

/// Cherche l'infobulle près du curseur.
///
/// `scale` est l'échelle de l'interface (1.0 en 1080p, 1.333 en 1440p).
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
            let x1 = x - 1; // dernier pixel du liseré haut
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

/// Vérifie qu'un liseré haut `[x0, x1]` à la ligne `y` ferme bien un cadre
/// noir ; renvoie le cadre en coordonnées locales.
fn check_box(frame: &Frame, theme: &UiTheme, x0: u32, y: u32, x1: u32, min_h: u32, max_h: u32) -> Option<Rect> {
    // Juste sous le liseré : la marge intérieure, noire.
    let inner = (x0 + 1..x1).filter(|&x| theme.is_tooltip_fill(frame.rgb(x, y + 1))).count() as u32;
    if inner * 10 < (x1 - x0 - 1) * 8 {
        return None;
    }
    // Descente le long du bord gauche.
    let mut y2 = y + 1;
    while y2 < frame.height && y2 - y <= max_h && theme.is_tooltip_border(frame.rgb(x0, y2)) {
        y2 += 1;
    }
    let y2 = y2 - 1; // dernière ligne du liseré gauche = ligne du liseré bas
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
        // fond gris moyen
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
        // Curseur local (100, 100) ; infobulle attendue en (110, 51).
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
        // On efface le liseré droit : cadre ouvert.
        for y in 51..91u32 {
            let i = ((y * 400 + 299) * 4) as usize;
            f.bgra[i..i + 4].copy_from_slice(&[60, 60, 60, 255]);
        }
        assert!(find_tooltip(&f, Point::new(1100, 600), 1.0, &t).is_none());
        let tiny = synthetic(400, 200, &[Rect::new(110, 51, 120, 60)], &t);
        assert!(find_tooltip(&tiny, Point::new(1100, 600), 1.0, &t).is_none());
    }
}
