//! Format brut de json.tarkov.dev et conversion vers le modèle.
//!
//! Seuls les champs utiles sont déclarés : serde saute tout le reste en flux
//! (propriétés d'armes, descriptions…), sans jamais construire d'arbre JSON
//! complet en mémoire.

use crate::resource::{ItemsPayload, NamesPayload, TradersPayload};
use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use ts_core::{FleaMarket, Item, ItemFlags, Trader, TraderOffer};

// ---------- Objets ----------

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
        Item {
            flags: ItemFlags::from_api_types(self.types.iter().map(String::as_str)),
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
            id: self.id,
        }
    }
}

// ---------- Marchands ----------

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
                    id: t.id,
                })
                .collect(),
        }
    }
}

// ---------- Traductions ----------

#[derive(Deserialize)]
pub(crate) struct NamesFile {
    data: FilteredNames,
}

impl NamesFile {
    pub(crate) fn into_payload(self) -> NamesPayload {
        NamesPayload { names: self.data.0 }
    }
}

/// Suffixes des clés de traduction conservées.
const KEPT_SUFFIXES: [&str; 3] = [" Name", " ShortName", " Nickname"];

/// Ne garde que les traductions utiles (les descriptions, majoritaires en
/// volume, sont sautées sans être allouées).
struct FilteredNames(HashMap<String, String>);

impl<'de> Deserialize<'de> for FilteredNames {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = FilteredNames;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("un objet de traductions")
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

// ---------- Utilitaires serde ----------

/// Désérialise un objet `{ "<id>": T, … }` en `Vec<T>` (clés ignorées).
struct MapValues<T>(Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for MapValues<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = MapValues<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("un objet indexé par identifiant")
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

/// Entier positif tolérant : accepte entier, flottant ou `null`.
fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("un nombre ou null")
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
    fn parses_items_and_skips_unknown_fields() {
        let p = serde_json::from_str::<ItemsFile>(ITEMS).unwrap().into_payload();
        assert_eq!(p.items.len(), 2);
        let m4 = p.items.iter().find(|i| i.id.starts_with("5447")).unwrap();
        assert_eq!(m4.last_low_price, Some(88_888));
        assert_eq!(m4.avg24h_price, Some(102_530)); // flottant arrondi
        assert_eq!(m4.low24h_price, None); // 0 → absent
        assert_eq!(m4.high24h_price, None);
        assert!(m4.flags.contains(ItemFlags::GUN));
        assert_eq!(m4.sell_to_trader.len(), 2);
        assert_eq!(m4.sell_to_trader[1].price_rub, 6_622);
        assert_eq!(m4.sell_to_trader[1].currency, "USD");
        assert_eq!(m4.updated, Some(1_797_668_884));
        let bare = p.items.iter().find(|i| i.id == "bare").unwrap();
        assert_eq!((bare.width, bare.height, bare.base_price), (1, 1, 0));
        assert!(p.flea.enabled);
        assert_eq!(p.flea.sell_offer_fee_rate, 0.05);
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
            "imageLink": "https://assets.tarkov.dev/54cb.webp", "levels": [{"level": 1}]}}, "translations": []}"#;
        let p = serde_json::from_str::<TradersFile>(json).unwrap().into_payload();
        assert_eq!(p.traders.len(), 1);
        assert_eq!(p.traders[0].normalized_name, "prapor");
    }
}
