//! Off-screen rendering (nothing is shown).
#![cfg(windows)]

use ts_overlay::{Accent, Card, Row, Style, Tone, render_preview};

fn sample() -> Card {
    Card {
        banner: None,
        title: "Salewa first aid kit".into(),
        subtitle: Some("PvP · 1×2 · 2 cases".into()),
        rows: vec![
            Row::new("Flea (récent)", "21 500 ₽").detail("10 750 /case"),
            Row::new("Moyenne 24 h", "22 870 ₽").detail("▲ 3,4 %").accent(Accent::Normal),
            Row::new("Therapist", "14 200 ₽").detail("7 100 /case"),
            Row::new("Meilleure vente", "Flea · net 19 860 ₽").accent(Accent::Best),
        ],
        footer: Some("Prix relevés il y a 6 min".into()),
        tone: Tone::Normal,
    }
}

/// Composites over a dark background and saves the image, for inspection.
fn save(name: &str, w: u32, h: u32, bgra: &[u8]) {
    let out = ts_overlay::flatten(bgra, [27, 26, 24]);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let frame = ts_capture::Frame { width: w, height: h, origin: ts_platform::Point::new(0, 0), bgra: out };
    frame.save_png(&dir.join(name)).unwrap();
}

/// Pixels close to this color.
fn count(bgra: &[u8], c: ts_overlay::Color) -> usize {
    let near = |v: u8, w: f32| (f32::from(v) - w * 255.0).abs() < 4.0;
    bgra.as_chunks::<4>().0.iter().filter(|p| near(p[2], c.r) && near(p[1], c.g) && near(p[0], c.b)).count()
}

#[test]
fn the_banner_is_a_band_of_its_color_above_the_same_card() {
    let style = Style::default();
    let (w, h, plain) = render_preview(&sample(), &style, 1.0).unwrap();
    for (mark, name) in [(ts_overlay::Mark::Rare, "rare"), (ts_overlay::Mark::BestOnSale, "best"), (ts_overlay::Mark::Skip, "skip")] {
        let card = Card { banner: Some((mark, "★  Keep".into())), ..sample() };
        let (bw, bh, bgra) = render_preview(&card, &style, 1.0).unwrap();
        save(&format!("banner-{name}.png"), bw, bh, &bgra);
        assert_eq!(bw, w);
        assert!(bh > h + 15, "{bh} / {h}");
        let band = (bw * (bh - h)) as usize;
        assert!(count(&bgra, mark.color(&style.palette)) > count(&plain, mark.color(&style.palette)) + band / 2);
    }
}

#[test]
fn marked_labels_are_filled() {
    let style = Style::default();
    let tag = |i: i32, mark| ts_overlay::Tag {
        cell: ts_platform::Rect::from_xywh(i * 64, 0, 63, 63),
        kind: ts_overlay::TagKind::Trader,
        place: "★ Keep".into(),
        price: "1,2k".into(),
        mark,
        icons: Vec::new(),
        outline: None,
    };
    let tags = [tag(0, None), tag(1, Some(ts_overlay::Mark::Rare)), tag(2, Some(ts_overlay::Mark::BestOnSale))];
    let (w, h, bgra) = ts_overlay::render_tags(&tags, &style, 1.0).unwrap();
    save("marks.png", w, h, &bgra);
    // The green stripe of the first label is not a fill.
    let filled = |t: &ts_overlay::Tag, c| count(&ts_overlay::render_tags(std::slice::from_ref(t), &style, 1.0).unwrap().2, c);
    assert_eq!(filled(&tags[0], style.palette.best), 0);
    assert!(filled(&tags[1], style.palette.best) > 300);
    assert!(filled(&tags[2], style.palette.good) > filled(&tags[0], style.palette.good) + 300);
}

#[test]
fn what_an_item_is_needed_for_has_a_pictogram() {
    use ts_overlay::{Card, Icon, Row, Tag, TagKind};
    let style = Style::default();
    let both = [Icon::Hideout, Icon::Quest];
    let row = |icon: Option<Icon>| Row { icon, ..Row::new("Hideout", "×6").detail("Medstation 2") };
    let card = |rows| Card { title: "Bolts".into(), rows, ..Card::default() };
    let (w, h, plain) = render_preview(&card(vec![row(None)]), &style, 2.0).unwrap();
    for icon in both {
        let (iw, ih, bgra) = render_preview(&card(vec![row(Some(icon))]), &style, 2.0).unwrap();
        assert!(iw >= w && ih == h);
        assert!(count(&bgra, icon.color()) > count(&plain, icon.color()) + 100, "{icon:?}");
    }
    // A badge has its own color and room in front of the detail.
    let marked = Row::new("Hideout", "×6").detail("Medstation 2").badge("FIR", ts_overlay::Accent::Best);
    let (bw, bh, bgra) = render_preview(&card(vec![marked]), &style, 2.0).unwrap();
    assert!(bw >= w && bh == h);
    assert!(count(&bgra, style.palette.best) > count(&plain, style.palette.best) + 10);
    let tag = |icons: &[Icon], mark| Tag {
        cell: ts_platform::Rect::from_xywh(0, 0, 84, 84),
        kind: TagKind::Flea,
        place: "Flea".into(),
        price: "21k".into(),
        mark,
        icons: icons.to_vec(),
        outline: None,
    };
    let (w, h, bgra) = ts_overlay::render_tags(&[tag(&both, None)], &style, 4.0 / 3.0).unwrap();
    save("needs.png", w, h, &bgra);
    let without = ts_overlay::render_tags(&[tag(&[], None)], &style, 4.0 / 3.0).unwrap().2;
    for icon in both {
        assert!(count(&bgra, icon.color()) > count(&without, icon.color()) + 20, "{icon:?}");
    }
}

#[test]
fn card_renders_with_sane_size_and_opaque_text() {
    for scale in [1.0, 4.0 / 3.0, 2.0] {
        let (w, h, px) = render_preview(&sample(), &Style::default(), scale).unwrap();
        assert!(w as f32 > 200.0 * scale && (w as f32) < 520.0 * scale, "width {w} at scale {scale}");
        assert!(h as f32 > 110.0 * scale && (h as f32) < 260.0 * scale, "height {h} at scale {scale}");
        // Transparent corners (rounded card), opaque center.
        assert_eq!(px[3], 0);
        let mid = ((h / 2 * w + w / 2) * 4 + 3) as usize;
        assert!(px[mid] > 200);
        save(&format!("card_x{scale:.2}.png"), w, h, &px);
    }
}

#[test]
fn error_card_is_compact() {
    let card = Card::message("Aucun objet trouvé sous le curseur", Some("Survolez un objet puis appuyez sur F4".into()), Tone::Error);
    let (w, h, px) = render_preview(&card, &Style::default(), 4.0 / 3.0).unwrap();
    assert!(h < 120);
    save("card_error.png", w, h, &px);
}
