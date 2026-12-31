//! Price card overlay and notification icon.
//!
//! The content ([`Card`]) is described without knowing anything about
//! rendering. The Windows renderer ([`Overlay`]) is a *layered* window drawn
//! with Direct2D/DirectWrite: click-through, always on top, absent from the
//! taskbar, and it **never** takes focus (the game keeps control). No embedded
//! UI engine: a few hundred KB, no separate process.

pub mod card;
pub mod place;
pub mod progress;
pub mod style;
pub mod tag;
#[cfg(windows)]
mod win;

pub use card::{Accent, Card, Icon, Mark, Row, Tone};
pub use place::{Side, panel_fractions, panel_position, place};
pub use style::{Color, Density, Palette, Style};
pub use tag::{Outline, Tag, TagKind, tags_area};
#[cfg(windows)]
pub use win::{Overlay, app_icon, notify_running, render_preview, render_tags, running_pid};

use std::time::Duration;
use ts_platform::{Point, Rect};

/// Where and how long to show a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShowRequest {
    /// Element not to hide (tooltip, title bar): the card is placed around
    /// it.
    pub anchor: Rect,
    /// Area the card must fit in (game window).
    pub bounds: Rect,
    /// Size factor (game UI scale × user setting).
    pub scale: f32,
    pub duration: Duration,
    /// Hides the card if the cursor moves more than `distance` pixels away
    /// from `origin`.
    pub hide_on_move: Option<(Point, u32)>,
    /// Hides the card as soon as the cursor leaves this area (the item read).
    pub keep_inside: Option<Rect>,
    /// Preferred side around the anchor.
    pub side: Side,
    /// Gap between the card and the anchor (pixels).
    pub gap: i32,
}

/// Display in the fixed panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelRequest {
    /// Reference area (game window).
    pub bounds: Rect,
    pub scale: f32,
    /// Position (see [`panel_position`]).
    pub x: f32,
    pub y: f32,
    /// Locked: click-through. Otherwise it moves with the mouse.
    pub locked: bool,
}

/// Messages another instance (the settings window) can send to the running
/// application, with [`notify_running`].
pub mod external {
    /// The configuration was just saved: read it again right away.
    pub const CONFIG_CHANGED: u32 = 1;
    /// Show a preview of the card (or the panel) on the game screen.
    pub const PREVIEW: u32 = 2;
    /// Check for an update now.
    pub const CHECK_UPDATE: u32 = 3;
    /// Exit (the installer is about to replace or remove the files).
    pub const QUIT: u32 = 4;
    /// Read the progress of the player again now.
    pub const REFRESH_PROGRESS: u32 = 5;
    /// Objectives of quests were ticked on the map.
    pub const STEPS_CHANGED: u32 = 6;
}

/// Entry of the notification icon menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntry {
    Item { id: u32, label: String, checked: bool, enabled: bool },
    Separator,
}

/// Menu and tooltip of the notification icon.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayMenu {
    pub tooltip: String,
    pub entries: Vec<TrayEntry>,
}

/// Events sent up to the application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OverlayEvent {
    /// Choice in the icon menu (id of [`TrayEntry::Item`]).
    Menu(u32),
    /// Double-click on the icon.
    TrayActivated,
    /// The panel was moved with the mouse: new position (fractions, see
    /// [`panel_position`]).
    PanelMoved { x: f32, y: f32 },
    /// Message from another instance (see [`external`]).
    External(u32),
}

/// Composites a premultiplied-alpha BGRA image over an opaque `rgb`
/// background (previews, tests). Returns opaque BGRA.
pub fn flatten(bgra: &[u8], rgb: [u8; 3]) -> Vec<u8> {
    let bg = [u32::from(rgb[2]), u32::from(rgb[1]), u32::from(rgb[0])];
    let mut out = Vec::with_capacity(bgra.len());
    for px in bgra.as_chunks::<4>().0 {
        let a = u32::from(px[3]);
        for (c, b) in px[..3].iter().zip(bg) {
            out.push((u32::from(*c) + b * (255 - a) / 255).min(255) as u8);
        }
        out.push(255);
    }
    out
}

#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    #[error("cannot start the display thread")]
    Thread,
    #[error("system error: {0}")]
    System(String),
}
