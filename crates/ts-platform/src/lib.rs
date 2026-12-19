//! Couche système de Rublens (Windows).
//!
//! Tout ce qui dépend de l'environnement est détecté ici, puis exposé sous
//! forme de types simples aux autres modules :
//! - [`dpi`] : mode DPI par écran (coordonnées en pixels physiques partout) ;
//! - [`display`] : écrans, facteur d'échelle, HDR ;
//! - [`game`] : fenêtre du jeu et échelle de son interface ;
//! - [`game_settings`] : langue, résolution et mode d'affichage lus dans les
//!   fichiers de réglages du jeu ;
//! - [`system`] : langue du système, position du curseur, bip.

pub mod display;
pub mod dpi;
pub mod game;
pub mod game_settings;
pub mod geometry;
pub mod system;

pub use display::MonitorInfo;
pub use game::GameWindow;
pub use game_settings::{FullScreenMode, GameSettingsInfo};
pub use geometry::{Point, Rect};
