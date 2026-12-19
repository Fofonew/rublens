//! Fenêtres d'inspection.
//!
//! En 1.3.5, chaque fenêtre a une barre de titre de couleur unie, avec une
//! loupe, le nom complet de l'objet, puis un bouton de fermeture rouge sombre
//! (croix blanche) à droite. Plusieurs fenêtres peuvent être ouvertes et
//! empilées en cascade : on les renvoie toutes.
//!
//! Méthode :
//! 1. on repère les boutons rouges (rares à l'écran), on vérifie qu'ils sont
//!    posés sur une barre de titre et on mesure cette barre ;
//! 2. pour les fenêtres dont le bouton est hors champ (coupé par le bord de la
//!    capture), on repère le début de la barre de titre et la loupe blanche
//!    qui précède le nom.

use crate::theme::UiTheme;
use serde::Serialize;
use ts_capture::Frame;
use ts_platform::Rect;

/// Fenêtre d'inspection trouvée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InspectWindow {
    /// Barre de titre (partie visible ; ~20 px de haut en 1080p).
    pub title_bar: Rect,
    /// Bouton de fermeture, s'il est visible.
    pub close_button: Option<Rect>,
    /// Zone du nom de l'objet : entre la loupe et le bouton.
    pub title_text: Rect,
}

