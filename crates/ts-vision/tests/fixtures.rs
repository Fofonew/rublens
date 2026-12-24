//! Tests on real Tarkov 1.3.5 captures (3440×1440, scale 1.333).
//!
//! The crops in `fixtures/` contain only the game interface.

use std::path::PathBuf;
use ts_platform::{Point, Rect};
use ts_vision::{Frame, UiTheme, find_inspect_windows, find_tooltip, read_amount, signature};

const SCALE: f32 = 4.0 / 3.0;

fn load(name: &str) -> Frame {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    Frame::load_png(&p, Point::new(0, 0)).unwrap()
}

/// Cursor in the tooltip crops.
const CURSOR: Point = Point::new(100, 117);

#[test]
fn tooltip_short_name() {
    let f = load("tooltip_salewa.png");
    let b = find_tooltip(&f, CURSOR, SCALE, &UiTheme::default()).expect("tooltip");
    // Measured on the capture: border from x 113 to 323, y 52 to 104.
    assert_eq!(b.rect, Rect::new(113, 52, 324, 105));
    assert_eq!((b.rect.left - CURSOR.x, b.rect.top - CURSOR.y), (13, -65));
}

#[test]
fn tooltip_long_name() {
    let f = load("tooltip_long.png");
    let b = find_tooltip(&f, CURSOR, SCALE, &UiTheme::default()).expect("tooltip");
    assert_eq!((b.rect.left, b.rect.top, b.rect.height()), (113, 52, 53));
    assert_eq!(b.rect.width(), 345);
}

#[test]
fn prices_of_the_offer_window() {
    let f = load("offer_prices.png");
    let read = |x, y| read_amount(&f, Point::new(x, y), SCALE).map(|r| r.0);
    assert_eq!(read(135, 17), Some(17_777));
    assert_eq!(read(130, 42), Some(26_693));
    assert_eq!(read(130, 67), Some(55_000));
    // On the label, there is no amount.
    assert_eq!(read(75, 17), None);
}

/// The 6 of "68 000" looks almost as much like a 5 when its frame is half a
/// pixel off.
#[test]
fn every_price_of_the_offer_window_from_anywhere_on_it() {
    let f = load("offer_prices_min.png");
    for (top, price) in [(13, 68_000), (38, 80_286), (64, 89_900)] {
        // Down to the underline: the currency sign, lower, is not closer.
        for (dy, x) in [0, 4, 8, 12, 14].into_iter().flat_map(|dy| (95..=160).step_by(13).map(move |x| (dy, x))) {
            let read = read_amount(&f, Point::new(x, top + dy), SCALE).map(|r| r.0);
            assert_eq!(read, Some(price), "({x}, {})", top + dy);
        }
    }
}

#[test]
fn price_of_the_flea_list() {
    let f = load("flea_price.png");
    let (value, r) = read_amount(&f, Point::new(75, 30), SCALE).unwrap();
    assert_eq!(value, 22_000);
    // The currency sign is not part of the number.
    assert!(r.right < 135, "{r:?}");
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
    // Measured title bar: x 367 to 1428, y 450 to 476 in the original
    // capture, that is -340 / -430 in the crop.
    assert_eq!((bar.left, bar.top, bar.bottom), (27, 20, 47));
    assert!((1086..=1090).contains(&bar.right), "{bar:?}");
    assert!(w[0].title_text.left > bar.left && w[0].title_text.right < w[0].close_button.unwrap().left);
}

#[test]
fn stacked_inspect_windows() {
    let f = load("inspect_stack.png");
    let w = find_inspect_windows(&f, SCALE, &UiTheme::default());
    assert_eq!(w.len(), 3, "{w:?}");
    // Cascade: each window is lower and further right than the previous one.
    assert!(w[0].title_bar.top < w[1].title_bar.top && w[1].title_bar.top < w[2].title_bar.top);
    let btn = |i: usize| w[i].close_button.expect("visible button").left;
    assert!(btn(0) < btn(1) && btn(1) < btn(2));
    for win in &w {
        // 27 px, or one row less if the previous window covers it.
        assert!((26..=27).contains(&win.title_bar.height()), "{win:?}");
        assert_eq!(win.title_bar.left, 0, "window cut by the left edge of the crop");
    }
}

#[test]
fn inspect_windows_with_close_button_out_of_frame() {
    // Three cascaded windows, cut on the right: buttons not visible.
    let f = load("inspect_cut.png");
    let w = find_inspect_windows(&f, SCALE, &UiTheme::default());
    assert_eq!(w.len(), 3, "{w:?}");
    for win in &w {
        assert!(win.close_button.is_none());
        assert!((26..=27).contains(&win.title_bar.height()), "{win:?}");
        assert_eq!(win.title_bar.right, f.width as i32, "bar cut by the right edge");
    }
    assert!(w[0].title_bar.left < w[1].title_bar.left && w[1].title_bar.left < w[2].title_bar.left);
}

#[test]
fn no_inspect_window_in_tooltip_crop() {
    for name in ["tooltip_salewa.png", "tooltip_long.png", "tooltip_none.png"] {
        assert!(find_inspect_windows(&load(name), SCALE, &UiTheme::default()).is_empty(), "{name}");
    }
}
