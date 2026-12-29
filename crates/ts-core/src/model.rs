//! Domain data model, independent of the API format.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Game mode: prices (and sometimes items) differ between them, and each one
/// has its own character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    /// PvP ("regular" in the API).
    #[default]
    Regular,
    Pve,
    /// Seasonal PvP, whatever the season: the API serves the current one.
    Season,
}

impl GameMode {
    pub const ALL: [GameMode; 3] = [GameMode::Regular, GameMode::Pve, GameMode::Season];

    /// URL segment used by json.tarkov.dev.
    pub const fn api_path(self) -> &'static str {
        match self {
            GameMode::Regular => "regular",
            GameMode::Pve => "pve",
            GameMode::Season => "pvp-season",
        }
    }

    /// English name, for the logs and the tools.
    pub const fn label(self) -> &'static str {
        match self {
            GameMode::Regular => "PvP",
            GameMode::Pve => "PvE",
            GameMode::Season => "PvP Seasonal",
        }
    }

    /// Next mode, in the order of [`GameMode::ALL`].
    pub const fn next(self) -> GameMode {
        match self {
            GameMode::Regular => GameMode::Pve,
            GameMode::Pve => GameMode::Season,
            GameMode::Season => GameMode::Regular,
        }
    }
}

impl fmt::Display for GameMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Useful subset of an item's `types`, stored as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemFlags(pub u32);

impl ItemFlags {
    pub const NO_FLEA: ItemFlags = ItemFlags(1 << 0);
    pub const GUN: ItemFlags = ItemFlags(1 << 1);
    pub const PRESET: ItemFlags = ItemFlags(1 << 2);
    pub const KEYS: ItemFlags = ItemFlags(1 << 3);
    pub const AMMO: ItemFlags = ItemFlags(1 << 4);
    pub const AMMO_BOX: ItemFlags = ItemFlags(1 << 5);
    pub const CONTAINER: ItemFlags = ItemFlags(1 << 6);
    pub const MARKED_ONLY: ItemFlags = ItemFlags(1 << 7);
    pub const MODS: ItemFlags = ItemFlags(1 << 8);
    pub const BARTER: ItemFlags = ItemFlags(1 << 9);

    pub const fn empty() -> Self {
        ItemFlags(0)
    }

    pub const fn contains(self, other: ItemFlags) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: ItemFlags) {
        self.0 |= other.0;
    }

    /// Builds the flags from the API `types` list. Unknown types are ignored
    /// (compatibility with future versions).
    pub fn from_api_types<'a>(types: impl IntoIterator<Item = &'a str>) -> Self {
        let mut flags = ItemFlags::empty();
        for t in types {
            let f = match t {
                "noFlea" => ItemFlags::NO_FLEA,
                "gun" => ItemFlags::GUN,
                "preset" => ItemFlags::PRESET,
                "keys" => ItemFlags::KEYS,
                "ammo" => ItemFlags::AMMO,
                "ammoBox" => ItemFlags::AMMO_BOX,
                "container" => ItemFlags::CONTAINER,
                "markedOnly" => ItemFlags::MARKED_ONLY,
                "mods" => ItemFlags::MODS,
                "barter" => ItemFlags::BARTER,
                _ => continue,
            };
            flags.insert(f);
        }
        flags
    }
}

/// A trader's buy offer for an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraderOffer {
    pub trader_id: String,
    /// Price in the trader's currency.
    pub price: u64,
    /// Currency (`RUB`, `USD`, `EUR`).
    pub currency: String,
    /// Price converted to roubles.
    pub price_rub: u64,
}