/// Cherche toutes les fenêtres d'inspection visibles, de haut en bas.
pub fn find_inspect_windows(frame: &Frame, scale: f32, theme: &UiTheme) -> Vec<InspectWindow> {
    let scale = scale.max(0.5);
    let (w, h) = (frame.width, frame.height);
    let min_btn = (9.0 * scale) as u32;
    let max_btn = (40.0 * scale) as u32;
    let mut visited = vec![false; (w * h) as usize];
    let mut out = Vec::new();
    let mut stack = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            if visited[idx] || !theme.is_close_red(frame.rgb(x, y)) {
                continue;
            }
            // Remplissage (4-connexité) de la tache rouge.
            let (mut l, mut t, mut r, mut b, mut n) = (x, y, x, y, 0u32);
            visited[idx] = true;
            stack.push((x, y));
            while let Some((cx, cy)) = stack.pop() {
                n += 1;
                (l, t, r, b) = (l.min(cx), t.min(cy), r.max(cx), b.max(cy));
                let neighbours = [(cx.wrapping_sub(1), cy), (cx + 1, cy), (cx, cy.wrapping_sub(1)), (cx, cy + 1)];
                for (nx, ny) in neighbours {
                    if nx < w && ny < h {
                        let ni = (ny * w + nx) as usize;
                        if !visited[ni] && theme.is_close_red(frame.rgb(nx, ny)) {
                            visited[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let (bw, bh) = (r - l + 1, b - t + 1);
            let squareish = bw * 10 >= bh * 6 && bh * 10 >= bw * 6;
            // La croix blanche occupe une partie du bouton : remplissage partiel.
            let filled = n * 10 >= bw * bh * 4;
            if (min_btn..=max_btn).contains(&bw)
                && (min_btn..=max_btn).contains(&bh)
                && squareish
                && filled
                && let Some(win) = measure_bar(frame, theme, scale, Rect::new(l as i32, t as i32, r as i32 + 1, b as i32 + 1))
            {
                out.push(win);
            }
        }
    }
    find_by_magnifier(frame, theme, scale, &mut out);
    out.sort_by_key(|w| (w.title_bar.top, w.title_bar.left));
    out
}

/// Fenêtres repérées par le début de leur barre de titre et leur loupe, si
/// elles n'ont pas déjà été trouvées par leur bouton.
fn find_by_magnifier(frame: &Frame, theme: &UiTheme, scale: f32, out: &mut Vec<InspectWindow>) {
    let is_bar = |x: i32, y: i32| {
        x >= 0 && y >= 0 && (x as u32) < frame.width && (y as u32) < frame.height && theme.is_title_bar(frame.rgb(x as u32, y as u32))
    };
    let min_run = (150.0 * scale) as i32;
    let (w, h) = (frame.width as i32, frame.height as i32);
    let (ox, oy) = (frame.origin.x, frame.origin.y);
    for y in 1..h {
        let mut x = 0;
        while x < w {
            if !is_bar(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && is_bar(x, y) {
                x += 1;
            }
            // Ligne du haut de la barre, assez longue, avec un vrai bord gauche.
            if x - x0 < min_run || x0 == 0 || is_bar(x0 + 3, y - 1) {
                continue;
            }
            let probe = x0 + 3;
            let mut bottom = y;
            while is_bar(probe, bottom + 1) {
                bottom += 1;
            }
            let bar_h = (bottom - y + 1) as f32;
            if bar_h < 16.0 * scale || bar_h > 23.0 * scale {
                continue;
            }
            // Loupe : pixels clairs juste après le début de la barre.
            let (mx0, mx1) = (x0 + (8.0 * scale) as i32, x0 + (24.0 * scale) as i32);
            let bright = (y..=bottom)
                .flat_map(|yy| (mx0..mx1).map(move |xx| (xx, yy)))
                .filter(|&(xx, yy)| xx < w && frame.rgb(xx as u32, yy as u32).iter().all(|&c| c >= 140))
                .count();
            if bright < 6 {
                continue;
            }
            let title_bar = Rect::new(x0 + ox, y + oy, x + ox, bottom + 1 + oy);
            let known = out.iter().any(|o| (o.title_bar.top - title_bar.top).abs() <= 2 && (o.title_bar.left - title_bar.left).abs() <= 3);
            if known {
                continue;
            }
            let title_text = Rect::new(x0 + (26.0 * scale) as i32 + ox, y + oy, x + ox, bottom + 1 + oy);
            out.push(InspectWindow { title_bar, close_button: None, title_text });
        }
    }
}

/// Mesure la barre de titre autour d'un bouton (coordonnées locales) et
/// renvoie la fenêtre en coordonnées du bureau virtuel.
fn measure_bar(frame: &Frame, theme: &UiTheme, scale: f32, btn: Rect) -> Option<InspectWindow> {
    let is_bar = |x: i32, y: i32| {
        x >= 0 && y >= 0 && (x as u32) < frame.width && (y as u32) < frame.height && theme.is_title_bar(frame.rgb(x as u32, y as u32))
    };
    // Colonne de référence juste à gauche du bouton.
    let probe_x = btn.left - (3.0 * scale).max(2.0) as i32;
    let mid_y = (btn.top + btn.bottom) / 2;
    if !is_bar(probe_x, mid_y) {
        return None;
    }
    let mut top = mid_y;
    while is_bar(probe_x, top - 1) {
        top -= 1;
    }
    let mut bottom = mid_y;
    while is_bar(probe_x, bottom + 1) {
        bottom += 1;
    }
    let bar_h = (bottom - top + 1) as f32;
    if bar_h < 16.0 * scale || bar_h > 23.0 * scale {
        return None;
    }
    // Bords gauche et droit, sur la ligne juste sous le haut de la barre
    // (au-dessus du texte).
    let row = top + 1;
    let mut left = probe_x;
    while is_bar(left - 1, row) {
        left -= 1;
    }
    let mut right = btn.right;
    while is_bar(right, row) {
        right += 1;
    }
    if ((btn.left - left) as f32) < 60.0 * scale {
        return None;
    }
    let ox = frame.origin.x;
    let oy = frame.origin.y;
    let abs = |r: Rect| Rect::new(r.left + ox, r.top + oy, r.right + ox, r.bottom + oy);
    let title_bar = Rect::new(left, top, right, bottom + 1);
    // Le texte commence après la loupe (~26 px en 1080p), sauf si la fenêtre
    // déborde à gauche de l'image (loupe hors champ).
    let text_left = if left == 0 { 0 } else { left + (26.0 * scale) as i32 };
    let title_text = Rect::new(text_left, top, btn.left - (4.0 * scale) as i32, bottom + 1);
    Some(InspectWindow { title_bar: abs(title_bar), close_button: Some(abs(btn)), title_text: abs(title_text) })
}
