//! What it takes to leave by an extract.
//!
//! What has to be handed over comes with the data of tarkov.dev, for each game
//! mode. The rest is not in it: `data/extracts.json` states it. The file is
//! built in, and the application downloads the one of the repository, so that a
//! condition can be corrected without a new version. An extract that is not
//! listed has no *known* condition, which is not the same as none.

use crate::MapError;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

const DATA: &str = include_str!("../data/extracts.json");
/// Format of the file this version reads.
const VERSION: u32 = 1;
/// Longest text taken from the file.
const MAX_TEXT: usize = 240;

/// One condition. Items are named in the language of the game.
#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    Pay {
        amount: u32,
        currency: &'static str,
    },
    Give {
        item: String,
        count: u32,
    },
    /// To have on oneself.
    Carry(String),
    Key(String),
    /// A PMC and a Scav leave together.
    Coop,
    /// A green flare has to be shot from there.
    Flare,
    /// Not open in every raid: green flares burn there when it is.
    GreenFlares,
    NoBackpack,
    NoArmor,
    /// Leaves once, with four players at most.
    Vehicle,
    /// Arrives between these two readings of the raid timer (minutes left).
    Train(u32, u32),
    /// Opens after so many minutes.
    After(u32),
    /// Open in so many raids out of a hundred.
    Chance(u32),
    /// Something to do first, in the words of the file.
    Step(String),
    /// Written for a later version: said rather than left out.
    Unknown,
}

#[derive(Debug, Deserialize)]
struct RawRule {
    #[serde(rename = "type")]
    kind: String,
    item: Option<String>,
    from: Option<u32>,
    to: Option<u32>,
    minutes: Option<u32>,
    percent: Option<u32>,
    /// By language.
    #[serde(default)]
    text: HashMap<String, String>,
    /// Game modes, as tarkov.dev names them. `None`: all.
    modes: Option<Vec<String>>,
}

/// Conditions of the extracts of every map.
#[derive(Debug, Deserialize)]
pub struct Table {
    version: u32,
    /// `2026-12-29`: sorts as a text.
    updated: String,
    /// Are the restrictions of the current season in the file?
    #[serde(default)]
    pub season_complete: bool,
    maps: HashMap<String, HashMap<String, Vec<RawRule>>>,
}

/// For whom the conditions are read.
pub struct Reader<'a> {
    pub table: &'a Table,
    /// Game mode, as tarkov.dev names it.
    pub mode: &'a str,
    /// Language of the interface.
    pub language: &'a str,
}

const CURRENCIES: [(&str, &str); 3] =
    [("5449016a4bdc2d6f028b456f", "₽"), ("569668774bdc2da2298b4568", "€"), ("5696686a4bdc2da3298b456a", "$")];

/// Reads a downloaded file.
pub fn read(json: &[u8]) -> Result<Table, MapError> {
    Ok(serde_json::from_slice(json)?)
}

/// The built-in file.
pub fn built_in() -> &'static Table {
    static TABLE: LazyLock<Table> = LazyLock::new(|| read(DATA.as_bytes()).expect("built-in extracts, checked by a test"));
    &TABLE
}

/// The downloaded file, unless the built-in one is newer or this version
/// cannot read its format.
pub fn newest(downloaded: Option<&Table>) -> &Table {
    let known = built_in();
    downloaded.filter(|d| d.version == VERSION && d.updated >= known.updated).unwrap_or(known)
}

impl Reader<'_> {
    /// Conditions of the extract `name` of `map`; `transfer` is the item to
    /// hand over, and how many.
    pub fn rules(&self, map: &str, name: &str, transfer: Option<(&str, u32)>, item_name: &dyn Fn(&str) -> Option<String>) -> Vec<Rule> {
        // The variants share the exits of the map they come from.
        let map = match map {
            "night-factory" => "factory",
            "ground-zero-21" => "ground-zero",
            "the-lab-dark" => "the-lab",
            other => other,
        };
        let handed = transfer.map(|(id, count)| match CURRENCIES.iter().find(|(c, _)| *c == id) {
            Some((_, currency)) => Rule::Pay { amount: count, currency },
            None => Rule::Give { item: item_name(id).unwrap_or_default(), count },
        });
        let known = self.table.maps.get(map).and_then(|m| m.get(name)).into_iter().flatten();
        let known = known.filter(|r| r.modes.as_ref().is_none_or(|m| m.iter().any(|m| m == self.mode)));
        handed.into_iter().chain(known.map(|r| self.rule(r, item_name).unwrap_or(Rule::Unknown))).collect()
    }

    fn rule(&self, r: &RawRule, item_name: &dyn Fn(&str) -> Option<String>) -> Option<Rule> {
        let item = || r.item.as_deref().map(|id| item_name(id).unwrap_or_default());
        Some(match r.kind.as_str() {
            "carry" => Rule::Carry(item()?),
            "key" => Rule::Key(item()?),
            "coop" => Rule::Coop,
            "flare" => Rule::Flare,
            "green_flares" => Rule::GreenFlares,
            "no_backpack" => Rule::NoBackpack,
            "no_armor" => Rule::NoArmor,
            "vehicle" => Rule::Vehicle,
            "train" => Rule::Train(r.from?, r.to?),
            "after" => Rule::After(r.minutes?),
            "chance" => Rule::Chance(r.percent.filter(|p| *p <= 100)?),
            "step" => Rule::Step(r.text.get(self.language).or_else(|| r.text.get("en"))?.chars().take(MAX_TEXT).collect()),
            _ => return None,
        })
    }
}

