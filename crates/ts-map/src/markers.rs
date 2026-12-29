//! What a map shows besides its image, sorted into layers.
//!
//! The data is the one of tarkov.dev: `maps` and `tasks`, with their
//! translation files.

use crate::extracts::{self, Reader, Rule};
use crate::{MapError, Vec3};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use ts_core::Progress;

/// A layer the player can turn on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Layer {
    ExtractPmc,
    ExtractScav,
    Transit,
    Quest,
    SpawnPmc,
    SpawnScav,
    Boss,
    Lock,
    Switch,
    Hazard,
    Gun,
    Btr,
    Container,
}

impl Layer {
    pub const ALL: [Layer; 13] = [
        Layer::ExtractPmc,
        Layer::ExtractScav,
        Layer::Transit,
        Layer::Quest,
        Layer::SpawnPmc,
        Layer::SpawnScav,
        Layer::Boss,
        Layer::Lock,
        Layer::Switch,
        Layer::Hazard,
        Layer::Gun,
        Layer::Btr,
        Layer::Container,
    ];

    /// Name in the settings file, and key of the interface text.
    pub const fn id(self) -> &'static str {
        match self {
            Layer::ExtractPmc => "extract_pmc",
            Layer::ExtractScav => "extract_scav",
            Layer::Transit => "transit",
            Layer::Quest => "quest",
            Layer::SpawnPmc => "spawn_pmc",
            Layer::SpawnScav => "spawn_scav",
            Layer::Boss => "boss",
            Layer::Lock => "lock",
            Layer::Switch => "switch",
            Layer::Hazard => "hazard",
            Layer::Gun => "gun",
            Layer::Btr => "btr",
            Layer::Container => "container",
        }
    }

    pub fn from_id(id: &str) -> Option<Layer> {
        Layer::ALL.into_iter().find(|l| l.id() == id)
    }
}

/// Area of a marker.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Shape {
    #[default]
    Point,
    /// Corners on the ground.
    Area(Vec<Vec3>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub layer: Layer,
    pub position: Vec3,
    pub shape: Shape,
    /// Empty when the layer says it all (spawns).
    pub name: String,
    /// Second line: objective of a quest, chances of a boss.
    pub detail: String,
    /// Conditions of an extract.
    pub rules: Vec<Rule>,
    /// Quest of an objective.
    pub quest: Option<String>,
}

impl Marker {
    fn new(layer: Layer, position: Vec3, name: impl Into<String>) -> Self {
        Marker { layer, position, shape: Shape::Point, name: name.into(), detail: String::new(), rules: Vec::new(), quest: None }
    }
}

/// Texts by key, from the translation files of the data.
pub type Names = HashMap<String, String>;

/// Reads a translation file (`maps_fr`, `tasks_fr`).
pub fn read_names(json: &[u8]) -> Result<Names, MapError> {
    #[derive(Deserialize)]
    struct File {
        data: Names,
    }
    Ok(serde_json::from_slice::<File>(json)?.data)
}

/// One map of the data.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapData {
    /// Identifier, used by the quests.
    pub id: String,
    /// Name in the language of the texts.
    pub name: String,
    pub markers: Vec<Marker>,
    /// Name of every map, by key.
    pub all_names: HashMap<String, String>,
}

