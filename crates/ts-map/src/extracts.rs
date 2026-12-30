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
    /// Not open in every raid; how often is not known.
    Sometimes,
    /// A train arrives between these two moments (minutes since the start of the raid).
    Window(u32, u32),
    /// Level of a skill, named in English.
    Skill(String, u32),
    /// Something to turn on or to open first, not known here.
    Activate,
    /// There is a condition, and no source says which.
    Unclear,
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

/// Conditions as the game defines them, by the identifiers of the map and of
/// the extract. They come from TarkovTracker.org, with its agreement.
#[derive(Debug, Deserialize)]
pub struct Definitions {
    data: DefinitionsData,
}

#[derive(Debug, Deserialize)]
struct DefinitionsData {
    requirements: Requirements,
}

#[derive(Debug, Deserialize)]
struct Requirements {
    maps: HashMap<String, HashMap<String, Definition>>,
}

/// `rules` are for every mode. Without them, an extract is only there in the
/// modes that have their own.
#[derive(Debug, Deserialize)]
struct Definition {
    rules: Option<Vec<GameRule>>,
    pvp: Option<Vec<GameRule>>,
    seasonal: Option<Vec<GameRule>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameRule {
    #[serde(rename = "type")]
    kind: String,
    item: Option<String>,
    count: Option<u32>,
    count_pve: Option<u32>,
    #[serde(default)]
    vehicle: bool,
    percent: Option<u32>,
    percent_pve: Option<u32>,
    /// Seconds since the start of the raid.
    min: Option<u32>,
    max: Option<u32>,
    min_pve: Option<u32>,
    max_pve: Option<u32>,
    skill: Option<String>,
    level: Option<u32>,
    slot: Option<String>,
}

/// Reads the definitions of the game.
pub fn read_definitions(json: &[u8]) -> Result<Definitions, MapError> {
    Ok(serde_json::from_slice(json)?)
}

/// An extract, as the data names it.
pub struct Exit<'a> {
    pub map_id: &'a str,
    pub map: &'a str,
    pub id: &'a str,
    pub name: &'a str,
    /// Item to hand over, and how many.
    pub transfer: Option<(&'a str, u32)>,
    /// Is it there, going by the other extracts? Used when it is not defined.
    pub replaced: bool,
}

/// For whom the conditions are read.
pub struct Reader<'a> {
    pub table: &'a Table,
    pub definitions: Option<&'a Definitions>,
    /// Game mode, as tarkov.dev names it.
    pub mode: &'a str,
    /// Language of the interface.
    pub language: &'a str,
}

const CURRENCIES: [(&str, &str); 3] =
    [("5449016a4bdc2d6f028b456f", "₽"), ("569668774bdc2da2298b4568", "€"), ("5696686a4bdc2da3298b456a", "$")];

/// The map a variant comes from, whose exits it shares.
pub fn base_map(map: &str) -> &str {
    match map {
        "night-factory" => "factory",
        "ground-zero-21" => "ground-zero",
        "the-lab-dark" => "the-lab",
        other => other,
    }
}

