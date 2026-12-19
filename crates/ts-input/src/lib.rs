//! Raccourcis clavier globaux.
//!
//! RatScanner intercepte la souris et le clavier avec des hooks bas niveau
//! **synchrones** : tant que le traitement n'est pas fini, l'entrée est
//! bloquée, d'où des saccades (RatScanner #595). Ici, on utilise
//! `RegisterHotKey` : c'est Windows qui détecte la combinaison et poste un
//! message à notre thread. Le jeu n'attend jamais après nous.
//!
//! Limite connue : une touche enregistrée est « consommée » (le jeu ne la
//! reçoit plus). On choisit donc des touches que le jeu n'utilise pas, et
//! chaque raccourci est réglable. Les combinaisons avec un bouton de souris
//! (« Shift+MouseLeft ») sont lues par scrutation de l'état des boutons : le
//! clic n'est ni retardé ni consommé, le jeu le reçoit normalement.

use crossbeam_channel::Receiver;
use std::time::Instant;
use ts_config::Hotkey;

#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::HotkeyListener;

/// Un raccourci a été déclenché.
#[derive(Debug, Clone)]
pub struct HotkeyEvent<A> {
    pub action: A,
    pub hotkey: Hotkey,
    /// Instant de réception, pour mesurer la latence de bout en bout.
    pub at: Instant,
}

/// Un raccourci n'a pas pu être enregistré.
#[derive(Debug, Clone)]
pub struct RegistrationFailure {
    pub hotkey: Hotkey,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("le thread d'écoute des raccourcis n'a pas démarré")]
    ThreadStart,
}

/// Interface commune (permet un faux écouteur dans les tests).
pub trait HotkeySource<A> {
    fn events(&self) -> &Receiver<HotkeyEvent<A>>;
}