#[derive(Deserialize)]
struct MapsFile {
    data: MapsData,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MapsData {
    maps: HashMap<String, RawMap>,
    #[serde(default)]
    mobs: HashMap<String, RawNamed>,
    #[serde(default)]
    loot_containers: HashMap<String, RawNamed>,
    #[serde(default)]
    stationary_weapons: HashMap<String, RawNamed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNamed {
    name: String,
    #[serde(default)]
    normalized_name: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawMap {
    id: String,
    name: String,
    normalized_name: String,
    spawns: Vec<RawSpawn>,
    extracts: Vec<RawPlace>,
    transits: Vec<RawPlace>,
    locks: Vec<RawPlace>,
    switches: Vec<RawPlace>,
    hazards: Vec<RawPlace>,
    stationary_weapons: Vec<RawPlace>,
    loot_containers: Vec<RawPlace>,
    bosses: Vec<RawBoss>,
    btr_stops: Vec<RawStop>,
}

#[derive(Deserialize)]
struct RawSpawn {
    position: Vec3,
    #[serde(default)]
    sides: Vec<String>,
    #[serde(default)]
    categories: Vec<String>,
}

/// Any object of a map with a place and maybe a name.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawPlace {
    position: Option<Vec3>,
    outline: Option<Vec<Vec3>>,
    name: Option<String>,
    description: Option<String>,
    faction: Option<String>,
    key: Option<String>,
    loot_container: Option<String>,
    stationary_weapon: Option<String>,
    transfer_item: Option<RawTransfer>,
}

#[derive(Deserialize)]
struct RawTransfer {
    item: String,
    #[serde(default)]
    count: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBoss {
    mob: String,
    #[serde(default)]
    spawn_chance: f32,
    #[serde(default)]
    spawn_locations: Vec<RawBossPlace>,
}

#[derive(Deserialize)]
struct RawBossPlace {
    #[serde(default)]
    chance: f32,
    #[serde(default)]
    positions: Vec<Vec3>,
}

#[derive(Deserialize)]
struct RawStop {
    #[serde(default)]
    name: String,
    x: f32,
    y: f32,
    z: f32,
}

/// Reads the map `key` in the `maps` file. `item_name` names the keys of the
/// doors, `exits` gives the conditions of the extracts.
pub fn read_map(
    json: &[u8],
    key: &str,
    names: &Names,
    exits: &Reader,
    item_name: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<MapData>, MapError> {
    let data = serde_json::from_slice::<MapsFile>(json)?.data;
    let text = |k: &str| names.get(k).cloned().unwrap_or_else(|| k.to_owned());
    let all_names = data.maps.values().map(|m| (m.normalized_name.clone(), text(&m.name))).collect();
    let Some(map) = data.maps.into_values().find(|m| m.normalized_name == key) else { return Ok(None) };
    let named = |all: &HashMap<String, RawNamed>, id: Option<&str>| {
        id.and_then(|id| all.get(id))
            .map_or_else(String::new, |n| names.get(&n.name).cloned().unwrap_or_else(|| n.normalized_name.replace('-', " ")))
    };
    let mut markers = Vec::new();
    let mut add = |layer, place: RawPlace, name: String, rules: Vec<Rule>| {
        let Some(position) = place.position.filter(Vec3::is_finite) else { return };
        let area = place.outline.filter(|o| o.len() >= 3 && o.iter().all(Vec3::is_finite));
        markers.push(Marker { shape: area.map_or(Shape::Point, Shape::Area), rules, ..Marker::new(layer, position, name) });
    };
    let prices: HashMap<String, bool> = map.extracts.iter().filter_map(|e| Some((e.name.clone()?, e.transfer_item.is_some()))).collect();
    for e in map.extracts {
        let id = e.name.clone().unwrap_or_default();
        if extracts::replaced(&id, |n| prices.get(n).copied()) {
            continue;
        }
        let name = text(&id);
        let transfer = e.transfer_item.as_ref().map(|t| (t.item.as_str(), t.count.clamp(1.0, 1e9) as u32));
        let rules = exits.rules(&map.normalized_name, &id, transfer, item_name);
        // Shared by both sides: shown with the PMC ones and the scav ones.
        let (pmc, scav) = match e.faction.as_deref() {
            Some("scav") => (false, true),
            Some("pmc") => (true, false),
            _ => (true, true),
        };
        if pmc && scav {
            let copy = RawPlace { position: e.position, outline: e.outline.clone(), ..RawPlace::default() };
            add(Layer::ExtractScav, copy, name.clone(), rules.clone());
        }
        add(if pmc { Layer::ExtractPmc } else { Layer::ExtractScav }, e, name, rules);
    }
    for t in map.transits {
        let name = text(t.description.as_deref().unwrap_or_default());
        add(Layer::Transit, t, name, Vec::new());
    }
    for l in map.locks {
        let name = l.key.as_deref().and_then(item_name).unwrap_or_default();
        add(Layer::Lock, l, name, Vec::new());
    }
    for s in map.switches {
        // Without a translation, the name is a technical one.
        let name = s.name.as_deref().and_then(|n| names.get(n)).cloned().unwrap_or_default();
        add(Layer::Switch, s, name, Vec::new());
    }
    for h in map.hazards {
        let name = text(h.name.as_deref().unwrap_or_default());
        add(Layer::Hazard, h, name, Vec::new());
    }
    for g in map.stationary_weapons {
        let name = named(&data.stationary_weapons, g.stationary_weapon.as_deref());
        add(Layer::Gun, g, name, Vec::new());
    }
    for c in map.loot_containers {
        let name = named(&data.loot_containers, c.loot_container.as_deref());
        add(Layer::Container, c, name, Vec::new());
    }
    for s in map.btr_stops {
        markers.push(Marker::new(Layer::Btr, Vec3::new(s.x, s.y, s.z), text(&s.name)));
    }
    for s in map.spawns.into_iter().filter(|s| s.position.is_finite() && s.categories.iter().any(|c| c == "player")) {
        let scav = s.sides.iter().any(|s| s == "scav");
        markers.push(Marker::new(if scav { Layer::SpawnScav } else { Layer::SpawnPmc }, s.position, ""));
    }
    markers.extend(bosses(map.bosses, |mob| named(&data.mobs, Some(mob))));
    let name = names.get(&map.name).cloned().unwrap_or_else(|| map.normalized_name.replace('-', " "));
    Ok(Some(MapData { id: map.id, name, markers, all_names }))
}

/// One marker per place and boss, at the middle of the points where it can
/// appear. The same boss listed twice at one place keeps its best chance.
fn bosses(raw: Vec<RawBoss>, name: impl Fn(&str) -> String) -> Vec<Marker> {
    let mut found: BTreeMap<(String, [i32; 2]), (Vec3, f32)> = BTreeMap::new();
    for boss in raw {
        let name = name(&boss.mob);
        for place in boss.spawn_locations {
            let points: Vec<Vec3> = place.positions.into_iter().filter(Vec3::is_finite).collect();
            let Some(center) = middle(&points) else { continue };
            let chance = (boss.spawn_chance * place.chance).clamp(0.0, 1.0);
            let slot = found.entry((name.clone(), [center.x as i32, center.z as i32])).or_insert((center, 0.0));
            slot.1 = slot.1.max(chance);
        }
    }
    found
        .into_iter()
        .map(|((name, _), (at, chance))| Marker { detail: format!("{:.0} %", chance * 100.0), ..Marker::new(Layer::Boss, at, name) })
        .collect()
}

/// The point closest to the center: the center itself can be in a wall.
fn middle(points: &[Vec3]) -> Option<Vec3> {
    let n = points.len() as f32;
    let (x, z) = points.iter().fold((0.0, 0.0), |(x, z), p| (x + p.x / n, z + p.z / n));
    let far = |p: &Vec3| (p.x - x).powi(2) + (p.z - z).powi(2);
    points.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b)))
}

#[derive(Deserialize)]
struct TasksFile {
    data: TasksData,
}

#[derive(Deserialize)]
struct TasksData {
    tasks: HashMap<String, RawTask>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTask {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    faction_name: Option<String>,
    #[serde(default)]
    task_requirements: Vec<RawRequirement>,
    #[serde(default)]
    objectives: Vec<RawObjective>,
}

#[derive(Deserialize)]
struct RawRequirement {
    task: String,
    #[serde(default)]
    status: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawObjective {
    id: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    zones: Option<Vec<RawZone>>,
    #[serde(default)]
    possible_locations: Option<Vec<RawLocation>>,
}

#[derive(Deserialize)]
struct RawZone {
    map: Option<String>,
    position: Option<Vec3>,
    #[serde(default)]
    outline: Option<Vec<Vec3>>,
}

#[derive(Deserialize)]
struct RawLocation {
    map: Option<String>,
    #[serde(default)]
    positions: Vec<Vec3>,
}

/// Objectives left on the map `map_id`, for the quests the player can do now:
/// the ones before are done, this one is not.
pub fn read_quests(json: &[u8], map_id: &str, names: &Names, progress: &Progress) -> Result<Vec<Marker>, MapError> {
    let tasks = serde_json::from_slice::<TasksFile>(json)?.data.tasks;
    let done = |id: &str| progress.quests.contains(id);
    let mut markers = Vec::new();
    for task in tasks.values() {
        let ready = task.task_requirements.iter().all(|r| {
            // "active": started, which the tracker does not tell; the quest
            // before it being possible is close enough.
            done(&r.task)
                || r.status.iter().any(|s| s == "active")
                || r.status.iter().any(|s| s == "failed") && progress.closed_quests.contains(&r.task)
        });
        let other_side = match (task.faction_name.as_deref(), progress.faction.as_deref()) {
            (Some(quest), Some(player)) => !quest.eq_ignore_ascii_case("any") && !quest.eq_ignore_ascii_case(player),
            _ => false,
        };
        if !ready || other_side || done(&task.id) || progress.closed_quests.contains(&task.id) {
            continue;
        }
        let name = names.get(&task.name).cloned().unwrap_or_default();
        for o in task.objectives.iter().filter(|o| !progress.objectives.done.contains(&o.id)) {
            let detail = names.get(&o.description).cloned().unwrap_or_default();
            let mut add = |position: Vec3, shape| {
                if position.is_finite() {
                    markers.push(Marker {
                        shape,
                        detail: detail.clone(),
                        quest: Some(task.id.clone()),
                        ..Marker::new(Layer::Quest, position, name.clone())
                    });
                }
            };
            for z in o.zones.iter().flatten().filter(|z| z.map.as_deref() == Some(map_id)) {
                let area = z.outline.clone().filter(|o| o.len() >= 3 && o.iter().all(Vec3::is_finite));
                if let Some(at) = z.position {
                    add(at, area.map_or(Shape::Point, Shape::Area));
                }
            }
            for l in o.possible_locations.iter().flatten().filter(|l| l.map.as_deref() == Some(map_id)) {
                // Points of a few centimeters around the same object: one is
                // enough.
                let mut kept: Vec<Vec3> = Vec::new();
                for p in &l.positions {
                    if kept.iter().all(|k| (k.x - p.x).hypot(k.z - p.z) > 3.0) {
                        kept.push(*p);
                        add(*p, Shape::Point);
                    }
                }
            }
        }
    }
    // The file has no order of its own: the same one at each opening.
    markers.sort_by(|a, b| a.name.cmp(&b.name).then(a.position.x.total_cmp(&b.position.x)));
    Ok(markers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = r#"{"data":{"maps":{"M1":{"id":"M1","name":"M1 Name","normalizedName":"customs",
      "spawns":[{"position":{"x":1,"y":0,"z":1},"sides":["pmc"],"categories":["player"]},
                {"position":{"x":2,"y":0,"z":1},"sides":["scav"],"categories":["player","bot"]},
                {"position":{"x":3,"y":0,"z":1},"sides":["scav"],"categories":["bot"]}],
      "extracts":[{"id":"e","name":"ex_a","faction":"pmc","position":{"x":1,"y":2,"z":3},"outline":[{"x":0,"y":0,"z":0},{"x":1,"y":0,"z":0},{"x":1,"y":0,"z":1}]},
                  {"id":"f","name":"Old Gate","faction":"shared","position":{"x":1,"y":2,"z":3}},
                  {"id":"g","name":"nowhere","faction":"scav","position":null},
                  {"id":"h","name":"car","faction":"pmc","position":{"x":1,"y":2,"z":3}},
                  {"id":"i","name":"car_UN","faction":"pmc","position":{"x":1,"y":2,"z":3},"transferItem":{"item":"569668774bdc2da2298b4568","count":150}}],
      "locks":[{"key":"K","position":{"x":1,"y":2,"z":3}}],
      "bosses":[{"mob":"b","spawnChance":0.6,"spawnLocations":[{"chance":0.5,"positions":[{"x":0,"y":0,"z":0},{"x":10,"y":0,"z":0},{"x":6,"y":0,"z":0}]}]},
                {"mob":"b","spawnChance":0.2,"spawnLocations":[{"chance":1,"positions":[{"x":6,"y":0,"z":0}]}]}],
      "btrStops":[{"name":"s","x":1,"y":2,"z":3}], "newField":[1]}},
      "mobs":{"b":{"name":"bossBully","normalizedName":"reshala"}}}}"#;