/// A game item, with its prices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    /// Full name in the catalog language (empty until the translations are
    /// applied).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub short_name: String,
    /// Stable English slug (`colt-m4a1-556x45-assault-rifle`).
    pub normalized_name: String,
    pub width: u8,
    pub height: u8,
    pub base_price: u64,
    pub flags: ItemFlags,
    /// Lowest flea price at the last reading ("recent flea price").
    pub last_low_price: Option<u64>,
    pub avg24h_price: Option<u64>,
    pub low24h_price: Option<u64>,
    pub high24h_price: Option<u64>,
    pub change_last48h_percent: Option<f32>,
    pub last_offer_count: Option<u32>,
    /// Date (Unix, seconds) of the last price update.
    pub updated: Option<i64>,
    pub min_level_for_flea: Option<u32>,
    pub sell_to_trader: Vec<TraderOffer>,
    pub grid_image_link: Option<String>,
    pub icon_link: Option<String>,
    pub background_color: Option<String>,
    /// Page of the item on the wiki (see [`crate::wiki`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wiki_page: Option<String>,
    /// Ammunition only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<crate::ammo::AmmoStats>,
    /// Ammo packs only: identifier of the round inside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_of: Option<String>,
    /// Weapons only: identifier of the weapon with its standard parts. The
    /// weapon itself is the bare receiver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
}

impl Item {
    /// Number of inventory slots taken (at least 1).
    pub fn slots(&self) -> u32 {
        (u32::from(self.width) * u32::from(self.height)).max(1)
    }

    pub fn can_sell_on_flea(&self) -> bool {
        !self.flags.contains(ItemFlags::NO_FLEA)
    }

    /// Name to display, falling back to the slug if the translation is missing.
    pub fn display_name(&self) -> String {
        if self.name.is_empty() { self.normalized_name.replace('-', " ") } else { self.name.clone() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Trader {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub normalized_name: String,
    pub image_link: Option<String>,
    /// What the trader pays, by loyalty level.
    #[serde(default)]
    pub pay_rates: Vec<PayRate>,
    /// What each loyalty level asks for.
    #[serde(default)]
    pub levels: Vec<LoyaltyLevel>,
}

/// What a trader asks for before giving a loyalty level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoyaltyLevel {
    pub level: u8,
    /// Level of the character.
    pub player: u32,
    /// Reputation, in hundredths.
    pub reputation: i32,
}

/// Share of the base price a trader pays from a loyalty level on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayRate {
    pub level: u8,
    /// In ten-thousandths, to compute whole roubles as the game does.
    pub per_10k: u32,
}

impl Trader {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { &self.normalized_name } else { &self.name }
    }

    /// Rate at a loyalty level, in ten-thousandths of the base price.
    pub fn pay_rate(&self, level: u8) -> Option<u32> {
        self.pay_rates.iter().filter(|r| r.level <= level).max_by_key(|r| r.level).map(|r| r.per_10k).filter(|&r| r > 0)
    }

    /// Does the loyalty level change what the trader pays?
    pub fn pays_by_level(&self) -> bool {
        self.pay_rates.windows(2).any(|w| w[0].per_10k != w[1].per_10k)
    }
}

/// Global flea market parameters, used for the fee calculation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleaMarket {
    pub enabled: bool,
    pub min_player_level: u32,
    pub sell_offer_fee_rate: f64,
    pub sell_requirement_fee_rate: f64,
}

impl Default for FleaMarket {
    /// Values observed on the API (December 2026), used only if the API does
    /// not provide them.
    fn default() -> Self {
        FleaMarket { enabled: true, min_player_level: 15, sell_offer_fee_rate: 0.05, sell_requirement_fee_rate: 0.05 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_from_api_types_ignore_unknown() {
        let f = ItemFlags::from_api_types(["gun", "noFlea", "somethingNew"]);
        assert!(f.contains(ItemFlags::GUN));
        assert!(f.contains(ItemFlags::NO_FLEA));
        assert!(!f.contains(ItemFlags::KEYS));
    }

    #[test]
    fn game_mode_paths() {
        assert_eq!(GameMode::Regular.api_path(), "regular");
        assert_eq!(GameMode::Pve.api_path(), "pve");
        assert_eq!(GameMode::Season.api_path(), "pvp-season");
    }

    #[test]
    fn the_switch_goes_through_every_mode() {
        let mut mode = GameMode::ALL[0];
        for expected in GameMode::ALL {
            assert_eq!(mode, expected);
            mode = mode.next();
        }
        assert_eq!(mode, GameMode::ALL[0]);
    }
}
