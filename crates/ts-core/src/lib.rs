//! Cœur métier de Rublens.
//!
//! Ce crate ne dépend d'aucune API Windows ni du réseau : tout y est testable
//! unitairement. Il contient :
//! - le modèle de données ([`Item`], [`Trader`], [`Catalog`]) ;
//! - les paramètres de contexte ([`GameMode`], [`Locale`]) ;
//! - la normalisation de texte multilingue ([`text`]) ;
//! - l'index de recherche floue utilisé pour apparier une sortie OCR à un objet ([`matcher`]) ;
//! - le calcul des prix, frais flea et meilleure vente ([`pricing`]).

pub mod catalog;
pub mod format;
pub mod locale;
pub mod matcher;
pub mod model;
pub mod pricing;
pub mod text;
pub mod time;

pub use catalog::{Catalog, DataOrigin};
pub use locale::{Locale, Script};
pub use matcher::{Match, NameField, NameIndex, SearchOptions};
pub use model::{FleaMarket, GameMode, Item, ItemFlags, Trader, TraderOffer};
pub use pricing::{AdviceReason, BestSale, FeeContext, FleaQuote, FleaReference, PriceSummary, SellAdvice, SellRules, TraderQuote, advise};
