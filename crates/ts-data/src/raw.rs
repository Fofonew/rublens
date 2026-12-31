//! Raw json.tarkov.dev format and conversion to the model.
//!
//! Only the useful fields are declared: serde skips everything else while
//! streaming (weapon properties, descriptions…), without ever building a full
//! JSON tree in memory.

use crate::resource::{HideoutPayload, ItemsPayload, NamesPayload, QuestsPayload, TradersPayload};
use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use ts_core::needs::{HideoutLevel, LevelNeed, Quest, QuestNeed};
use ts_core::{AmmoOffer, AmmoStats, FleaMarket, Item, ItemFlags, LoyaltyLevel, PayRate, Trader, TraderOffer};

// ---------- Items ----------

#[derive(Deserialize)]
pub(crate) struct ItemsFile {
    data: ItemsData,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemsData {
    items: MapValues<RawItem>,
    #[serde(default)]
    flea_market: Option<RawFlea>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawItem {
    id: String,
    #[serde(default)]
    normalized_name: Option<String>,
    #[serde(default, deserialize_with = "lenient_u64")]
    width: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    height: Option<u64>,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default, deserialize_with = "lenient_u64")]
    base_price: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    last_low_price: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    avg24h_price: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    low24h_price: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    high24h_price: Option<u64>,
    #[serde(default)]
    change_last48h_percent: Option<f64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    last_offer_count: Option<u64>,
    #[serde(default)]
    updated: Option<String>,
    #[serde(default, deserialize_with = "lenient_u64")]
    min_level_for_flea: Option<u64>,
    #[serde(default)]
    sell_to_trader: Option<Vec<RawTraderOffer>>,
    #[serde(default)]
    grid_image_link: Option<String>,
    #[serde(default)]
    icon_link: Option<String>,
    #[serde(default)]
    background_color: Option<String>,
    #[serde(default)]
    wiki_link: Option<String>,
    #[serde(default, deserialize_with = "properties")]
    properties: Properties,
    #[serde(default)]
    buy_from_trader: Option<Vec<RawSale>>,
    #[serde(default)]
    contains_items: Option<Vec<RawContent>>,
}

/// Offer of a trader to the player.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSale {
    trader: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    min_trader_level: Option<u64>,
    #[serde(default)]
    task_unlock: Option<String>,
}

impl RawSale {
    fn into_offer(self) -> AmmoOffer {
        AmmoOffer {
            trader_id: self.trader,
            level: self.min_trader_level.unwrap_or(1).min(255) as u8,
            quest: self.task_unlock,
            quest_name: None,
        }
    }
}

#[derive(Deserialize)]
struct RawContent {
    item: String,
}

/// `properties` of a round. The other item kinds have other fields under the
/// same name: see [`properties`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAmmo {
    caliber: String,
    #[serde(default)]
    ammo_type: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    projectile_count: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    damage: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    penetration_power: Option<u64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    armor_damage: Option<u64>,
    #[serde(default)]
    fragmentation_chance: Option<f64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    initial_speed: Option<u64>,
}

impl RawAmmo {
    /// Grenades and flashbangs are not compared by damage and penetration.
    fn into_stats(self) -> Option<AmmoStats> {
        if !matches!(self.ammo_type.as_str(), "bullet" | "buckshot") {
            return None;
        }
        let int = |v: Option<u64>| v.unwrap_or(0).min(u64::from(u32::MAX)) as u32;
        Some(AmmoStats {
            projectiles: int(self.projectile_count).max(1),
            damage: int(self.damage),
            penetration: int(self.penetration_power),
            armor_damage: int(self.armor_damage),
            fragmentation: self.fragmentation_chance.filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0) as f32,
            speed: int(self.initial_speed),
            caliber: self.caliber,
            offers: Vec::new(),
        })
    }
}

/// What is kept of the `properties`, which depend on the kind of item.
#[derive(Default)]
struct Properties {
    ammo: Option<AmmoStats>,
    default_preset: Option<String>,
}

