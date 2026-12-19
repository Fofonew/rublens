//! Capture → repérage → lecture du nom.

use crate::region::{RelRect, ScanContext, ScanGeometry};
use std::time::{Duration, Instant};
use ts_capture::{CaptureError, Frame, ScreenCapturer};
use ts_ocr::{OcrError, Prepare, TextRecognizer, clean_text, prepare};
use ts_platform::{Point, Rect};
use ts_vision::{InspectWindow, UiTheme, find_inspect_windows, find_item_cell, find_tooltip};

/// Élément d'interface lu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Infobulle de survol : nom complet.
    Tooltip,
    /// Barre de titre d'une fenêtre d'inspection : nom complet.
    Inspect,
    /// Objet d'une grille : nom court imprimé sur l'icône, lisible tout de
    /// suite (sans attendre l'infobulle).
    Cell,
}

/// Ce que l'utilisateur a demandé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    /// Objet survolé : infobulle si elle est là, sinon nom court de l'icône.
    Hover,
    /// Fenêtre d'inspection ouverte : titre d'abord.
    Inspect,
    /// Lecture immédiate (clic, scan automatique) : nom court de l'icône,
    /// infobulle en secours.
    Quick,
}

impl ScanKind {
    /// Ordre d'essai : l'élément demandé, puis les autres. Une seule touche
    /// suffit donc en pratique, quel que soit l'écran.
    pub fn order(self) -> &'static [Target] {
        match self {
            ScanKind::Hover => &[Target::Tooltip, Target::Cell, Target::Inspect],
            ScanKind::Inspect => &[Target::Inspect, Target::Tooltip],
            ScanKind::Quick => &[Target::Cell, Target::Tooltip],
        }
    }
}

/// Réglages de la chaîne (valeurs par défaut mesurées sur captures réelles).
#[derive(Debug, Clone, PartialEq)]
pub struct ScannerConfig {
    pub theme: UiTheme,
    pub geometry: ScanGeometry,
    /// Infobulle : texte blanc ~20 px de haut en 1440p, lu sans agrandir.
    pub tooltip_prepare: Prepare,
    /// Titre d'inspection : texte plus petit, agrandi ×2.
    pub title_prepare: Prepare,
    /// Nom court d'une icône : ~10 px de haut en 1440p, agrandi ×3.
    pub cell_prepare: Prepare,
}

impl Default for ScannerConfig {
    fn default() -> Self {
        ScannerConfig {
            theme: UiTheme::default(),
            geometry: ScanGeometry::default(),
            tooltip_prepare: Prepare { upscale: 1, invert: true, padding: 6, min_channel: false },
            title_prepare: Prepare { upscale: 2, invert: true, padding: 6, min_channel: false },
            cell_prepare: Prepare { upscale: 3, invert: true, padding: 8, min_channel: true },
        }
    }
}

/// Nom lu à l'écran.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub target: Target,
    /// Élément repéré (cadre de l'infobulle, barre de titre, objet), en
    /// pixels du bureau : sert à placer la carte de prix sans le masquer.
    pub anchor: Rect,
    pub text_rect: Rect,
    /// Texte brut du moteur.
    pub raw: String,
    /// Texte nettoyé (zéro barré, espaces).
    pub text: String,
    /// Le texte touche le bord de la capture : nom peut-être tronqué.
    pub clipped: bool,
    /// Objet de grille : taille en cases (départage les noms courts).
    pub cells: Option<(u32, u32)>,
}

/// Élément repéré, pas encore lu.
#[derive(Debug, Clone)]
pub struct Located {
    pub target: Target,
    pub frame: Frame,
    pub anchor: Rect,
    /// Zone du texte ; `None` si l'élément est là mais son nom caché.
    pub text_rect: Option<Rect>,
    pub clipped: bool,
    pub cells: Option<(u32, u32)>,
}

