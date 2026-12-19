//! Capture d'écran à la demande.
//!
//! On ne capture **qu'une petite zone, une seule fois par scan** : aucune boucle
//! de capture ne tourne en arrière-plan.
//!
//! Les implémentations partagent le trait [`ScreenCapturer`], ce qui permet de
//! comparer les méthodes (GDI aujourd'hui, DXGI Desktop Duplication ensuite)
//! dans le banc d'essai et d'en changer sans toucher au reste.

mod frame;
#[cfg(windows)]
mod gdi;

pub use frame::Frame;
#[cfg(windows)]
pub use gdi::GdiCapturer;

use ts_platform::Rect;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("zone de capture vide")]
    EmptyRegion,
    #[error("zone de capture hors de l'écran : {0:?}")]
    OutsideScreen(Rect),
    #[error("erreur système pendant la capture : {0}")]
    System(String),
}

/// Une méthode de capture d'écran.
pub trait ScreenCapturer: Send {
    /// Nom court de la méthode (journaux, métadonnées).
    fn name(&self) -> &'static str;

    /// Capture `region` (pixels physiques, bureau virtuel). La zone est
    /// d'abord rognée aux limites du bureau ; le résultat peut donc être plus
    /// petit que demandé (voir [`Frame::origin`]).
    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError>;
}

/// Rogne une zone aux limites du bureau virtuel. Ne panique jamais, même sur
/// une zone dégénérée (cf. RatScanner #896 : rectangle de largeur 0).
pub fn clamp_region(region: Rect, screen: Rect) -> Result<Rect, CaptureError> {
    if region.is_empty() {
        return Err(CaptureError::EmptyRegion);
    }
    region.intersect(&screen).ok_or(CaptureError::OutsideScreen(region))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamping() {
        let screen = Rect::new(0, 0, 1920, 1080);
        assert_eq!(clamp_region(Rect::new(-50, -50, 100, 100), screen).unwrap(), Rect::new(0, 0, 100, 100));
        assert!(matches!(clamp_region(Rect::new(10, 10, 10, 30), screen), Err(CaptureError::EmptyRegion)));
        assert!(matches!(clamp_region(Rect::new(5000, 0, 5100, 100), screen), Err(CaptureError::OutsideScreen(_))));
    }
}
