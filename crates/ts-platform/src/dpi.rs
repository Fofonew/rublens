//! DPI mode of the process.
//!
//! Call at the very start of `main`: in "Per-Monitor V2" mode, every API
//! (cursor, windows, monitors, capture) works in physical pixels. Without it,
//! Windows virtualizes coordinates on scaled monitors and captures miss their
//! target (see RatScanner #709, offset in 4K).

/// Enables the "Per-Monitor V2" DPI mode. Returns `false` if the mode was
/// already set (by a manifest, for example), which is not an error.
pub fn init_per_monitor_v2() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_ok()
    }
    #[cfg(not(windows))]
    false
}