/// Is the extract `name` closed in this game mode? A car leaves either for the
/// usual driver or for the UN (`…_UN`): the one that asks for nothing while
/// the other has a price is not there. `price` tells whether an extract of the
/// map has one, `None` when it does not exist.
pub fn replaced(name: &str, price: impl Fn(&str) -> Option<bool>) -> bool {
    let twin = name.strip_suffix("_UN").map_or_else(|| format!("{name}_UN"), str::to_owned);
    price(name) == Some(false) && price(&twin) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader<'a>(table: &'a Table, mode: &'a str) -> Reader<'a> {
        Reader { table, mode, language: "fr" }
    }

    #[test]
    fn what_to_hand_over_comes_first_then_the_table() {
        let name = |id: &str| (id == "6aa2f6565d82e97ee9076820").then(|| "ZB-1013 key".to_owned());
        let of = |mode, map, extract, transfer| reader(built_in(), mode).rules(map, extract, transfer, &name);
        let zb = of("regular", "customs", "ex_customs_pmc_zb1013", None);
        assert_eq!(zb[0], Rule::Key("ZB-1013 key".into()));
        assert!(matches!(&zb[1], Rule::Step(text) if text.starts_with("Abaisser")), "{zb:?}");
        let euros = Some(("569668774bdc2da2298b4568", 150));
        assert_eq!(of("pvp-season", "customs", "ex_customs_pmc_auto_UN", euros), [Rule::Pay { amount: 150, currency: "€" }, Rule::Vehicle]);
        assert_eq!(of("pve", "factory", "x", Some(("note", 1))), [Rule::Give { item: String::new(), count: 1 }]);
        assert_eq!(of("pve", "night-factory", "Cellars", None).len(), 1, "same exits at night");
        assert_eq!(of("regular", "shoreline", "Pier Boat", None), [Rule::GreenFlares, Rule::Chance(50)]);
        assert_eq!(of("pvp-season", "shoreline", "Pier Boat", None), [Rule::GreenFlares], "not known for the season");
        assert!(of("regular", "customs", "ex_customs_pmc_zb1011", None).is_empty());
    }

    #[test]
    fn the_built_in_file_is_sound() {
        let table = built_in();
        assert_eq!(table.version, VERSION);
        for (map, extracts) in &table.maps {
            assert!(crate::meta::by_key(map).is_some(), "{map}");
            for (name, rules) in extracts {
                for r in rules {
                    assert!(reader(table, "regular").rule(r, &|_| None).is_some(), "{map} {name}: {r:?}");
                    assert!(r.modes.iter().flatten().all(|m| ["regular", "pve", "pvp-season"].contains(&m.as_str())));
                    assert!(r.kind != "step" || ["en", "fr"].iter().all(|l| r.text.contains_key(*l)), "{map} {name}");
                }
            }
        }
    }

    #[test]
    fn a_downloaded_file_is_used_when_it_is_newer_and_readable() {
        let file = |version: u32, updated: &str| {
            let json = format!(
                r#"{{"version":{version},"updated":"{updated}","new":1,"maps":{{"customs":{{"x":[{{"type":"coop"}},{{"type":"swim"}},{{"type":"key"}}]}}}}}}"#
            );
            read(json.as_bytes()).unwrap()
        };
        let newer = file(1, "2999-01-01");
        let rules = reader(newest(Some(&newer)), "pve").rules("customs", "x", None, &|_| None);
        assert_eq!(rules, [Rule::Coop, Rule::Unknown, Rule::Unknown], "what cannot be read is said");
        for other in [file(1, "2020-01-01"), file(2, "2999-01-01")] {
            assert!(std::ptr::eq(newest(Some(&other)), built_in()));
        }
        assert!(std::ptr::eq(newest(None), built_in()));
        assert!(read(b"<html>").is_err());
    }

    #[test]
    fn a_car_belongs_to_one_side_per_mode() {
        let season = |n: &str| match n {
            "car" => Some(false),
            "car_UN" => Some(true),
            "gate" => Some(false),
            _ => None,
        };
        assert!(replaced("car", season) && !replaced("car_UN", season) && !replaced("gate", season));
        let usual = |n: &str| ["car", "car_UN"].contains(&n).then_some(n == "car");
        assert!(!replaced("car", usual) && replaced("car_UN", usual));
        let unknown = |n: &str| ["car", "car_UN"].contains(&n).then_some(false);
        assert!(!replaced("car", unknown) && !replaced("car_UN", unknown), "no price known: both stay");
    }
}
