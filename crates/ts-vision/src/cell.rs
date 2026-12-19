//! Objet d'une grille (inventaire, coffre, butin) et son nom court.
//!
//! En 1.3.5, chaque objet posé dans une grille est entouré d'un liseré
//! gris-bleu (≈ RVB 80, 88, 88), sur une grille de 63 px en 1080p ; son nom
//! court est écrit en blanc, cerné de noir, dans le coin haut-droit. Lire ce
//! nom ne demande pas d'attendre l'infobulle : c'est la lecture la plus rapide.
//!
//! Depuis le curseur, on relève les liserés candidats à gauche, à droite, puis
//! en haut et en bas. Une paire n'est retenue que si l'écart tombe sur un
//! nombre entier de cases : un trait gris dans le dessin d'une icône ne tombe
//! presque jamais juste.

use crate::theme::UiTheme;
use serde::Serialize;
use ts_capture::Frame;
use ts_platform::{Point, Rect};

/// Côté d'une case en 1080p (liseré compris).
pub const CELL_PX: f32 = 63.0;
/// Taille maximale d'un objet cherchée autour du curseur, en cases.
pub const MAX_CELLS: u32 = 7;

/// Objet trouvé sous le curseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ItemCell {
    /// Cadre de l'objet (entre les liserés), pixels du bureau.
    pub rect: Rect,
    /// Taille en cases (largeur, hauteur).
    pub cells: (u32, u32),
    /// Texte du nom court (coin haut-droit), s'il est visible.
    pub name: Option<Rect>,
}

/// Cherche l'objet de grille sous le curseur.
///
/// `scale` est l'échelle de l'interface (1.0 en 1080p, 1.333 en 1440p).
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

    // Liserés verticaux près de la ligne du curseur.
    let col = |x: i32| fraction(local.y - half..local.y + half, |y| border(frame, theme, x, y)) >= 0.9;
    let lefts = candidates((local.x - reach).max(0)..=local.x, true, col);
    let rights = candidates(local.x..=(local.x + reach).min(w - 1), false, col);
    let (left, right, cols) = best_pair(&lefts, &rights, pitch)?;

    // Liserés horizontaux sur toute la largeur trouvée.
    let row = |y: i32| fraction(left + 2..right - 1, |x| border(frame, theme, x, y)) >= 0.85;
    let tops = candidates((local.y - reach).max(0)..=local.y, true, row);
    let bottoms = candidates(local.y..=(local.y + reach).min(h - 1), false, row);
    let (top, bottom, rows) = best_pair(&tops, &bottoms, pitch)?;

    // Les liserés verticaux doivent tenir sur toute la hauteur (une infobulle
    // peut en masquer une partie).
    let full = |x: i32| fraction(top + 1..bottom, |y| border(frame, theme, x, y));
    if full(left) < 0.5 || full(right) < 0.5 {
        return None;
    }

    let rect = Rect::new(left + 1 + frame.origin.x, top + 1 + frame.origin.y, right + frame.origin.x, bottom + frame.origin.y);
    let name = name_text(frame, Rect::new(left + 1, top + 1, right, bottom), scale)
        .map(|r| Rect::new(r.left + frame.origin.x, r.top + frame.origin.y, r.right + frame.origin.x, r.bottom + frame.origin.y));
    Some(ItemCell { rect, cells: (cols, rows), name })
}

/// Zone (locale) du nom court : en haut de l'objet, le texte clair calé à
/// droite. On part du bord droit et on remonte les colonnes claires tant que
/// les blancs restent ceux d'un mot (lettres, espaces).
fn name_text(frame: &Frame, item: Rect, scale: f32) -> Option<Rect> {
    let band_h = (13.0 * scale).round() as i32;
    let band = Rect::new(item.left, item.top, item.right, (item.top + band_h).min(item.bottom));
    let lit = |x: i32| (band.top..band.bottom).any(|y| bright(frame.rgb(x as u32, y as u32)));
    // Étiquette posée par le joueur (fond rouge, bleu…) à gauche du nom : on
    // s'arrête à son fond coloré.
    let tag_min = ((band.bottom - band.top) as f32 * 0.4) as usize;
    let tag = |x: i32| (band.top..band.bottom).filter(|&y| saturated(frame.rgb(x as u32, y as u32))).count() >= tag_min;
    // Espace entre deux mots (« Razor HD Gen.2 ») : ~7 px en 1440p.
    let max_gap = (9.0 * scale).round() as i32;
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
    // Marge d'un ou deux pixels : le liseré noir des lettres aide l'OCR.
    let m = (1.5 * scale).round() as i32;
    Rect::new(leftmost - m, y0 - m, first + m + 1, y1 + m + 1).intersect(&band)
}

/// Positions où `test` est vrai, en partant du curseur : la première de chaque
/// trait (un liseré fait un ou deux pixels d'épaisseur).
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

/// La paire (avant, après) la plus serrée dont l'écart fait un nombre entier
/// de cases ; renvoie aussi ce nombre.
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

/// Fond d'étiquette : couleur franche.
#[inline]
fn saturated([r, g, b]: [u8; 3]) -> bool {
    let (lo, hi) = (r.min(g).min(b), r.max(g).max(b));
    hi >= 110 && hi - lo >= 90
}

/// Pixel du texte : clair et peu saturé.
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

    /// Grille de `cols` × `rows` cases de `pitch` px, liserés d'un pixel, avec
    /// un objet de 2×1 en (1, 1) et un « nom » clair dans son coin haut-droit.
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
                // Pas de liseré entre les deux cases de l'objet 2×1.
                let inside_item = x == 2 * pitch && y > pitch && y < 2 * pitch;
                put(x, y, if on_line && !inside_item { LINE } else { BG });
            }
        }
        // « Nom » : 3 traits clairs en haut à droite de l'objet.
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
        // Curseur dans la moitié gauche de l'objet.
        let c = find_item_cell(&f, Point::new(500 + pitch + 20, 300 + pitch + 40), 4.0 / 3.0, &t).unwrap();
        assert_eq!(c.cells, (2, 1));
        assert_eq!(c.rect, Rect::new(500 + pitch + 1, 300 + pitch + 1, 500 + 3 * pitch, 300 + 2 * pitch));
        let name = c.name.unwrap();
        assert!(name.right >= 500 + 3 * pitch - 4 && name.left <= 500 + 3 * pitch - 12, "{name:?}");
    }

    #[test]
    fn ignores_lines_that_are_off_the_grid() {
        let pitch = 84;
        let mut f = grid(pitch, 5, 4);
        // Trait vertical gris dans le dessin de l'objet, hors grille.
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
    fn nothing_outside_a_grid() {
        let f = Frame { width: 400, height: 300, origin: Point::new(0, 0), bgra: [30, 30, 30, 255].repeat(400 * 300) };
        assert!(find_item_cell(&f, Point::new(200, 150), 1.0, &UiTheme::default()).is_none());
    }
}