/// Reads the `properties` of ammunition and weapons, and drops those of other
/// items. An unexpected format only loses them, never the prices.
fn properties<'de, D: Deserializer<'de>>(d: D) -> Result<Properties, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let default_preset = value.get("defaultPreset").and_then(|p| p.as_str()).map(str::to_owned);
    let is_ammo = value.get("propertiesType").and_then(|t| t.as_str()) == Some("ItemPropertiesAmmo");
    let ammo = if is_ammo { serde_json::from_value::<RawAmmo>(value).ok().and_then(RawAmmo::into_stats) } else { None };
    Ok(Properties { ammo, default_preset })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTraderOffer {
    trader: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    price: Option<u64>,
    #[serde(default, rename = "priceRUB", deserialize_with = "lenient_u64")]
    price_rub: Option<u64>,
    #[serde(default)]
    currency: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFlea {
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default, deserialize_with = "lenient_u64")]
    min_player_level: Option<u64>,
    #[serde(default)]
    sell_offer_fee_rate: Option<f64>,
    #[serde(default)]
    sell_requirement_fee_rate: Option<f64>,
}

fn yes() -> bool {
    true
}

impl ItemsFile {
    pub(crate) fn into_payload(self) -> ItemsPayload {
        let defaults = FleaMarket::default();
        let flea = self
            .data
            .flea_market
            .map(|f| FleaMarket {
                enabled: f.enabled,
                min_player_level: f.min_player_level.map_or(defaults.min_player_level, |v| v as u32),
                sell_offer_fee_rate: f.sell_offer_fee_rate.unwrap_or(defaults.sell_offer_fee_rate),
                sell_requirement_fee_rate: f.sell_requirement_fee_rate.unwrap_or(defaults.sell_requirement_fee_rate),
            })
            .unwrap_or(defaults);
        let items = self.data.items.0.into_iter().map(RawItem::into_item).collect();
        ItemsPayload { items, flea }
    }
}

impl RawItem {
    fn into_item(self) -> Item {
        let nonzero = |v: Option<u64>| v.filter(|&p| p > 0);
        let flags = ItemFlags::from_api_types(self.types.iter().map(String::as_str));
        let sales = self.buy_from_trader.unwrap_or_default();
        let ammo = self.properties.ammo.map(|a| AmmoStats { offers: sales.into_iter().map(RawSale::into_offer).collect(), ..a });
        let pack_of = match self.contains_items.unwrap_or_default().as_mut_slice() {
            [only] if flags.contains(ItemFlags::AMMO_BOX) => Some(std::mem::take(&mut only.item)),
            _ => None,
        };
        Item {
            flags,
            name: String::new(),
            short_name: String::new(),
            normalized_name: self.normalized_name.unwrap_or_default(),
            width: self.width.unwrap_or(1).clamp(1, 255) as u8,
            height: self.height.unwrap_or(1).clamp(1, 255) as u8,
            base_price: self.base_price.unwrap_or(0),
            last_low_price: nonzero(self.last_low_price),
            avg24h_price: nonzero(self.avg24h_price),
            low24h_price: nonzero(self.low24h_price),
            high24h_price: nonzero(self.high24h_price),
            change_last48h_percent: self.change_last48h_percent.filter(|v| v.is_finite()).map(|v| v as f32),
            last_offer_count: self.last_offer_count.map(|v| v.min(u32::MAX as u64) as u32),
            updated: self.updated.as_deref().and_then(ts_core::time::parse_iso8601_utc),
            min_level_for_flea: self.min_level_for_flea.map(|v| v as u32),
            sell_to_trader: self
                .sell_to_trader
                .unwrap_or_default()
                .into_iter()
                .filter_map(|o| {
                    Some(TraderOffer {
                        price_rub: o.price_rub.or(o.price)?,
                        price: o.price.unwrap_or(0),
                        currency: o.currency.unwrap_or_else(|| "RUB".into()),
                        trader_id: o.trader,
                    })
                })
                .collect(),
            grid_image_link: self.grid_image_link,
            icon_link: self.icon_link,
            background_color: self.background_color,
            wiki_page: self.wiki_link.as_deref().and_then(ts_core::wiki::page_of),
            ammo,
            pack_of,
            default_preset: self.properties.default_preset,
            id: self.id,
        }
    }
}

