//! Mode DPI du processus.
//!
//! À appeler au tout début de `main` : en mode « Per-Monitor V2 », toutes les
//! API (curseur, fenêtres, écrans, capture) parlent en pixels physiques. Sans
//! cela, Windows virtualise les coordonnées sur les écrans mis à l'échelle et
//! les captures tombent à côté (cf. RatScanner #709, décalage en 4K).

/// Active le mode DPI « Per-Monitor V2 ». Renvoie `false` si le mode était
/// déjà fixé (par un manifeste par exemple), ce qui n'est pas une erreur.
pub fn init_per_monitor_v2() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_ok()
    }
    #[cfg(not(windows))]
    false
}
