//! Normalisation de texte multilingue.
//!
//! Le même traitement est appliqué aux noms du catalogue et aux sorties OCR :
//! la comparaison se fait donc toujours entre formes normalisées, quelle que
//! soit la langue du jeu.
//!
//! Étapes :
//! 1. décomposition de compatibilité Unicode (NFKD) : `ﬁ` → `fi`, chiffres
//!    pleine chasse → ASCII, `é` → `e` + accent ;
//! 2. suppression des diacritiques latins/cyrilliques (U+0300 à U+036F). Les
//!    marques des écritures CJK (dakuten japonais…) sont conservées ;
//! 3. repli des homoglyphes cyrilliques sur le latin (`а` cyrillique → `a`) :
//!    l'OCR confond souvent les deux, le même repli des deux côtés supprime le
//!    problème (RatScanner fait l'équivalent avec `CyrillicToLatin`) ;
//! 4. minuscules ;
//! 5. ponctuation et séparateurs → espace unique.

use unicode_normalization::UnicodeNormalization;

/// Normalise une chaîne pour la comparaison floue.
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
            // Marques combinantes non latines (ex. dakuten) : on les garde
            // collées au caractère précédent.
            out.push(c);
        } else {
            pending_space = true;
        }
    }
    out
}

/// Indique si la chaîne se termine par des points de suspension, ce qui
/// signale un nom tronqué par l'interface du jeu.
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

/// Homoglyphes cyrilliques → latin (majuscules et minuscules).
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
        // « АК-74М » écrit en cyrillique vs le même texte lu en latin par l'OCR.
        assert_eq!(normalize("АК-74М"), normalize("AK-74M"));
        assert_eq!(normalize("Сок"), normalize("Cok"));
        // Les lettres sans équivalent restent cyrilliques ; с, о, е sont repliées.
        assert_eq!(normalize("Пистолет"), "\u{43f}\u{438}c\u{442}o\u{43b}e\u{442}");
    }

    #[test]
    fn keeps_cjk() {
        // La sortie est en forme décomposée (NFKD) : le dakuten reste présent.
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
