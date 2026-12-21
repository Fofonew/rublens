//! Text reading (OCR).
//!
//! - [`prepare`]: crops and prepares a region (greyscale, light/dark
//!   inversion, upscaling, padding); accuracy is often decided here;
//! - [`TextRecognizer`]: common interface of the engines, to compare them and
//!   switch between them without touching the rest;
//! - [`WinOcr`]: engine built into Windows (Windows.Media.Ocr), free, with no
//!   model to embed.

pub mod prepare;
#[cfg(windows)]
mod winocr;

pub use prepare::{Prepare, prepare, repeat_across, stretch_levels};
#[cfg(windows)]
pub use winocr::WinOcr;

use ts_capture::Frame;

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("no OCR engine available for \"{0}\" (Windows language pack missing?)")]
    NoEngine(String),
    #[error("image too large for the engine ({0} px, maximum {1})")]
    TooLarge(u32, u32),
    #[error("empty region")]
    Empty,
    #[error("system error: {0}")]
    System(String),
}

/// Recognized text line, in the coordinates of the image given to the engine.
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
    /// All lines, separated by a space.
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Fixes the confusions caused by the game font, before the name lookup:
/// Tarkov's slashed zero is read as "@" or "Ø".
pub fn clean_text(raw: &str) -> String {
    let fixed: String = raw.chars().map(|c| if matches!(c, '@' | 'Ø' | 'ø') { '0' } else { c }).collect();
    fixed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text recognition engine.
pub trait TextRecognizer {
    /// Engine name (for measurements).
    fn name(&self) -> String;
    /// Reads the text of an already prepared image.
    fn recognize(&mut self, image: &Frame) -> Result<OcrOutput, OcrError>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn slashed_zero_and_spaces() {
        assert_eq!(super::clean_text("  DVL-1@ 7.62x51 1Ø-round   magazine "), "DVL-10 7.62x51 10-round magazine");
    }
}
