//! Multilingual text normalization.
//!
//! The same processing is applied to catalog names and to OCR output, so the
//! comparison is always between normalized forms, whatever the game
//! language.
//!
//! Steps:
//! 1. Unicode compatibility decomposition (NFKD): `ﬁ` → `fi`, full-width
//!    digits → ASCII, `é` → `e` + accent;
//! 2. removal of Latin/Cyrillic diacritics (U+0300 to U+036F). The marks of
//!    CJK scripts (Japanese dakuten, ...) are kept;
//! 3. folding of Cyrillic homoglyphs to Latin (Cyrillic `а` → `a`): OCR often
//!    confuses the two, and the same folding on both sides removes the
//!    problem (RatScanner does the same with `CyrillicToLatin`);
//! 4. lowercase;
//! 5. punctuation and separators → single space.

use unicode_normalization::UnicodeNormalization;

/// Normalizes a string for fuzzy comparison.
pub fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;
    for c in input.nfkd() {
        if is_stripped_mark(c) {
            continue;
        }
        let c = fold_confusable(c);
        if c.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(c.to_lowercase());
        } else if is_kept_mark(c) {
            // Non-Latin combining marks (e.g. dakuten): keep them attached
            // to the previous character.
            out.push(c);
        } else {
            pending_space = true;
        }
    }
    out
}

/// Tells whether the string ends with an ellipsis, which marks a name
/// truncated by the game interface.
pub fn has_ellipsis(input: &str) -> bool {
    let t = input.trim_end();
    t.ends_with("...") || t.ends_with('…')
}

fn is_stripped_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}')
}

fn is_kept_mark(c: char) -> bool {
    matches!(c, '\u{3099}' | '\u{309A}')
}

/// Cyrillic homoglyphs → Latin (uppercase and lowercase).
fn fold_confusable(c: char) -> char {
    match c {
        'А' => 'A',
        'В' => 'B',
        'Е' | 'Ё' => 'E',
        'К' => 'K',
        'М' => 'M',
        'Н' => 'H',
        'О' => 'O',
        'Р' => 'P',
        'С' => 'C',
        'Т' => 'T',
        'У' => 'Y',
        'Х' => 'X',
        'І' => 'I',
        'Ј' => 'J',
        'Ѕ' => 'S',
        'а' => 'a',
        'е' | 'ё' => 'e',
        'к' => 'k',
        'о' => 'o',
        'р' => 'p',
        'с' => 'c',
        'у' => 'y',
        'х' => 'x',
        'і' => 'i',
        'ј' => 'j',
        'ѕ' => 's',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_accents_and_punctuation() {
        assert_eq!(normalize("Fusil d'assaut Colt M4A1 5,56 x 45 mm"), "fusil d assaut colt m4a1 5 56 x 45 mm");
        assert_eq!(normalize("  Clé   de la SORTIE  "), "cle de la sortie");
        assert_eq!(normalize("Grenade à main RGD-5"), "grenade a main rgd 5");
    }

    #[test]
    fn compatibility_forms() {
        assert_eq!(normalize("ＭＰ５"), "mp5");
        assert_eq!(normalize("ﬁlter"), "filter");
    }

    #[test]
    fn cyrillic_and_latin_lookalikes_converge() {
        // "АК-74М" written in Cyrillic vs the same text read as Latin by the OCR.
        assert_eq!(normalize("АК-74М"), normalize("AK-74M"));
        assert_eq!(normalize("Сок"), normalize("Cok"));
        // Letters without an equivalent stay Cyrillic; с, о, е are folded.
        assert_eq!(normalize("Пистолет"), "\u{43f}\u{438}c\u{442}o\u{43b}e\u{442}");
    }

    #[test]
    fn keeps_cjk() {
        // The output is in decomposed form (NFKD): the dakuten is still there.
        let expected: String = "ガスマスク gp 5".nfkd().collect();
        assert_eq!(normalize("ガスマスク GP-5"), expected);
        assert_eq!(normalize("医疗包"), "医疗包");
    }

    #[test]
    fn ellipsis_detection() {
        assert!(has_ellipsis("Fusil d'assaut Colt..."));
        assert!(has_ellipsis("Fusil d'assaut Colt… "));
        assert!(!has_ellipsis("Fusil"));
    }
}