/// What has to be handed over: money, or an item.
fn handed((id, count): (&str, u32), item_name: &dyn Fn(&str) -> Option<String>) -> Rule {
    match CURRENCIES.iter().find(|(c, _)| *c == id) {
        Some((_, currency)) => Rule::Pay { amount: count, currency },
        None => Rule::Give { item: item_name(id).unwrap_or_default(), count },
    }
}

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
    /// Conditions of an extract, and are they those the game defines? `None`
    /// when it is not in this mode.
    pub fn exit(&self, e: &Exit, item_name: &dyn Fn(&str) -> Option<String>) -> Option<(Vec<Rule>, bool)> {
        let defined = self.definitions.and_then(|d| d.data.requirements.maps.get(e.map_id)?.get(e.id));
        let Some(defined) = defined else {
            return (!e.replaced).then(|| (self.rules(e.map, e.name, e.transfer, item_name), false));
        };
        let own = if self.mode == "pvp-season" { &defined.seasonal } else { &defined.pvp };
        let rules = defined.rules.as_ref().or(own.as_ref())?;
        Some((self.merged(rules, self.rules(e.map, e.name, None, item_name), item_name), true))
    }

    /// The definitions of the game, with what only the table knows: which key,
    /// what to turn on, the flares.
    fn merged(&self, rules: &[GameRule], table: Vec<Rule>, item_name: &dyn Fn(&str) -> Option<String>) -> Vec<Rule> {
        let pve = self.mode == "pve";
        let pick = |all: Option<u32>, own: Option<u32>| if pve { own.or(all) } else { all };
        let mut out: Vec<Rule> = Vec::new();
        for r in rules {
            let item = r.item.as_deref();
            let count = pick(r.count, r.count_pve).unwrap_or(1);
            let between = || Some((pick(r.min, r.min_pve)? / 60, pick(r.max, r.max_pve)? / 60));
            let rule = match r.kind.as_str() {
                "transfer" => item.map(|id| handed((id, count), item_name)),
                "item" => item.map(|id| Rule::Carry(item_name(id).unwrap_or_default())),
                "coop" => Some(Rule::Coop),
                "chance" => match pick(r.percent, r.percent_pve) {
                    Some(100..) => continue,
                    Some(percent @ 1..) => Some(Rule::Chance(percent)),
                    _ => Some(Rule::Sometimes),
                },
                "timer" => between().map(|(from, _)| Rule::After(from)),
                "train" => between().map(|(from, to)| Rule::Window(from, to)),
                "skill" => r.skill.clone().zip(r.level).map(|(skill, level)| Rule::Skill(skill, level)),
                "empty" => match r.slot.as_deref() {
                    Some("Backpack") => Some(Rule::NoBackpack),
                    Some("ArmorVest") => Some(Rule::NoArmor),
                    _ => None,
                },
                "activation" => Some(Rule::Activate),
                _ => None,
            };
            out.push(rule.unwrap_or(Rule::Unclear));
            if r.vehicle {
                out.push(Rule::Vehicle);
            }
        }
        let varies = out.iter().any(|r| matches!(r, Rule::Sometimes | Rule::Chance(_) | Rule::Unclear));
        let (sometimes, activate) = (out.contains(&Rule::Sometimes), out.contains(&Rule::Activate));
        for rule in table {
            match &rule {
                Rule::Key(key) => out.retain(|r| *r != Rule::Carry(key.clone())),
                Rule::Flare | Rule::Step(_) => {}
                Rule::GreenFlares if varies => {}
                Rule::Chance(_) if sometimes => {}
                // What the thing to activate needs.
                Rule::Carry(_) if activate => {}
                _ => continue,
            }
            out.push(rule);
        }
        // What is said better by another one.
        let has = |out: &[Rule], f: fn(&Rule) -> bool| out.iter().any(f);
        if has(&out, |r| matches!(r, Rule::Step(_) | Rule::Key(_) | Rule::Flare)) {
            out.retain(|r| *r != Rule::Activate);
        }
        if has(&out, |r| matches!(r, Rule::GreenFlares | Rule::Chance(_))) {
            out.retain(|r| *r != Rule::Sometimes);
        }
        if has(&out, |r| *r != Rule::Unclear) {
            out.retain(|r| *r != Rule::Unclear);
        }
        let mut once: Vec<Rule> = Vec::new();
        for rule in out {
            if !once.contains(&rule) {
                once.push(rule);
            }
        }
        once
    }

    /// Conditions of the extract `name` of `map`; `transfer` is the item to
    /// hand over, and how many.
    pub fn rules(&self, map: &str, name: &str, transfer: Option<(&str, u32)>, item_name: &dyn Fn(&str) -> Option<String>) -> Vec<Rule> {
        let map = base_map(map);
        let handed = transfer.map(|t| handed(t, item_name));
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
        Reader { table, definitions: None, mode, language: "fr" }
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
    fn the_definitions_of_the_game_come_first() {
        let json = r#"{"data":{"requirements":{"sources":{},"maps":{"M":{
            "car":{"name":"x","pvp":[{"type":"transfer","item":"5449016a4bdc2d6f028b456f","count":20000,"countPve":5000,"vehicle":true},{"type":"chance","percent":50,"percentPve":100}]},
            "un":{"name":"x","seasonal":[{"type":"transfer","item":"569668774bdc2da2298b4568","count":150,"vehicle":true}]},
            "zb":{"name":"x","rules":[{"type":"item","item":"6aa2f6565d82e97ee9076820","count":1},{"type":"activation"},{"type":"unknown"},{"type":"chance","percent":0}]},
            "train":{"name":"x","rules":[{"type":"train","min":900,"max":1200},{"type":"timer","min":600,"max":605}]},
            "odd":{"name":"x","rules":[{"type":"empty","slot":"Headwear"}]},
            "swim":{"name":"x","rules":[{"type":"skill","skill":"Endurance","level":7},{"type":"empty","slot":"Backpack"},{"type":"activation"}]},
            "free":{"name":"x","rules":[]}}}}}}"#;
        let definitions = read_definitions(json.as_bytes()).unwrap();
        let of = |mode, id, name, replaced| {
            let reader = Reader { definitions: Some(&definitions), ..reader(built_in(), mode) };
            let exit = Exit { map_id: "M", map: "customs", id, name, transfer: Some(("note", 1)), replaced };
            reader.exit(&exit, &|_| Some("item".into())).map(|(rules, _)| rules)
        };
        assert_eq!(of("regular", "car", "x", true).unwrap(), [Rule::Pay { amount: 20000, currency: "₽" }, Rule::Vehicle, Rule::Chance(50)]);
        assert_eq!(of("pve", "car", "x", false).unwrap(), [Rule::Pay { amount: 5000, currency: "₽" }, Rule::Vehicle]);
        assert_eq!((of("pvp-season", "car", "x", false), of("regular", "un", "x", false)), (None, None), "not in this mode");
        assert!(of("pvp-season", "un", "x", false).is_some());
        let zb = of("regular", "zb", "ex_customs_pmc_zb1013", false).unwrap();
        assert!(matches!(&zb[..], [Rule::Sometimes, Rule::Key(k), Rule::Step(_)] if k == "item"), "the table names the key: {zb:?}");
        assert_eq!(of("regular", "train", "x", false).unwrap(), [Rule::Window(15, 20), Rule::After(10)]);
        assert_eq!(of("regular", "odd", "x", false).unwrap(), [Rule::Unclear]);
        assert_eq!(of("regular", "swim", "x", false).unwrap(), [Rule::Skill("Endurance".into(), 7), Rule::NoBackpack, Rule::Activate]);
        assert_eq!(of("regular", "free", "x", false).unwrap(), []);
        // Not defined: what is handed over and the table, as before.
        assert_eq!(of("regular", "new", "x", false).unwrap(), [Rule::Give { item: "item".into(), count: 1 }]);
        assert_eq!(of("regular", "new", "x", true), None);
        assert!(read_definitions(b"{}").is_err());
    }

    #[test]
    fn the_table_completes_the_definitions_without_contradicting_them() {
        let read = |rules: &str| {
            let json = format!(r#"{{"data":{{"requirements":{{"maps":{{"M":{{"e":{{"rules":{rules}}}}}}}}}}}}}"#);
            read_definitions(json.as_bytes()).unwrap()
        };
        let of = |map, name, rules: &str| {
            let definitions = read(rules);
            let reader = Reader { definitions: Some(&definitions), ..reader(built_in(), "regular") };
            let exit = Exit { map_id: "M", map, id: "e", name, transfer: None, replaced: false };
            reader.exit(&exit, &|_| Some("card".into())).unwrap().0
        };
        let safe = of("interchange", "ex_interchange_pmc_saferoom", r#"[{"type":"activation"}]"#);
        assert!(matches!(&safe[..], [Rule::Carry(c), Rule::Step(_)] if c == "card"), "the card to swipe is named: {safe:?}");
        assert_eq!(of("woods", "ZB-016", r#"[{"type":"timer","min":600,"max":605}]"#), [Rule::After(10)], "a set time, not flares");
        assert!(of("woods", "ZB-016", r#"[{"type":"chance","percent":66}]"#).contains(&Rule::GreenFlares));
        let ccp = of("shoreline", "CCP Temporary", r#"[{"type":"chance","percent":0}]"#);
        assert!(ccp.contains(&Rule::Chance(50)) && !ccp.contains(&Rule::Sometimes), "{ccp:?}");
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
