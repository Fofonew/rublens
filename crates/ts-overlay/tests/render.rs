//! Rendu hors écran (rien n'est affiché).
#![cfg(windows)]

use ts_overlay::{Accent, Card, Row, Style, Tone, render_preview};

fn sample() -> Card {
    Card {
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

/// Compose sur un fond sombre et enregistre l'image, pour inspection.
fn save(name: &str, w: u32, h: u32, bgra: &[u8]) {
    let out = ts_overlay::flatten(bgra, [27, 26, 24]);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let frame = ts_capture::Frame { width: w, height: h, origin: ts_platform::Point::new(0, 0), bgra: out };
    frame.save_png(&dir.join(name)).unwrap();
}

#[test]
fn card_renders_with_sane_size_and_opaque_text() {
    for scale in [1.0, 4.0 / 3.0, 2.0] {
        let (w, h, px) = render_preview(&sample(), &Style::default(), scale).unwrap();
        assert!(w as f32 > 200.0 * scale && (w as f32) < 520.0 * scale, "largeur {w} à l'échelle {scale}");
        assert!(h as f32 > 110.0 * scale && (h as f32) < 260.0 * scale, "hauteur {h} à l'échelle {scale}");
        // Coins transparents (carte arrondie), centre opaque.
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
