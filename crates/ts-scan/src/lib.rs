//! Chaîne de scan, indépendante de l'interface :
//!
//! 1. [`region`] : zone à capturer autour du curseur, à l'échelle de l'UI du
//!    jeu et limitée à sa fenêtre ;
//! 2. [`pipeline`] : capture, repérage de l'infobulle ou de la fenêtre
//!    d'inspection ([`ts_vision`]), lecture du nom ([`ts_ocr`]) ;
//! 3. [`identify`] : appariement du texte lu avec le catalogue, avec un niveau
//!    de confiance et les autres candidats en cas de doute.
//!
//! Tout est paramétrable (géométrie, préparation OCR, seuils) avec des valeurs
//! par défaut mesurées sur de vraies captures 1.3.5.

pub mod auto;
pub mod identify;
pub mod pipeline;
pub mod region;

pub use auto::{AutoTiming, Dwell, Step, cursor_locked};
pub use identify::{Confidence, Identification, MatchPolicy, identify, identify_short};
pub use pipeline::{Located, Reading, ScanError, ScanKind, ScanTimings, Scanner, ScannerConfig, Target};
pub use region::{RelRect, ScanContext, ScanGeometry};

#[cfg(windows)]
pub use pipeline::open_ocr;
