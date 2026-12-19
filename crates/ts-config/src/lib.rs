//! Configuration de Rublens.
//!
//! Principe : tout ce qui varie selon le joueur ou sa machine (langue du jeu,
//! mode PvP/PvE, raccourcis, apparence…) est un réglage, avec une valeur par
//! défaut raisonnable et, quand c'est possible, une détection automatique
//! (`LanguageSetting::Auto`). Aucun module ne lit de valeur codée en dur.
//!
//! - [`Settings`] : la structure complète, sérialisée en TOML ;
//! - [`ConfigStore`] : chargement, validation, sauvegarde atomique et
//!   notification des abonnés à chaque changement ;
//! - [`AppPaths`] : emplacements des fichiers (mode installé ou portable) ;
//! - [`Hotkey`] : raccourcis clavier lisibles (`"Ctrl+Shift+F9"`).

pub mod hotkey;
pub mod paths;
pub mod settings;
pub mod store;

pub use hotkey::{Hotkey, HotkeyParseError, Key, Modifiers};
pub use paths::{AppPaths, Migration};
pub use settings::*;
pub use store::{ConfigError, ConfigStore};
