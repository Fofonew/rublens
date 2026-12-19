//! Engine built into Windows (Windows.Media.Ocr).
//!
//! Available for the languages whose "OCR" pack is installed in Windows
//! (Settings › Time & language). No model to embed.

use crate::{OcrError, OcrLine, OcrOutput, TextRecognizer};
use ts_capture::Frame;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::core::HSTRING;

fn sys(e: windows::core::Error) -> OcrError {
    OcrError::System(e.message().to_string())
}

pub struct WinOcr {
    engine: OcrEngine,
    language: String,
    max_dim: u32,
}

impl WinOcr {
    /// Engine for a language (`en-US`, `fr`, `ru`…); error
    /// [`OcrError::NoEngine`] if the language pack is not installed.
    pub fn new(language_tag: &str) -> Result<WinOcr, OcrError> {
        let lang = Language::CreateLanguage(&HSTRING::from(language_tag)).map_err(sys)?;
        let engine = OcrEngine::TryCreateFromLanguage(&lang).map_err(|_| OcrError::NoEngine(language_tag.to_owned()))?;
        Self::wrap(engine)
    }

    /// Engine for the languages of the Windows profile.
    pub fn from_user_profile() -> Result<WinOcr, OcrError> {
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| OcrError::NoEngine("user profile".into()))?;
        Self::wrap(engine)
    }

    fn wrap(engine: OcrEngine) -> Result<WinOcr, OcrError> {
        let language = engine.RecognizerLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string_lossy()).unwrap_or_default();
        let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600);
        Ok(WinOcr { engine, language, max_dim })
    }

    /// Languages for which Windows can run OCR on this PC.
    pub fn available_languages() -> Vec<String> {
        let Ok(list) = OcrEngine::AvailableRecognizerLanguages() else { return Vec::new() };
        let n = list.Size().unwrap_or(0);
        (0..n).filter_map(|i| list.GetAt(i).ok()?.LanguageTag().ok().map(|t| t.to_string_lossy())).collect()
    }

    pub fn language(&self) -> &str {
        &self.language
    }
}

impl TextRecognizer for WinOcr {
    fn name(&self) -> String {
        format!("winocr-{}", self.language)
    }

    fn recognize(&mut self, image: &Frame) -> Result<OcrOutput, OcrError> {
        if image.width == 0 || image.height == 0 {
            return Err(OcrError::Empty);
        }
        let biggest = image.width.max(image.height);
        if biggest > self.max_dim {
            return Err(OcrError::TooLarge(biggest, self.max_dim));
        }
        let writer = DataWriter::new().map_err(sys)?;
        writer.WriteBytes(&image.bgra).map_err(sys)?;
        let buffer = writer.DetachBuffer().map_err(sys)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, image.width as i32, image.height as i32)
            .map_err(sys)?;
        let result = self.engine.RecognizeAsync(&bitmap).map_err(sys)?.join().map_err(sys)?;
        let lines = result.Lines().map_err(sys)?;
        let mut out = OcrOutput::default();
        for i in 0..lines.Size().map_err(sys)? {
            let line = lines.GetAt(i).map_err(sys)?;
            let text = line.Text().map_err(sys)?.to_string_lossy();
            // Bounding box of the line = union of the words.
            let words = line.Words().map_err(sys)?;
            let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for j in 0..words.Size().map_err(sys)? {
                let wr = words.GetAt(j).map_err(sys)?.BoundingRect().map_err(sys)?;
                (l, t, r, b) = (l.min(wr.X), t.min(wr.Y), r.max(wr.X + wr.Width), b.max(wr.Y + wr.Height));
            }
            if l > r {
                (l, t, r, b) = (0.0, 0.0, 0.0, 0.0);
            }
            out.lines.push(OcrLine { text, left: l, top: t, width: r - l, height: b - t });
        }
        Ok(out)
    }
}
