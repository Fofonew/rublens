//! Rublens domain core.
//!
//! This crate depends on no Windows API and no network: everything in it can
//! be unit tested. It contains:
//! - the data model ([`Item`], [`Trader`], [`Catalog`]);
//! - the context parameters ([`GameMode`], [`Locale`]);
//! - multilingual text normalization ([`text`]);
//! - the fuzzy search index used to match OCR output to an item ([`matcher`]);
//! - price, flea fee and best sale calculation ([`pricing`]);
//! - ammunition statistics, and which rounds are worth keeping ([`ammo`]);
//! - what the traders sell to the player ([`progress`]);
//! - price just below another offer ([`amount`]);
//! - what an item is still needed for, in the hideout and the quests ([`needs`]);
//! - wiki pages of the items ([`wiki`]).

pub mod ammo;
pub mod amount;
pub mod catalog;
pub mod format;
pub mod image;
pub mod locale;
pub mod matcher;
pub mod model;
pub mod needs;
pub mod pricing;
pub mod progress;
pub mod text;
pub mod time;
pub mod wiki;

pub use ammo::{AmmoAdvice, AmmoOffer, AmmoStats, AmmoVerdict, LockedOffer, Neighbor};
pub use catalog::{Catalog, DataOrigin};
pub use image::RgbImage;
pub use locale::{Locale, Script};
pub use matcher::{Match, NameField, NameIndex, SearchOptions};
pub use model::{FleaMarket, GameMode, Item, ItemFlags, LoyaltyLevel, PayRate, Trader, TraderOffer};
pub use needs::{NeedMode, Needs, Want};
pub use pricing::{AdviceReason, BestSale, FeeContext, FleaQuote, FleaReference, PriceSummary, SellAdvice, SellRules, TraderQuote, advise};
pub use progress::{Buyer, Counts, Manual, Progress};
