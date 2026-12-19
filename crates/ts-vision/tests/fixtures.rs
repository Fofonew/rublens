//! Tests sur de vraies captures de Tarkov 1.3.5 (3440×1440, échelle 1.333).
//!
//! Les extraits de `fixtures/` ne contiennent que l'interface du jeu.

use std::path::PathBuf;
use ts_platform::{Point, Rect};
use ts_vision::{Frame, UiTheme, find_inspect_windows, find_tooltip, signature};

const SCALE: f32 = 4.0 / 3.0;

fn load(name: &str) -> Frame {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    Frame::load_png(&p, Point::new(0, 0)).unwrap()
}

/// Curseur dans les extraits d'infobulle.
const CURSOR: Point = Point::new(100, 117);

#[test]
fn tooltip_short_name() {
    let f = load("tooltip_salewa.png");
    let b = find_tooltip(&f, CURSOR, SCALE, &UiTheme::default()).expect("infobulle");
    // Relevé sur la capture : liseré de x 113 à 323, y 52 à 104.
    assert_eq!(b.rect, Rect::new(113, 52, 324, 105));
    assert_eq!((b.rect.left - CURSOR.x, b.rect.top - CURSOR.y), (13, -65));
}

#[test]
fn tooltip_long_name() {
    let f = load("tooltip_long.png");
    let b = find_tooltip(&f, CURSOR, SCALE, &UiTheme::default()).expect("infobulle");
    assert_eq!((b.rect.left, b.rect.top, b.rect.height()), (113, 52, 53));
    assert_eq!(b.rect.width(), 345);
}

#[test]
fn no_tooltip() {
    let f = load("tooltip_none.png");
    assert_eq!(find_tooltip(&f, CURSOR, SCALE, &UiTheme::default()), None);
}

#[test]
fn tooltips_differ_by_signature() {
    let t = UiTheme::default();
    let a = load("tooltip_salewa.png");
    let b = load("tooltip_long.png");
    let ba = find_tooltip(&a, CURSOR, SCALE, &t).unwrap();
    let bb = find_tooltip(&b, CURSOR, SCALE, &t).unwrap();
    assert_eq!(signature(&a, ba.text), signature(&a, ba.text));
    assert_ne!(signature(&a, ba.text), signature(&b, bb.text));
}

#[test]
fn single_inspect_window() {
    let f = load("inspect_single.png");
    let w = find_inspect_windows(&f, SCALE, &UiTheme::default());
    assert_eq!(w.len(), 1, "{w:?}");
    let bar = w[0].title_bar;
    // Barre de titre relevée : x 367 à 1428, y 450 à 476 dans la capture
    // d'origine, soit -340 / -430 dans l'extrait.
    assert_eq!((bar.left, bar.top, bar.bottom), (27, 20, 47));
    assert!((1086..=1090).contains(&bar.right), "{bar:?}");
    assert!(w[0].title_text.left > bar.left && w[0].title_text.right < w[0].close_button.unwrap().left);
}

#[test]
fn stacked_inspect_windows() {
    let f = load("inspect_stack.png");
    let w = find_inspect_windows(&f, SCALE, &UiTheme::default());
    assert_eq!(w.len(), 3, "{w:?}");
    // Cascade : chaque fenêtre est plus bas et plus à droite que la précédente.
    assert!(w[0].title_bar.top < w[1].title_bar.top && w[1].title_bar.top < w[2].title_bar.top);
    let btn = |i: usize| w[i].close_button.expect("bouton visible").left;
    assert!(btn(0) < btn(1) && btn(1) < btn(2));
    for win in &w {
        // 27 px, ou une ligne de moins si la fenêtre précédente la recouvre.
        assert!((26..=27).contains(&win.title_bar.height()), "{win:?}");
        assert_eq!(win.title_bar.left, 0, "fenêtre coupée par le bord gauche de l'extrait");
    }
}

#[test]
fn inspect_windows_with_close_button_out_of_frame() {
    // Trois fenêtres en cascade, coupées à droite : boutons invisibles.
    let f = load("inspect_cut.png");
    let w = find_inspect_windows(&f, SCALE, &UiTheme::default());
    assert_eq!(w.len(), 3, "{w:?}");
    for win in &w {
        assert!(win.close_button.is_none());
        assert!((26..=27).contains(&win.title_bar.height()), "{win:?}");
        assert_eq!(win.title_bar.right, f.width as i32, "barre coupée par le bord droit");
    }
    assert!(w[0].title_bar.left < w[1].title_bar.left && w[1].title_bar.left < w[2].title_bar.left);
}

#[test]
fn no_inspect_window_in_tooltip_crop() {
    for name in ["tooltip_salewa.png", "tooltip_long.png", "tooltip_none.png"] {
        assert!(find_inspect_windows(&load(name), SCALE, &UiTheme::default()).is_empty(), "{name}");
    }
}
