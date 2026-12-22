//! Rublens domain core.
//!
//! This crate depends on no Windows API and no network: everything in it can
//! be unit tested. It contains:
//! - the data model ([`Item`], [`Trader`], [`Catalog`]);
//! - the context parameters ([`GameMode`], [`Locale`]);
//! - multilingual text normalization ([`text`]);
//! - the fuzzy search index used to match OCR output to an item ([`matcher`]);
//! - price, flea fee and best sale calculation ([`pricing`]);
//! - ammunition statistics ([`ammo`]);
//! - price just below another offer ([`amount`]);
//! - wiki pages of the items ([`wiki`]).

pub mod ammo;
pub mod amount;
pub mod catalog;
pub mod format;
pub mod image;
pub mod locale;
pub mod matcher;
pub mod model;
pub mod pricing;
pub mod text;
pub mod time;
pub mod wiki;

pub use ammo::AmmoStats;
pub use catalog::{Catalog, DataOrigin};
pub use image::RgbImage;
pub use locale::{Locale, Script};
pub use matcher::{Match, NameField, NameIndex, SearchOptions};
pub use model::{FleaMarket, GameMode, Item, ItemFlags, Trader, TraderOffer};
pub use pricing::{AdviceReason, BestSale, FeeContext, FleaQuote, FleaReference, PriceSummary, SellAdvice, SellRules, TraderQuote, advise};
