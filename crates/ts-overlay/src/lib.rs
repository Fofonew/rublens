//! Carte de prix en surimpression et icône de notification.
//!
//! Le contenu ([`Card`]) est décrit sans rien savoir du rendu. Le rendu
//! Windows ([`Overlay`]) est une fenêtre *layered* dessinée avec
//! Direct2D/DirectWrite : transparente aux clics, toujours au premier plan,
//! absente de la barre des tâches, et qui ne prend **jamais** le focus (le jeu
//! garde la main). Pas de moteur d'interface embarqué : quelques centaines de
//! Ko, aucun processus à part.

pub mod card;
pub mod place;
pub mod style;
#[cfg(windows)]
mod win;

pub use card::{Accent, Card, Row, Tone};
pub use place::{Side, panel_fractions, panel_position, place};
pub use style::{Color, Density, Palette, Style};
#[cfg(windows)]
pub use win::{Overlay, notify_running, render_preview};

use std::time::Duration;
use ts_platform::{Point, Rect};

/// Où et combien de temps afficher une carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShowRequest {
    /// Élément à ne pas masquer (infobulle, barre de titre) : la carte se
    /// place autour.
    pub anchor: Rect,
    /// Zone où la carte doit tenir (fenêtre du jeu).
    pub bounds: Rect,
    /// Facteur de taille (échelle de l'UI du jeu × réglage utilisateur).
    pub scale: f32,
    pub duration: Duration,
    /// Masque la carte si le curseur s'éloigne de plus de `distance` pixels
    /// de `origin`.
    pub hide_on_move: Option<(Point, u32)>,
    /// Masque la carte dès que le curseur sort de cette zone (l'objet lu).
    pub keep_inside: Option<Rect>,
    /// Côté préféré autour de l'ancre.
    pub side: Side,
    /// Écart entre la carte et l'ancre (pixels).
    pub gap: i32,
}

/// Affichage dans le panneau fixe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelRequest {
    /// Zone de référence (fenêtre du jeu).
    pub bounds: Rect,
    pub scale: f32,
    /// Position (voir [`panel_position`]).
    pub x: f32,
    pub y: f32,
    /// Verrouillé : transparent aux clics. Sinon il se déplace à la souris.
    pub locked: bool,
}

/// Messages qu'une autre instance (la fenêtre de réglages) peut envoyer à
/// l'application qui tourne, avec [`notify_running`].
pub mod external {
    /// La configuration vient d'être enregistrée : la relire tout de suite.
    pub const CONFIG_CHANGED: u32 = 1;
    /// Montrer un aperçu de la carte (ou du panneau) sur l'écran du jeu.
    pub const PREVIEW: u32 = 2;
    /// Rechercher une mise à jour maintenant.
    pub const CHECK_UPDATE: u32 = 3;
}

/// Entrée du menu de l'icône de notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntry {
    Item { id: u32, label: String, checked: bool, enabled: bool },
    Separator,
}

/// Menu et info-bulle de l'icône de notification.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayMenu {
    pub tooltip: String,
    pub entries: Vec<TrayEntry>,
}

/// Événements remontés à l'application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OverlayEvent {
    /// Choix dans le menu de l'icône (identifiant de [`TrayEntry::Item`]).
    Menu(u32),
    /// Double-clic sur l'icône.
    TrayActivated,
    /// Le panneau a été déplacé à la souris : nouvelle position (fractions,
    /// voir [`panel_position`]).
    PanelMoved { x: f32, y: f32 },
    /// Message d'une autre instance (voir [`external`]).
    External(u32),
}

/// Compose une image BGRA à alpha prémultiplié sur un fond opaque `rgb`
/// (aperçus, tests). Renvoie du BGRA opaque.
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
    #[error("impossible de démarrer le thread d'affichage")]
    Thread,
    #[error("erreur système : {0}")]
    System(String),
}
