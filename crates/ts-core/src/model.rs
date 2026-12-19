//! Modèle de données métier, indépendant du format de l'API.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Mode de jeu : les prix (et parfois les objets) diffèrent entre PvP et PvE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    /// PvP (« regular » dans l'API).
    #[default]
    Regular,
    Pve,
}

impl GameMode {
    pub const ALL: [GameMode; 2] = [GameMode::Regular, GameMode::Pve];

    /// Segment d'URL utilisé par json.tarkov.dev.
    pub const fn api_path(self) -> &'static str {
        match self {
            GameMode::Regular => "regular",
            GameMode::Pve => "pve",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            GameMode::Regular => "PvP",
            GameMode::Pve => "PvE",
        }
    }

    pub const fn toggled(self) -> GameMode {
        match self {
            GameMode::Regular => GameMode::Pve,
            GameMode::Pve => GameMode::Regular,
        }
    }
}

impl fmt::Display for GameMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Sous-ensemble utile des `types` d'un objet, stocké en bits.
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

    /// Construit les drapeaux depuis la liste `types` de l'API ; les types
    /// inconnus sont ignorés (compatibilité avec les futures versions).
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

/// Offre de rachat d'un marchand pour un objet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraderOffer {
    pub trader_id: String,
    /// Prix dans la devise du marchand.
    pub price: u64,
    /// Devise (`RUB`, `USD`, `EUR`).
    pub currency: String,
    /// Prix converti en roubles.
    pub price_rub: u64,
}

/// Un objet du jeu, avec ses prix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    /// Nom complet dans la langue du catalogue (vide tant que les traductions
    /// ne sont pas appliquées).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub short_name: String,
    /// Slug anglais stable (`colt-m4a1-556x45-assault-rifle`).
    pub normalized_name: String,
    pub width: u8,
    pub height: u8,
    pub base_price: u64,
    pub flags: ItemFlags,
    /// Prix flea le plus bas lors du dernier relevé (« prix flea récent »).
    pub last_low_price: Option<u64>,
    pub avg24h_price: Option<u64>,
    pub low24h_price: Option<u64>,
    pub high24h_price: Option<u64>,
    pub change_last48h_percent: Option<f32>,
    pub last_offer_count: Option<u32>,
    /// Date (Unix, secondes) de la dernière mise à jour des prix.
    pub updated: Option<i64>,
    pub min_level_for_flea: Option<u32>,
    pub sell_to_trader: Vec<TraderOffer>,
    pub grid_image_link: Option<String>,
    pub icon_link: Option<String>,
    pub background_color: Option<String>,
}

impl Item {
    /// Nombre de cases occupées dans l'inventaire (au moins 1).
    pub fn slots(&self) -> u32 {
        (u32::from(self.width) * u32::from(self.height)).max(1)
    }

    pub fn can_sell_on_flea(&self) -> bool {
        !self.flags.contains(ItemFlags::NO_FLEA)
    }

    /// Nom à afficher, avec repli sur le slug si la traduction manque.
    pub fn display_name(&self) -> String {
        if self.name.is_empty() { self.normalized_name.replace('-', " ") } else { self.name.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trader {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub normalized_name: String,
    pub image_link: Option<String>,
}

impl Trader {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { &self.normalized_name } else { &self.name }
    }
}

/// Paramètres globaux du marché aux puces, utilisés pour le calcul des frais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleaMarket {
    pub enabled: bool,
    pub min_player_level: u32,
    pub sell_offer_fee_rate: f64,
    pub sell_requirement_fee_rate: f64,
}

impl Default for FleaMarket {
    /// Valeurs observées sur l'API (décembre 2026), utilisées seulement si
    /// l'API ne les fournit pas.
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
        assert_eq!(GameMode::Pve.toggled(), GameMode::Regular);
    }
}
