//! Immutable catalog: items, traders and indexes, for one mode and one language.
//!
//! A catalog is never modified after it is built. The data service builds a
//! new one on each refresh (off the display thread), then publishes it in one
//! step (`ArcSwap`): readers never copy anything and never see an
//! intermediate state.

use crate::locale::Locale;
use crate::matcher::{Match, NameField, NameIndex, SearchOptions};
use crate::model::{FleaMarket, GameMode, Item, Trader};
use crate::needs::Needs;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Source of the data currently shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataOrigin {
    /// Downloaded (or revalidated) during this session.
    Network,
    /// Read from the disk cache of a previous session.
    Cache,
    /// Copy embedded in the executable.
    Snapshot,
    /// No data available.
    Empty,
}

pub struct Catalog {
    mode: GameMode,
    locale: Locale,
    origin: DataOrigin,
    /// Time (Unix, s) when this data was obtained from the server.
    fetched_at: i64,
    items: Vec<Item>,
    traders: Vec<Trader>,
    flea: FleaMarket,
    item_by_id: HashMap<String, usize>,
    trader_by_id: HashMap<String, usize>,
    names: NameIndex,
    needs: Needs,
}

impl std::fmt::Debug for Catalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Catalog")
            .field("mode", &self.mode)
            .field("locale", &self.locale)
            .field("origin", &self.origin)
            .field("fetched_at", &self.fetched_at)
            .field("items", &self.items.len())
            .field("traders", &self.traders.len())
            .field("names", &self.names)
            .finish()
    }
}

impl Catalog {
    /// Builds the catalog and its indexes (a few tens of ms for the full
    /// catalog: call it off the display thread).
    pub fn new(
        mode: GameMode,
        locale: Locale,
        origin: DataOrigin,
        fetched_at: i64,
        items: Vec<Item>,
        traders: Vec<Trader>,
        flea: FleaMarket,
    ) -> Self {
        let item_by_id = items.iter().enumerate().map(|(i, it)| (it.id.clone(), i)).collect();
        let trader_by_id = traders.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
        let names = NameIndex::build(
            items
                .iter()
                .enumerate()
                .flat_map(|(i, it)| [(i, NameField::Name, it.name.as_str()), (i, NameField::ShortName, it.short_name.as_str())]),
        );
        Catalog { mode, locale, origin, fetched_at, items, traders, flea, item_by_id, trader_by_id, names, needs: Needs::default() }
    }

    /// Adds the quests and the hideout levels.
    pub fn with_needs(mut self, needs: Needs) -> Self {
        self.needs = needs;
        self
    }

    pub fn needs(&self) -> &Needs {
        &self.needs
    }

    pub fn empty(mode: GameMode, locale: Locale) -> Self {
        Catalog::new(mode, locale, DataOrigin::Empty, 0, Vec::new(), Vec::new(), FleaMarket::default())
    }

    pub fn mode(&self) -> GameMode {
        self.mode
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn origin(&self) -> DataOrigin {
        self.origin
    }

    pub fn fetched_at(&self) -> i64 {
        self.fetched_at
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn traders(&self) -> &[Trader] {
        &self.traders
    }

    pub fn flea(&self) -> &FleaMarket {
        &self.flea
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn item(&self, index: usize) -> Option<&Item> {
        self.items.get(index)
    }

    pub fn item_by_id(&self, id: &str) -> Option<&Item> {
        self.item_by_id.get(id).map(|&i| &self.items[i])
    }

    /// The item as players own it: a weapon comes with its standard parts.
    pub fn as_owned<'a>(&'a self, item: &'a Item) -> &'a Item {
        item.default_preset.as_deref().and_then(|id| self.item_by_id(id)).unwrap_or(item)
    }

    pub fn trader_by_id(&self, id: &str) -> Option<&Trader> {
        self.trader_by_id.get(id).map(|&i| &self.traders[i])
    }

    pub fn name_index(&self) -> &NameIndex {
        &self.names
    }

    pub fn search(&self, text: &str, opts: &SearchOptions) -> Vec<Match> {
        self.names.search(text, opts)
    }

    /// Date of the most recent price update among the items.
    pub fn prices_updated_at(&self) -> Option<i64> {
        self.items.iter().filter_map(|i| i.updated).max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemFlags;

    pub(crate) fn item(id: &str, name: &str, short: &str) -> Item {
        Item {
            id: id.into(),
            name: name.into(),
            short_name: short.into(),
            normalized_name: name.to_lowercase().replace(' ', "-"),
            width: 1,
            height: 1,
            base_price: 1000,
            flags: ItemFlags::empty(),
            last_low_price: Some(5000),
            avg24h_price: Some(5200),
            low24h_price: None,
            high24h_price: None,
            change_last48h_percent: None,
            last_offer_count: None,
            updated: Some(100),
            min_level_for_flea: None,
            sell_to_trader: vec![],
            grid_image_link: None,
            icon_link: None,
            background_color: None,
            wiki_page: None,
            ammo: None,
            pack_of: None,
            default_preset: None,
        }
    }

    #[test]
    fn lookups_and_search() {
        let c = Catalog::new(
            GameMode::Regular,
            Locale::En,
            DataOrigin::Network,
            42,
            vec![item("a", "Salewa first aid kit", "Salewa"), item("b", "Grizzly medical kit", "Grizzly")],
            vec![],
            FleaMarket::default(),
        );
        assert_eq!(c.item_by_id("b").unwrap().short_name, "Grizzly");
        assert!(c.item_by_id("zzz").is_none());
        let m = c.search("Salewa first aid klt", &SearchOptions::default());
        assert_eq!(c.item(m[0].item_index).unwrap().id, "a");
        assert_eq!(c.prices_updated_at(), Some(100));
    }

    #[test]
    fn empty_catalog_is_safe() {
        let c = Catalog::empty(GameMode::Pve, Locale::Fr);
        assert!(c.is_empty());
        assert!(c.search("anything", &SearchOptions::default()).is_empty());
        assert_eq!(c.origin(), DataOrigin::Empty);
    }
}
