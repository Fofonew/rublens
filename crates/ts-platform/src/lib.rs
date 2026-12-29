//! System layer of Rublens (Windows).
//!
//! Everything that depends on the environment is detected here, then exposed
//! to the other modules as simple types:
//! - [`dpi`]: per-monitor DPI mode (physical pixel coordinates everywhere);
//! - [`display`]: monitors, scale factor, HDR;
//! - [`game`]: game window and the scale of its interface;
//! - [`game_settings`]: language, resolution and display mode read from the
//!   game's settings files;
//! - [`game_logs`]: mode and raid, from the game's logs;
//! - [`screenshots`]: position of the player, from the names of their
//!   screenshots;
//! - [`clipboard`]: text put on the clipboard;
//! - [`system`]: system language, cursor position, beep.

pub mod clipboard;
pub mod display;
pub mod dpi;
pub mod game;
pub mod game_logs;
pub mod game_settings;
pub mod geometry;
pub mod image;
pub mod screenshots;
pub mod system;

pub use display::MonitorInfo;
pub use game::GameWindow;
pub use game_settings::{FullScreenMode, GameSettingsInfo};
pub use geometry::{Point, Rect};