    fn exits() -> Reader<'static> {
        Reader { table: extracts::built_in(), mode: "regular", language: "en" }
    }

    fn names(pairs: &[(&str, &str)]) -> Names {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_map_is_sorted_into_layers() {
        let names = names(&[("M1 Name", "Douanes"), ("ex_a", "Carrefour")]);
        let map = read_map(MAPS.as_bytes(), "customs", &names, &exits(), &|id| (id == "K").then(|| "Dorm key".into())).unwrap().unwrap();
        assert_eq!((map.id.as_str(), map.name.as_str()), ("M1", "Douanes"));
        let of = |l: Layer| map.markers.iter().filter(|m| m.layer == l).collect::<Vec<_>>();
        let pmc: Vec<_> = of(Layer::ExtractPmc).iter().map(|m| m.name.as_str()).collect();
        assert_eq!(pmc, ["Carrefour", "Old Gate", "car_UN"], "the car nobody drives in this mode is left out");
        assert_eq!(of(Layer::ExtractPmc)[2].rules, [Rule::Pay { amount: 150, currency: "€" }]);
        assert!(matches!(of(Layer::ExtractPmc)[0].shape, Shape::Area(_)));
        assert_eq!(of(Layer::ExtractScav).len(), 1, "the shared one; the one without a place is left out");
        assert_eq!(of(Layer::Lock)[0].name, "Dorm key");
        assert_eq!((of(Layer::SpawnPmc).len(), of(Layer::SpawnScav).len()), (1, 1), "places of bots left out");
        let boss = of(Layer::Boss);
        assert_eq!((boss.len(), boss[0].name.as_str(), boss[0].detail.as_str()), (1, "reshala", "30 %"));
        assert_eq!(boss[0].position.x, 6.0, "a real point, near the middle");
        assert!(read_map(MAPS.as_bytes(), "woods", &names, &exits(), &|_| None).unwrap().is_none());
        assert!(read_map(b"<html>", "woods", &names, &exits(), &|_| None).is_err());
    }

    const TASKS: &str = r#"{"data":{"tasks":{
      "T1":{"id":"T1","name":"T1 name","factionName":"Any","taskRequirements":[],"objectives":[
        {"id":"O1","description":"O1","type":"visit","zones":[{"map":"M1","position":{"x":1,"y":2,"z":3}},{"map":"M2","position":{"x":9,"y":2,"z":3}}]},
        {"id":"O2","description":"O2","type":"findQuestItem","possibleLocations":[{"map":"M1","positions":[{"x":5,"y":2,"z":3},{"x":5.2,"y":2,"z":3},{"x":50,"y":2,"z":3}]}]}]},
      "T2":{"id":"T2","name":"T2 name","factionName":"BEAR","taskRequirements":[{"task":"T1","status":["complete"]}],"objectives":[
        {"id":"O3","description":"O3","type":"mark","zones":[{"map":"M1","position":{"x":7,"y":2,"z":3}}]}]}}}}"#;

    #[test]
    fn only_the_quests_that_can_be_done_now_are_shown() {
        let names = names(&[("T1 name", "First"), ("T2 name", "Second"), ("O1", "Go there")]);
        let shown = |p: &Progress| -> Vec<(String, f32)> {
            read_quests(TASKS.as_bytes(), "M1", &names, p).unwrap().into_iter().map(|m| (m.name, m.position.x)).collect()
        };
        let mut p = Progress::default();
        let first = |x: f32| ("First".to_owned(), x);
        assert_eq!(shown(&p), [first(1.0), first(5.0), first(50.0)]);
        p.objectives.done.insert("O2".into());
        assert_eq!(shown(&p), [first(1.0)], "objective done");
        p.quests.insert("T1".into());
        assert_eq!(shown(&p), [("Second".to_owned(), 7.0)], "the next quest opens");
        p.faction = Some("USEC".into());
        assert!(shown(&p).is_empty(), "for the other side");
    }

    #[test]
    fn layer_names_are_unique() {
        for l in Layer::ALL {
            assert_eq!(Layer::from_id(l.id()), Some(l));
        }
    }
}
