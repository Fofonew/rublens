//! Lecture de texte (OCR).
//!
//! - [`prepare`] : découpe et prépare une zone (niveaux de gris, inversion
//!   clair/sombre, agrandissement, marge) ; c'est souvent là que se joue la
//!   précision ;
//! - [`TextRecognizer`] : interface commune des moteurs, pour les comparer et
//!   en changer sans toucher au reste ;
//! - [`WinOcr`] : moteur intégré à Windows (Windows.Media.Ocr), gratuit, sans
//!   modèle à embarquer.

pub mod prepare;
#[cfg(windows)]
mod winocr;

pub use prepare::{Prepare, prepare};
#[cfg(windows)]
pub use winocr::WinOcr;

use ts_capture::Frame;

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("aucun moteur OCR disponible pour « {0} » (module de langue Windows absent ?)")]
    NoEngine(String),
    #[error("image trop grande pour le moteur ({0} px, maximum {1})")]
    TooLarge(u32, u32),
    #[error("zone vide")]
    Empty,
    #[error("erreur système : {0}")]
    System(String),
}

/// Ligne de texte reconnue, en coordonnées de l'image donnée au moteur.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OcrOutput {
    pub lines: Vec<OcrLine>,
}

impl OcrOutput {
    /// Toutes les lignes, séparées par une espace.
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Corrige les confusions dues à la police du jeu, avant la recherche du nom :
/// le zéro barré de Tarkov est lu « @ » ou « Ø ».
pub fn clean_text(raw: &str) -> String {
    let fixed: String = raw.chars().map(|c| if matches!(c, '@' | 'Ø' | 'ø') { '0' } else { c }).collect();
    fixed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Moteur de reconnaissance de texte.
pub trait TextRecognizer {
    /// Nom du moteur (pour les mesures).
    fn name(&self) -> String;
    /// Lit le texte d'une image déjà préparée.
    fn recognize(&mut self, image: &Frame) -> Result<OcrOutput, OcrError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn slashed_zero_and_spaces() {
        assert_eq!(super::clean_text("  DVL-1@ 7.62x51 1Ø-round   magazine "), "DVL-10 7.62x51 10-round magazine");
    }
}
