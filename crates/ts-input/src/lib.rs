//! Global keyboard shortcuts.
//!
//! RatScanner intercepts the mouse and keyboard with **synchronous** low-level
//! hooks: input is blocked until processing ends, which causes stutter
//! (RatScanner #595). Here we use `RegisterHotKey`: Windows detects the
//! combination and posts a message to our thread. The game never waits on
//! us.
//!
//! Known limit: a registered key is "consumed" (the game no longer receives
//! it). So we pick keys the game does not use, and every shortcut is
//! configurable. Combinations with a mouse button ("Shift+MouseLeft") are read
//! by polling the button state: the click is neither delayed nor consumed, and
//! the game receives it normally. The same goes for the combinations that are
//! useful elsewhere (Ctrl+C).

use crossbeam_channel::Receiver;
use std::time::Instant;
use ts_config::Hotkey;

#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::HotkeyListener;

/// A shortcut was triggered.
#[derive(Debug, Clone)]
pub struct HotkeyEvent<A> {
    pub action: A,
    pub hotkey: Hotkey,
    /// Time of receipt, to measure end-to-end latency.
    pub at: Instant,
}

/// A shortcut could not be registered.
#[derive(Debug, Clone)]
pub struct RegistrationFailure {
    pub hotkey: Hotkey,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("the shortcut listener thread did not start")]
    ThreadStart,
}

/// Common interface (allows a fake listener in tests).
pub trait HotkeySource<A> {
    fn events(&self) -> &Receiver<HotkeyEvent<A>>;
}
