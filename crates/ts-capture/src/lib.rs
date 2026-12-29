//! On-demand screen capture.
//!
//! Only **a small region, once per scan** is captured: no capture loop runs in
//! the background.
//!
//! The implementations share the [`ScreenCapturer`] trait. This allows
//! comparing the methods (GDI today, DXGI Desktop Duplication later) in the
//! test bench and switching between them without touching the rest.

mod frame;
#[cfg(windows)]
mod gdi;
mod stretch;

pub use frame::Frame;
#[cfg(windows)]
pub use gdi::GdiCapturer;
pub use stretch::{Stretch, Unstretch};

use ts_platform::Rect;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("empty capture region")]
    EmptyRegion,
    #[error("capture region outside the screen: {0:?}")]
    OutsideScreen(Rect),
    #[error("system error during capture: {0}")]
    System(String),
}

/// A screen capture method.
pub trait ScreenCapturer: Send {
    /// Short name of the method (logs, metadata).
    fn name(&self) -> &'static str;

    /// Captures `region` (physical pixels, virtual desktop). The region is
    /// first clipped to the desktop bounds, so the result may be smaller than
    /// requested (see [`Frame::origin`]).
    fn capture(&mut self, region: Rect) -> Result<Frame, CaptureError>;
}

/// Clips a region to the virtual desktop bounds. Never panics, even on a
/// degenerate region (see RatScanner #896: zero-width rectangle).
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