impl Located {
    /// Empreinte du texte : deux lectures de même empreinte donnent le même
    /// nom (inutile de relancer l'OCR).
    pub fn signature(&self) -> u64 {
        self.text_rect.map_or(0, |r| ts_vision::signature(&self.frame, r))
    }
}

/// Durées de chaque étape d'un scan.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ScanTimings {
    pub capture: Duration,
    pub detect: Duration,
    pub ocr: Duration,
    pub captures: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("aucun objet, infobulle ni fenêtre d'inspection près du curseur")]
    NothingFound,
    #[error("nom illisible")]
    Unreadable,
    #[error("zone hors de la fenêtre du jeu")]
    OutOfBounds,
    #[error("capture impossible : {0}")]
    Capture(#[from] CaptureError),
    #[error("OCR : {0}")]
    Ocr(#[from] OcrError),
}

pub struct Scanner<R> {
    ocr: R,
    cfg: ScannerConfig,
}

impl<R: TextRecognizer> Scanner<R> {
    pub fn new(ocr: R, cfg: ScannerConfig) -> Self {
        Scanner { ocr, cfg }
    }

    pub fn engine_name(&self) -> String {
        self.ocr.name()
    }

    pub fn config(&self) -> &ScannerConfig {
        &self.cfg
    }

    /// Capture autour du curseur et lit le nom de l'objet.
    ///
    /// Les éléments sont essayés dans l'ordre de `kind` ; une image déjà
    /// capturée est réutilisée quand elle couvre la zone suivante. Un élément
    /// trouvé mais illisible laisse sa chance au suivant.
    pub fn scan(
        &mut self,
        capturer: &mut dyn ScreenCapturer,
        ctx: &ScanContext,
        kind: ScanKind,
        timings: &mut ScanTimings,
    ) -> Result<Reading, ScanError> {
        let mut frame: Option<Frame> = None;
        let mut error = ScanError::OutOfBounds;
        for &target in kind.order() {
            for rel in self.regions(target) {
                let Some(region) = ctx.region(rel) else { continue };
                let f = self.frame_for(&mut frame, capturer, region, timings)?;
                let Some(found) = self.locate_in(f, ctx, target, timings) else {
                    if !matches!(error, ScanError::Unreadable) {
                        error = ScanError::NothingFound;
                    }
                    continue;
                };
                match self.read(&found, timings) {
                    Ok(r) => return Ok(r),
                    Err(e) => error = e,
                }
                break; // trouvé mais illisible : élément suivant
            }
        }
        Err(error)
    }

    /// Repère sans lire (scan automatique) : le premier élément de `targets`
    /// présent près du curseur.
    pub fn locate(
        &mut self,
        capturer: &mut dyn ScreenCapturer,
        ctx: &ScanContext,
        targets: &[Target],
        timings: &mut ScanTimings,
    ) -> Result<Option<Located>, ScanError> {
        let mut frame: Option<Frame> = None;
        for &target in targets {
            for rel in self.regions(target) {
                let Some(region) = ctx.region(rel) else { continue };
                let f = self.frame_for(&mut frame, capturer, region, timings)?;
                if let Some(found) = self.locate_in(f, ctx, target, timings) {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    /// Lit le nom d'un élément repéré.
    pub fn read(&mut self, found: &Located, timings: &mut ScanTimings) -> Result<Reading, ScanError> {
        let text_rect = found.text_rect.ok_or(ScanError::Unreadable)?;
        let opts = match found.target {
            Target::Tooltip => self.cfg.tooltip_prepare,
            Target::Inspect => self.cfg.title_prepare,
            Target::Cell => self.cfg.cell_prepare,
        };
        let image = prepare(&found.frame, text_rect, opts).ok_or(ScanError::Unreadable)?;
        let t = Instant::now();
        let out = self.ocr.recognize(&image);
        timings.ocr += t.elapsed();
        let raw = out?.text();
        let text = clean_text(&raw);
        if text.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return Err(ScanError::Unreadable);
        }
        Ok(Reading { target: found.target, anchor: found.anchor, text_rect, raw, text, clipped: found.clipped, cells: found.cells })
    }

    /// Cherche `target` dans une image déjà capturée et lit son texte.
    pub fn read_frame(
        &mut self,
        frame: &Frame,
        ctx: &ScanContext,
        target: Target,
        timings: &mut ScanTimings,
    ) -> Result<Reading, ScanError> {
        let found = self.locate_in(frame, ctx, target, timings).ok_or(ScanError::NothingFound)?;
        self.read(&found, timings)
    }

    fn locate_in(&self, frame: &Frame, ctx: &ScanContext, target: Target, timings: &mut ScanTimings) -> Option<Located> {
        let t = Instant::now();
        let theme = &self.cfg.theme;
        let found = match target {
            Target::Tooltip => find_tooltip(frame, ctx.cursor, ctx.ui_scale, theme).map(|b| (b.rect, Some(b.text), false, None)),
            Target::Inspect => {
                let windows = find_inspect_windows(frame, ctx.ui_scale, theme);
                pick_window(&windows, ctx.cursor, ctx.ui_scale)
                    .map(|w| (w.title_bar, Some(w.title_text), title_clipped(w, frame.rect()), None))
            }
            Target::Cell => find_item_cell(frame, ctx.cursor, ctx.ui_scale, theme).map(|c| (c.rect, c.name, false, Some(c.cells))),
        };
        timings.detect += t.elapsed();
        let (anchor, text_rect, clipped, cells) = found?;
        Some(Located { target, frame: frame.clone(), anchor, text_rect, clipped, cells })
    }

    /// Capture `region`, sauf si l'image précédente la couvre déjà.
    fn frame_for<'a>(
        &self,
        frame: &'a mut Option<Frame>,
        capturer: &mut dyn ScreenCapturer,
        region: Rect,
        timings: &mut ScanTimings,
    ) -> Result<&'a Frame, ScanError> {
        if !frame.as_ref().is_some_and(|f| covers(f.rect(), region)) {
            let t = Instant::now();
            *frame = Some(capturer.capture(region)?);
            timings.capture += t.elapsed();
            timings.captures += 1;
        }
        Ok(frame.as_ref().expect("image capturée ci-dessus"))
    }

    /// Zones à essayer pour `target` : l'objet de grille est d'abord cherché
    /// près du curseur (capture rapide), puis plus loin (grands objets).
    fn regions(&self, target: Target) -> Vec<RelRect> {
        let g = &self.cfg.geometry;
        match target {
            Target::Tooltip => vec![g.tooltip],
            Target::Inspect => vec![g.inspect],
            Target::Cell => vec![g.cell, g.cell_wide],
        }
    }
}

fn covers(outer: Rect, inner: Rect) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// Fenêtre visée : parmi celles dont la barre est au-dessus du curseur et
/// couvre son abscisse, la plus basse (la plus en avant d'une cascade). À
/// défaut, la barre la plus proche du curseur.
fn pick_window(windows: &[InspectWindow], cursor: Point, scale: f32) -> Option<&InspectWindow> {
    let tol = (4.0 * scale).round() as i32;
    windows
        .iter()
        .filter(|w| {
            let b = w.title_bar;
            b.left - tol <= cursor.x && cursor.x <= b.right + tol && b.top - tol <= cursor.y
        })
        .max_by_key(|w| w.title_bar.top)
        .or_else(|| {
            windows.iter().min_by_key(|w| {
                let c = w.title_bar.center();
                let (dx, dy) = (i64::from(c.x - cursor.x), i64::from(c.y - cursor.y));
                dx * dx + dy * dy
            })
        })
}

/// Le titre peut être tronqué si la barre sort de l'image à gauche, ou à
/// droite sans que le bouton de fermeture soit visible.
fn title_clipped(w: &InspectWindow, frame: Rect) -> bool {
    w.title_bar.left <= frame.left || (w.close_button.is_none() && w.title_bar.right >= frame.right)
}

/// Moteur OCR choisi pour la langue du jeu.
#[cfg(windows)]
pub struct OcrChoice {
    pub engine: ts_ocr::WinOcr,
    /// Avertissement à montrer à l'utilisateur (module de langue manquant).
    pub warning: Option<String>,
}

/// Ouvre le moteur Windows OCR le plus adapté à la langue du jeu : celui de
/// la langue elle-même, sinon celui du profil Windows s'il lit la même
/// écriture (un moteur français lit très bien l'anglais), sinon le profil
/// avec un avertissement expliquant quel module installer.
#[cfg(windows)]
pub fn open_ocr(game: ts_core::Locale) -> Result<OcrChoice, OcrError> {
    use ts_core::{Locale, Script};
    use ts_ocr::WinOcr;

    let tags: &[&str] = match game {
        Locale::En => &["en-US", "en-GB", "en"],
        Locale::Zh => &["zh-Hans-CN", "zh-Hans", "zh-CN"],
        Locale::Pt => &["pt-BR", "pt-PT", "pt"],
        Locale::Es => &["es-ES", "es-MX", "es"],
        other => &[other.code()],
    };
    for tag in tags {
        if let Ok(engine) = WinOcr::new(tag) {
            return Ok(OcrChoice { engine, warning: None });
        }
    }
    let engine = WinOcr::from_user_profile()?;
    let engine_locale = Locale::from_tag(engine.language());
    let compatible = match (engine_locale, game.script()) {
        (Some(l), Script::Cjk) => l == game,
        (Some(l), script) => l.script() == script,
        (None, _) => false,
    };
    let warning = (!compatible).then(|| {
        format!(
            "Le module OCR « {} » ne lit pas l'écriture du jeu ({}). Ajoutez la langue {} dans Paramètres Windows > Heure et langue > Langue et région, avec la reconnaissance optique de caractères.",
            engine.language(),
            game.native_name(),
            game.native_name()
        )
    });
    Ok(OcrChoice { engine, warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(left: i32, top: i32, right: i32) -> InspectWindow {
        InspectWindow {
            title_bar: Rect::new(left, top, right, top + 27),
            close_button: Some(Rect::new(right - 25, top + 3, right - 4, top + 24)),
            title_text: Rect::new(left + 35, top, right - 30, top + 27),
        }
    }

    #[test]
    fn picks_the_front_window_of_a_cascade() {
        let ws = [window(100, 100, 800), window(154, 153, 854), window(208, 206, 908)];
        let w = pick_window(&ws, Point::new(500, 400), 4.0 / 3.0).unwrap();
        assert_eq!(w.title_bar.top, 206);
        // Curseur sur une fenêtre plus haute, hors de l'abscisse des autres.
        let w = pick_window(&ws, Point::new(120, 140), 4.0 / 3.0).unwrap();
        assert_eq!(w.title_bar.top, 100);
    }

    #[test]
    fn falls_back_to_the_nearest_bar() {
        let ws = [window(100, 500, 800), window(1000, 900, 1600)];
        let w = pick_window(&ws, Point::new(950, 300), 1.0).unwrap();
        assert_eq!(w.title_bar.top, 500);
    }

    #[test]
    fn clipped_titles() {
        let frame = Rect::new(0, 0, 1000, 500);
        assert!(!title_clipped(&window(100, 100, 800), frame));
        assert!(title_clipped(&window(0, 100, 800), frame));
        let mut cut = window(500, 100, 1000);
        cut.close_button = None;
        assert!(title_clipped(&cut, frame));
    }

    #[test]
    fn order_starts_with_the_request() {
        assert_eq!(ScanKind::Hover.order()[0], Target::Tooltip);
        assert_eq!(ScanKind::Inspect.order()[0], Target::Inspect);
        assert_eq!(ScanKind::Quick.order()[0], Target::Cell);
    }
}
