//! Repérage des éléments d'interface de Tarkov dans une capture.
//!
//! Pas d'OCR ici : on localise seulement les zones à lire, très vite (moins
//! d'une milliseconde), à partir des couleurs exactes de l'interface relevées
//! sur des captures 1.3.5 :
//! - [`tooltip`] : l'infobulle de survol (cadre gris, fond noir, nom complet) ;
//! - [`inspect`] : les fenêtres d'inspection (barre de titre, bouton rouge) ;
//! - [`cell`] : l'objet de grille sous le curseur et son nom court.
//!
//! Les couleurs sont regroupées dans [`UiTheme`] : si un patch les change, ou
//! en HDR, on ajuste le thème sans toucher aux algorithmes.
//!
//! Toutes les coordonnées sont celles du bureau virtuel (comme [`Frame::origin`]).

pub mod cell;
pub mod inspect;
pub mod signature;
pub mod theme;
pub mod tooltip;

pub use cell::{ItemCell, find_item_cell};
pub use inspect::{InspectWindow, find_inspect_windows};
pub use signature::signature;
pub use theme::{ColorRange, UiTheme};
pub use tooltip::{TooltipBox, find_tooltip};

#[doc(no_inline)]
pub use ts_capture::Frame;