// ---------- Traders ----------

#[derive(Deserialize)]
pub(crate) struct TradersFile {
    data: MapValues<RawTrader>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTrader {
    id: String,
    #[serde(default)]
    normalized_name: Option<String>,
    #[serde(default)]
    image_link: Option<String>,
    #[serde(default)]
    levels: Vec<RawTraderLevel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTraderLevel {
    #[serde(default, deserialize_with = "lenient_u64")]
    level: Option<u64>,
    #[serde(default)]
    pay_rate: Option<f64>,
    #[serde(default, deserialize_with = "lenient_u64")]
    required_player_level: Option<u64>,
    #[serde(default)]
    required_reputation: Option<f64>,
}

/// A reputation in hundredths.
pub(crate) fn hundredths(reputation: f64) -> i32 {
    (reputation * 100.0).round() as i32
}

impl RawTraderLevel {
    fn asks(&self) -> Option<LoyaltyLevel> {
        // Without the rule, the level cannot be worked out.
        let (player, reputation) = (self.required_player_level?, self.required_reputation?);
        Some(LoyaltyLevel {
            level: u8::try_from(self.level?).ok()?,
            player: u32::try_from(player).ok()?,
            reputation: hundredths(reputation),
        })
    }

    fn into_rate(self) -> Option<PayRate> {
        let rate = self.pay_rate.filter(|r| (0.0..=1.0).contains(r))?;
        Some(PayRate { level: u8::try_from(self.level?).ok()?, per_10k: (rate * 10_000.0).round() as u32 })
    }
}

impl TradersFile {
    pub(crate) fn into_payload(self) -> TradersPayload {
        TradersPayload {
            traders: self
                .data
                .0
                .into_iter()
                .map(|t| Trader {
                    name: String::new(),
                    normalized_name: t.normalized_name.unwrap_or_default(),
                    image_link: t.image_link,
                    levels: t.levels.iter().filter_map(RawTraderLevel::asks).collect(),
                    pay_rates: t.levels.into_iter().filter_map(RawTraderLevel::into_rate).collect(),
                    id: t.id,
                })
                .collect(),
        }
    }
}

// ---------- Quests ----------

#[derive(Deserialize)]
pub(crate) struct QuestsFile {
    data: QuestsData,
}

#[derive(Deserialize)]
struct QuestsData {
    tasks: MapValues<RawQuest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawQuest {
    id: String,
    #[serde(default)]
    normalized_name: Option<String>,
    #[serde(default)]
    wiki_link: Option<String>,
    #[serde(default)]
    faction_name: Option<String>,
    #[serde(default, deserialize_with = "lenient_u64")]
    min_player_level: Option<u64>,
    #[serde(default)]
    objectives: Vec<RawObjective>,
    #[serde(default)]
    needed_keys: Option<Vec<RawKeys>>,
    #[serde(default)]
    finish_rewards: Option<RawRewards>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRewards {
    #[serde(default)]
    trader_standing: Option<Vec<RawStanding>>,
}

#[derive(Deserialize)]
struct RawStanding {
    trader: String,
    standing: f64,
}

#[derive(Deserialize)]
struct RawKeys {
    #[serde(default)]
    keys: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawObjective {
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    count: Option<u64>,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    items: Option<Vec<String>>,
    /// Weapon to build.
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    marker_item: Option<String>,
    #[serde(default)]
    use_any: Option<Vec<String>>,
    #[serde(default)]
    found_in_raid: Option<bool>,
}

impl RawObjective {
    /// Items to bring, if the objective asks for some.
    fn into_need(self) -> Option<QuestNeed> {
        let items = match self.kind.as_str() {
            "giveItem" | "findItem" | "plantItem" => self.items?,
            "mark" => vec![self.marker_item?],
            "buildWeapon" => vec![self.item?],
            "useItem" => self.use_any?,
            _ => return None,
        };
        let count = self.count.unwrap_or(1).clamp(1, 1_000_000) as u32;
        (!items.is_empty() && !self.optional).then(|| QuestNeed {
            objective: Some(self.id),
            items,
            count,
            found_in_raid: self.found_in_raid.unwrap_or(false),
            handed_over: self.kind == "giveItem",
        })
    }
}

impl RawQuest {
    fn into_quest(self) -> Quest {
        let (found, others): (Vec<_>, Vec<_>) = self.objectives.into_iter().partition(|o| o.kind == "findItem");
        let mut needs: Vec<QuestNeed> = others.into_iter().filter_map(RawObjective::into_need).collect();
        // "Find 3" then "hand over 3" are the same three items.
        for find in found.into_iter().filter_map(RawObjective::into_need) {
            if !needs.iter().any(|n| n.items.iter().any(|i| find.items.contains(i))) {
                needs.push(find);
            }
        }
        let keys = self.needed_keys.unwrap_or_default().into_iter().map(|k| k.keys).filter(|k| !k.is_empty());
        needs.extend(keys.map(|items| QuestNeed { objective: None, items, count: 1, found_in_raid: false, handed_over: false }));
        Quest {
            id: self.id,
            name: String::new(),
            normalized_name: self.normalized_name.unwrap_or_default(),
            wiki_page: self.wiki_link.as_deref().and_then(ts_core::wiki::page_of),
            faction: self.faction_name.filter(|f| f != "Any"),
            min_level: self.min_player_level.unwrap_or(0).min(255) as u8,
            needs,
            reputation: self
                .finish_rewards
                .and_then(|r| r.trader_standing)
                .unwrap_or_default()
                .into_iter()
                .map(|s| (s.trader, hundredths(s.standing)))
                .collect(),
        }
    }
}

impl QuestsFile {
    pub(crate) fn into_payload(self) -> QuestsPayload {
        QuestsPayload { quests: self.data.tasks.0.into_iter().map(RawQuest::into_quest).collect() }
    }
}

// ---------- Hideout ----------

#[derive(Deserialize)]
pub(crate) struct HideoutFile {
    data: MapValues<RawStation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStation {
    #[serde(default)]
    name: String,
    #[serde(default)]
    normalized_name: String,
    #[serde(default)]
    levels: Vec<RawLevel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLevel {
    id: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    level: Option<u64>,
    #[serde(default)]
    item_requirements: Vec<RawPart>,
}

#[derive(Deserialize)]
struct RawPart {
    id: String,
    item: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    count: Option<u64>,
    #[serde(default)]
    attributes: RawPartAttributes,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawPartAttributes {
    found_in_raid: Option<bool>,
}

impl HideoutFile {
    pub(crate) fn into_payload(self) -> HideoutPayload {
        let mut levels = Vec::new();
        for station in self.data.0 {
            for l in station.levels {
                levels.push(HideoutLevel {
                    id: l.id,
                    station_key: station.name.clone(),
                    station: station.normalized_name.replace('-', " "),
                    level: l.level.unwrap_or(1).min(255) as u8,
                    needs: l
                        .item_requirements
                        .into_iter()
                        .map(|p| LevelNeed {
                            id: p.id,
                            item: p.item,
                            count: p.count.unwrap_or(1).min(u64::from(u32::MAX)) as u32,
                            found_in_raid: p.attributes.found_in_raid.unwrap_or(false),
                        })
                        .collect(),
                });
            }
        }
        HideoutPayload { levels }
    }
}

// ---------- Translations ----------

#[derive(Deserialize)]
pub(crate) struct NamesFile {
    data: FilteredNames,
}

impl NamesFile {
    pub(crate) fn into_payload(self) -> NamesPayload {
        NamesPayload { names: self.data.0 }
    }
}

/// Suffixes of the translation keys that are kept.
const KEPT_SUFFIXES: [&str; 5] = [" Name", " ShortName", " Nickname", " name", "_name"];

/// Keeps only the useful translations (descriptions, most of the volume, are
/// skipped without being allocated).
struct FilteredNames(HashMap<String, String>);

impl<'de> Deserialize<'de> for FilteredNames {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = FilteredNames;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a translations object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = HashMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if KEPT_SUFFIXES.iter().any(|s| key.ends_with(s)) {
                        if let serde_json::Value::String(v) = map.next_value::<serde_json::Value>()? {
                            out.insert(key, v);
                        }
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(FilteredNames(out))
            }
        }
        d.deserialize_map(V)
    }
}

// ---------- serde helpers ----------

/// Deserializes an object `{ "<id>": T, … }` into a `Vec<T>` (keys ignored).
struct MapValues<T>(Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for MapValues<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = MapValues<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object keyed by id")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while map.next_key::<IgnoredAny>()?.is_some() {
                    out.push(map.next_value::<T>()?);
                }
                Ok(MapValues(out))
            }
        }
        d.deserialize_map(V(PhantomData))
    }
}

/// Lenient positive integer: accepts an integer, a float or `null`.
fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a number or null")
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok((v.is_finite() && v >= 0.0).then(|| v.round() as u64))
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(V)
        }
    }
    d.deserialize_any(V)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEMS: &str = r#"{
      "data": {
        "items": {
          "5447a9cd4bdc2dbd208b4567": {
            "id": "5447a9cd4bdc2dbd208b4567", "name": "5447a9cd4bdc2dbd208b4567 Name",
            "normalizedName": "colt-m4a1-556x45-assault-rifle", "width": 1, "height": 1,
            "types": ["gun", "wearable"], "basePrice": 18397, "lastLowPrice": 88888,
            "avg24hPrice": 102530.4, "low24hPrice": 0, "high24hPrice": null,
            "changeLast48hPercent": 11.85, "lastOfferCount": 38,
            "updated": "2026-12-19T08:28:04.000Z",
            "properties": {"propertiesType": "ItemPropertiesWeapon", "ergonomics": 48, "allowedAmmo": ["a", "b"]},
            "sellToTrader": [
              {"trader": "54cb50c76803fa8b248b4571", "price": 7358, "priceRUB": 7358, "currency": "RUB"},
              {"trader": "5935c25fb3acc3127c3d8cd9", "price": 54, "priceRUB": 6622, "currency": "USD"}
            ],
            "gridImageLink": "https://assets.tarkov.dev/x-grid-image.webp", "backgroundColor": "black",
            "wikiLink": "https://escapefromtarkov.fandom.com/wiki/Colt_M4A1_5.56x45_assault_rifle",
            "someFutureField": {"nested": [1, 2, 3]}
          },
          "bare": { "id": "bare" }
        },
        "fleaMarket": {"name": "FleaMarket", "enabled": true, "minPlayerLevel": 15,
                       "sellOfferFeeRate": 0.05, "sellRequirementFeeRate": 0.05, "reputationLevels": []},
        "itemCategories": {"x": {"name": "y"}}
      },
      "translations": ["$.data.items.*.name"]
    }"#;

    #[test]
    fn quests_and_hideout_keep_the_items_they_need() {
        let json = r#"{"data": {"tasks": {
            "q": {"id": "q", "normalizedName": "supplies", "wikiLink": "https://escapefromtarkov.fandom.com/wiki/Supplies",
                  "factionName": "Any", "minPlayerLevel": 5, "neededKeys": [{"map": "m", "keys": ["k"]}], "objectives": [
                {"id": "f", "type": "findItem", "count": 3, "items": ["a"], "foundInRaid": true},
                {"id": "g", "type": "giveItem", "count": 3, "items": ["a"], "foundInRaid": true, "optional": false},
                {"id": "x", "type": "giveItem", "count": 1, "items": ["b"], "optional": true},
                {"id": "w", "type": "buildWeapon", "count": 1, "item": "gun"},
                {"id": "m", "type": "mark", "count": 1, "items": [], "markerItem": "marker"},
                {"id": "s", "type": "shoot", "count": 5}]},
            "side": {"id": "side", "factionName": "BEAR"}}, "questItems": {}}}"#;
        let quests = serde_json::from_str::<QuestsFile>(json).unwrap().into_payload().quests;
        let q = quests.iter().find(|q| q.id == "q").unwrap();
        // "Find" and "hand over" are one need; the optional one is left out.
        let needs: Vec<_> = q.needs.iter().map(|n| (n.objective.as_deref(), n.items[0].as_str(), n.count, n.found_in_raid)).collect();
        assert_eq!(
            needs,
            [(Some("g"), "a", 3, true), (Some("w"), "gun", 1, false), (Some("m"), "marker", 1, false), (None, "k", 1, false)]
        );
        assert_eq!(q.needs.iter().map(|n| n.handed_over).collect::<Vec<_>>(), [true, false, false, false]);
        assert_eq!((q.wiki_page.as_deref(), q.faction.as_deref(), q.min_level), (Some("Supplies"), None, 5));
        assert_eq!(quests.iter().find(|q| q.id == "side").unwrap().faction.as_deref(), Some("BEAR"));

        let json = r#"{"data": {"s": {"id": "s", "name": "hideout_area_7_name", "normalizedName": "rest-space", "levels": [
            {"id": "s-1", "level": 1, "itemRequirements": [{"id": "s-1-0", "item": "a", "count": 2, "attributes": {"foundInRaid": true}}]},
            {"id": "s-2", "level": 2}]}}}"#;
        let levels = serde_json::from_str::<HideoutFile>(json).unwrap().into_payload().levels;
        assert_eq!((levels.len(), levels[0].station.as_str(), levels[0].needs[0].count), (2, "rest space", 2));
        assert!(levels[0].needs[0].found_in_raid);
    }

    #[test]
    fn parses_items_and_skips_unknown_fields() {
        let p = serde_json::from_str::<ItemsFile>(ITEMS).unwrap().into_payload();
        assert_eq!(p.items.len(), 2);
        let m4 = p.items.iter().find(|i| i.id.starts_with("5447")).unwrap();
        assert_eq!(m4.last_low_price, Some(88_888));
        assert_eq!(m4.avg24h_price, Some(102_530)); // rounded float
        assert_eq!(m4.low24h_price, None); // 0 → missing
        assert_eq!(m4.high24h_price, None);
        assert!(m4.flags.contains(ItemFlags::GUN));
        assert_eq!(m4.sell_to_trader.len(), 2);
        assert_eq!(m4.sell_to_trader[1].price_rub, 6_622);
        assert_eq!(m4.sell_to_trader[1].currency, "USD");
        assert_eq!(m4.updated, Some(1_797_668_884));
        assert_eq!(ts_core::wiki::url(m4), "https://escapefromtarkov.fandom.com/wiki/Colt_M4A1_5.56x45_assault_rifle");
        let mut unlisted = m4.clone();
        unlisted.wiki_page = None;
        assert_eq!(
            ts_core::wiki::url(&unlisted),
            "https://escapefromtarkov.fandom.com/wiki/Special:Search?query=colt+m4a1+556x45+assault+rifle"
        );
        let bare = p.items.iter().find(|i| i.id == "bare").unwrap();
        assert_eq!((bare.width, bare.height, bare.base_price), (1, 1, 0));
        assert!(p.flea.enabled);
        assert_eq!(p.flea.sell_offer_fee_rate, 0.05);
    }

    #[test]
    fn ammo_properties_are_read_and_a_bad_one_does_not_lose_the_prices() {
        let json = r#"{"data": {"items": {
            "a": {"id": "a", "lastLowPrice": 10, "properties": {"propertiesType": "ItemPropertiesAmmo", "caliber": "Caliber12g",
                  "ammoType": "buckshot", "projectileCount": 8, "damage": 39, "penetrationPower": 3, "armorDamage": 26,
                  "fragmentationChance": 0, "initialSpeed": 415},
                  "buyFromTrader": [{"trader": "t", "price": 9, "minTraderLevel": 3, "taskUnlock": "q"}, {"trader": "u", "minTraderLevel": 1, "taskUnlock": null}]},
            "pack": {"id": "pack", "types": ["ammoBox"], "containsItems": [{"item": "a", "count": 25, "attributes": {}}]},
            "rig": {"id": "rig", "types": ["rig"], "containsItems": [{"item": "a", "count": 1}], "buyFromTrader": [{"trader": "t"}]},
            "bad": {"id": "bad", "lastLowPrice": 20, "properties": {"propertiesType": "ItemPropertiesAmmo", "caliber": ["x"], "damage": "?"}},
            "gl": {"id": "gl", "properties": {"propertiesType": "ItemPropertiesAmmo", "caliber": "Caliber40x46", "ammoType": "grenade", "damage": 199}},
            "gun": {"id": "gun", "properties": {"propertiesType": "ItemPropertiesWeapon", "caliber": "Caliber12g", "damage": [1]}},
            "none": {"id": "none", "properties": null}
        }}}"#;
        let p = serde_json::from_str::<ItemsFile>(json).unwrap().into_payload();
        let item = |id: &str| p.items.iter().find(|i| i.id == id).unwrap();
        let a = item("a").ammo.as_ref().unwrap();
        assert_eq!((a.projectiles, a.damage, a.penetration, a.armor_damage, a.speed), (8, 39, 3, 26, 415));
        let offer =
            |t: &str, level, quest: Option<&str>| AmmoOffer { trader_id: t.into(), level, quest: quest.map(Into::into), quest_name: None };
        assert_eq!(a.offers, [offer("t", 3, Some("q")), offer("u", 1, None)]);
        assert_eq!(item("pack").pack_of.as_deref(), Some("a"));
        assert_eq!(item("rig").pack_of, None);
        assert_eq!(item("bad").last_low_price, Some(20));
        assert!(["bad", "gl", "gun", "none"].iter().all(|id| item(id).ammo.is_none()));
    }

    #[test]
    fn filters_translations() {
        let json = r#"{"data": {
            "a Name": "Fusil", "a ShortName": "F", "a Description": "long texte…",
            "t Nickname": "La Toubib", "Zone Plate": "x", "b Name": null, "c Name": ["weird"]
        }}"#;
        let p = serde_json::from_str::<NamesFile>(json).unwrap().into_payload();
        assert_eq!(p.names.len(), 3);
        assert_eq!(p.get("a", "Name"), Some("Fusil"));
        assert_eq!(p.get("a", "ShortName"), Some("F"));
        assert_eq!(p.get("t", "Nickname"), Some("La Toubib"));
        assert_eq!(p.get("a", "Description"), None);
    }

    #[test]
    fn parses_traders() {
        let json = r#"{"data": {"54cb": {"id": "54cb", "name": "54cb Nickname", "normalizedName": "prapor",
            "imageLink": "https://assets.tarkov.dev/54cb.webp", "levels": [{"level": 1}, {"level": 2, "payRate": 0.46, "requiredPlayerLevel": 7, "requiredReputation": 0.6}, {"level": 3, "payRate": 7}]}}, "translations": []}"#;
        let p = serde_json::from_str::<TradersFile>(json).unwrap().into_payload();
        assert_eq!(p.traders.len(), 1);
        assert_eq!(p.traders[0].normalized_name, "prapor");
        assert_eq!(p.traders[0].pay_rates, [ts_core::PayRate { level: 2, per_10k: 4600 }]);
        assert_eq!(p.traders[0].levels, [LoyaltyLevel { level: 2, player: 7, reputation: 60 }]);
    }
}
