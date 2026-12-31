//! The downloaded resources and their local storage format.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_core::needs::{HideoutLevel, Quest};
use ts_core::{FleaMarket, GameMode, Item, Locale, Trader};

/// Format version of the cache / snapshot files. Increment it on each
/// incompatible change: old files are then ignored.
///
/// 2: ammunition statistics (without a new version, a 304 answer would keep
/// old files that lack them). 3: wiki pages, for the same reason. 4: traders
/// who sell the rounds, content of the ammo packs. 5: what the traders pay at
/// each level, standard version of the weapons. 6: what each trader level asks
/// for, reputation given by the quests. 7: which quest items are handed over.
pub const FORMAT_VERSION: u32 = 7;

/// A remote resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKey {
    /// Items and prices (independent of the language).
    Items(GameMode),
    Traders(GameMode),
    /// Translations of item names.
    ItemNames(GameMode, Locale),
    /// Translations of trader names.
    TraderNames(GameMode, Locale),
    /// Translations of quest names.
    QuestNames(GameMode, Locale),
    /// Quests: wiki page and items they need.
    Quests(GameMode),
    /// Hideout levels: items they need.
    Hideout(GameMode),
    /// Translations of the hideout stations.
    StationNames(GameMode, Locale),
}

impl ResourceKey {
    /// The 8 resources needed for a mode and a language.
    pub fn set_for(mode: GameMode, locale: Locale) -> [ResourceKey; 8] {
        [
            ResourceKey::Items(mode),
            ResourceKey::Traders(mode),
            ResourceKey::ItemNames(mode, locale),
            ResourceKey::TraderNames(mode, locale),
            ResourceKey::QuestNames(mode, locale),
            ResourceKey::Quests(mode),
            ResourceKey::Hideout(mode),
            ResourceKey::StationNames(mode, locale),
        ]
    }

    /// Path relative to the API root (`regular/items_fr`).
    pub fn url_path(&self) -> String {
        match self {
            ResourceKey::Items(m) => format!("{}/items", m.api_path()),
            ResourceKey::Traders(m) => format!("{}/traders", m.api_path()),
            ResourceKey::ItemNames(m, l) => format!("{}/items_{}", m.api_path(), l.code()),
            ResourceKey::TraderNames(m, l) => format!("{}/traders_{}", m.api_path(), l.code()),
            ResourceKey::QuestNames(m, l) => format!("{}/tasks_{}", m.api_path(), l.code()),
            ResourceKey::Quests(m) => format!("{}/tasks", m.api_path()),
            ResourceKey::Hideout(m) => format!("{}/hideout", m.api_path()),
            ResourceKey::StationNames(m, l) => format!("{}/hideout_{}", m.api_path(), l.code()),
        }
    }

    /// Name of the cache / snapshot file (`regular_items_fr.json.gz`).
    pub fn file_name(&self) -> String {
        format!("{}.json.gz", self.url_path().replace('/', "_"))
    }
}

impl std::fmt::Display for ResourceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.url_path())
    }
}

/// HTTP validators for conditional requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// A resource stored locally (disk cache or snapshot).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry<T> {
    pub format: u32,
    pub resource: String,
    pub validators: Validators,
    /// Time (Unix, s) of the last download or revalidation.
    pub fetched_at: i64,
    pub payload: T,
}

/// Items and market parameters, without the names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemsPayload {
    pub items: Vec<Item>,
    pub flea: FleaMarket,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradersPayload {
    pub traders: Vec<Trader>,
}

/// The quests, without their names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestsPayload {
    pub quests: Vec<Quest>,
}

/// The hideout levels, with the English names of the stations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HideoutPayload {
    pub levels: Vec<HideoutLevel>,
}

/// Filtered translations: only the useful keys are kept
/// (`<id> Name`, `<id> ShortName`, `<id> Nickname`, `<id> name` for the quests,
/// and `hideout_area_<n>_name` for the hideout stations).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NamesPayload {
    pub names: HashMap<String, String>,
}

impl NamesPayload {
    pub fn get(&self, id: &str, suffix: &str) -> Option<&str> {
        // Avoids allocating a key on each lookup in the common case.
        let mut key = String::with_capacity(id.len() + 1 + suffix.len());
        key.push_str(id);
        key.push(' ');
        key.push_str(suffix);
        self.names.get(&key).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_file_names() {
        let k = ResourceKey::ItemNames(GameMode::Pve, Locale::Fr);
        assert_eq!(k.url_path(), "pve/items_fr");
        assert_eq!(k.file_name(), "pve_items_fr.json.gz");
        assert_eq!(ResourceKey::Items(GameMode::Regular).file_name(), "regular_items.json.gz");
    }
}
