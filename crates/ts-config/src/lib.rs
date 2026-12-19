//! Rublens configuration.
//!
//! Principle: everything that varies with the player or their machine (game
//! language, PvP/PvE mode, hotkeys, appearance, ...) is a setting, with a
//! sensible default value and, when possible, automatic detection
//! (`LanguageSetting::Auto`). No module reads a hard-coded value.
//!
//! - [`Settings`]: the full structure, serialized as TOML;
//! - [`ConfigStore`]: loading, validation, atomic saving and notification of
//!   subscribers on each change;
//! - [`AppPaths`]: file locations (installed or portable mode);
//! - [`Hotkey`]: readable keyboard shortcuts (`"Ctrl+Shift+F9"`).

pub mod hotkey;
pub mod paths;
pub mod settings;
pub mod store;

pub use hotkey::{Hotkey, HotkeyParseError, Key, Modifiers};
pub use paths::{AppPaths, Migration};
pub use settings::*;
pub use store::{ConfigError, ConfigStore};
