//! What a map shows besides its image, sorted into layers.
//!
//! The data is the one of tarkov.dev: `maps` and `tasks`, with their
//! translation files.

use crate::extracts::{self, Exit, Reader, Rule};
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
    /// Quest of an objective, and what is to be done there.
    pub quest: Option<String>,
    pub task: Option<Task>,
    /// Extract of both sides: it has a marker in each layer.
    pub shared: bool,
    /// Extract whose conditions are the ones the game defines.
    pub defined: bool,
}

/// What an objective asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Task {
    /// Go there.
    Visit,
    /// Find something there.
    Find,
    /// Leave an item.
    Plant,
    /// Leave a beacon.
    Mark,
    Shoot,
    /// Use an item, or an action this version does not know.
    Act,
}

impl Task {
    fn of(kind: &str) -> Task {
        match kind {
            "visit" => Task::Visit,
            "findQuestItem" | "findItem" => Task::Find,
            "plantItem" | "plantQuestItem" => Task::Plant,
            "mark" => Task::Mark,
            "shoot" => Task::Shoot,
            _ => Task::Act,
        }
    }
}

impl Marker {
    fn new(layer: Layer, position: Vec3, name: impl Into<String>) -> Self {
        Marker {
            layer,
            position,
            shape: Shape::Point,
            name: name.into(),
            detail: String::new(),
            rules: Vec::new(),
            quest: None,
            task: None,
            shared: false,
            defined: false,
        }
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
    pub quests: Vec<Quest>,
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
    id: Option<String>,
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
    // Some variants do not say whose their extracts are; the map they come from does.
    let base = data.maps.values().find(|m| m.normalized_name == extracts::base_map(key));
    let sides: HashMap<String, String> =
        base.iter().flat_map(|m| &m.extracts).filter_map(|e| e.name.clone().zip(e.faction.clone())).collect();
    let Some(map) = data.maps.into_values().find(|m| m.normalized_name == key) else { return Ok(None) };
    let named = |all: &HashMap<String, RawNamed>, id: Option<&str>| {
        id.and_then(|id| all.get(id))
            .map_or_else(String::new, |n| names.get(&n.name).cloned().unwrap_or_else(|| n.normalized_name.replace('-', " ")))
    };
    let mut markers = Vec::new();
    let add = |markers: &mut Vec<Marker>, layer, place: RawPlace, name: String| {
        let Some(position) = place.position.filter(Vec3::is_finite) else { return };
        let area = place.outline.filter(|o| o.len() >= 3 && o.iter().all(Vec3::is_finite));
        markers.push(Marker { shape: area.map_or(Shape::Point, Shape::Area), ..Marker::new(layer, position, name) });
    };
    let prices: HashMap<String, bool> = map.extracts.iter().filter_map(|e| Some((e.name.clone()?, e.transfer_item.is_some()))).collect();
    for e in map.extracts {
        let id = e.name.clone().unwrap_or_default();
        let name = text(&id);
        let transfer = e.transfer_item.as_ref().map(|t| (t.item.as_str(), t.count.clamp(1.0, 1e9) as u32));
        let exit = Exit {
            map_id: &map.id,
            map: &map.normalized_name,
            id: e.id.as_deref().unwrap_or_default(),
            name: &id,
            transfer,
            replaced: extracts::replaced(&id, |n| prices.get(n).copied()),
        };
        let Some((rules, defined)) = exits.exit(&exit, item_name) else { continue };
        // Shared by both sides: shown with the PMC ones and the scav ones.
        let (pmc, scav) = match e.faction.as_ref().or_else(|| sides.get(&id)).map(String::as_str) {
            Some("scav") => (false, true),
            Some("pmc") => (true, false),
            _ => (true, true),
        };
        let first = markers.len();
        if pmc && scav {
            let copy = RawPlace { position: e.position, outline: e.outline.clone(), ..RawPlace::default() };
            add(&mut markers, Layer::ExtractScav, copy, name.clone());
        }
        add(&mut markers, if pmc { Layer::ExtractPmc } else { Layer::ExtractScav }, e, name);
        for m in &mut markers[first..] {
            (m.rules, m.shared, m.defined) = (rules.clone(), pmc && scav, defined);
        }
    }
    for t in map.transits {
        // Without a translation, the name is a technical one.
        let name = t.description.as_deref().and_then(|n| names.get(n)).filter(|n| !n.ends_with("_DESC")).cloned().unwrap_or_default();
        add(&mut markers, Layer::Transit, t, name);
    }
    for l in map.locks {
        let name = l.key.as_deref().and_then(item_name).unwrap_or_default();
        add(&mut markers, Layer::Lock, l, name);
    }
    for s in map.switches {
        // Without a translation, the name is a technical one.
        let name = s.name.as_deref().and_then(|n| names.get(n)).cloned().unwrap_or_default();
        add(&mut markers, Layer::Switch, s, name);
    }
    for h in map.hazards {
        let name = text(h.name.as_deref().unwrap_or_default());
        add(&mut markers, Layer::Hazard, h, name);
    }
    for g in map.stationary_weapons {
        let name = named(&data.stationary_weapons, g.stationary_weapon.as_deref());
        add(&mut markers, Layer::Gun, g, name);
    }
    for c in map.loot_containers {
        let name = named(&data.loot_containers, c.loot_container.as_deref());
        add(&mut markers, Layer::Container, c, name);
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
    Ok(Some(MapData { id: map.id, name, markers, all_names, quests: Vec::new() }))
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
    trader: String,
    #[serde(default)]
    wiki_link: Option<String>,
    #[serde(default)]
    min_player_level: u32,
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
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    items: Option<Vec<String>>,
    #[serde(default)]
    use_any: Option<Vec<String>>,
    #[serde(default)]
    quest_item: Option<String>,
    #[serde(default)]
    marker_item: Option<String>,
    /// Keys on the way; any of each list opens.
    #[serde(default)]
    required_keys: Option<Vec<Vec<String>>>,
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

/// Where the player stands with a quest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestState {
    /// No tracker.
    Unknown,
    /// Can be done now.
    Open,
    /// Not yet: names of the quests to do before, and level to reach.
    Blocked {
        after: Vec<String>,
        level: Option<u32>,
    },
    Done,
    /// Failed, or closed by another choice.
    Closed,
}

/// A quest with an objective placed on the map.
#[derive(Debug, Clone, PartialEq)]
pub struct Quest {
    pub id: String,
    pub name: String,
    pub state: QuestState,
    /// Name in the two languages and objectives, normalized for the search.
    pub search: String,
    pub trader: String,
    /// Name of the trader, empty if unknown.
    pub trader_name: String,
    pub wiki_page: Option<String>,
    pub goals: Vec<Goal>,
}

/// An objective, with its markers.
#[derive(Debug, Clone, PartialEq)]
pub struct Goal {
    pub text: String,
    pub places: Vec<usize>,
    /// Items to find, to leave or to use: identifier and name.
    pub items: Vec<(String, String)>,
    /// Keys to have, "A / B" when either opens.
    pub keys: Vec<String>,
}

/// An objective that accepts more items than this names none of them.
const MAX_ITEMS: usize = 3;

/// Texts of the quests.
pub struct QuestNames<'a> {
    pub shown: &'a Names,
    /// A player whose game is in English looks for the English names.
    pub english: &'a Names,
    /// `<id> Nickname`.
    pub traders: &'a Names,
    pub item: &'a dyn Fn(&str) -> Option<String>,
}

/// Quests of the map `map_id` with their markers: those that can be done now
/// first, then by name. The quests of the other side are left out, and the
/// objectives already done too. The markers in `goals` are counted from
/// `first`.
pub fn read_quests(
    json: &[u8],
    map_id: &str,
    names: &QuestNames,
    progress: Option<&Progress>,
    first: usize,
) -> Result<(Vec<Quest>, Vec<Marker>), MapError> {
    let tasks = serde_json::from_slice::<TasksFile>(json)?.data.tasks;
    let name_of = |id: &str| tasks.get(id).and_then(|t| names.shown.get(&t.name)).cloned().unwrap_or_default();
    // The level in the tracker is typed by hand: a quest done tells more.
    let level = progress.and_then(|p| {
        let known = p.quests.iter().filter_map(|q| tasks.get(q)).map(|t| t.min_player_level).max();
        // 1 is also what the tracker says when it was never filled in.
        p.level.max(known).filter(|l| *l > 1)
    });
    let mut standing = progress.map(|progress| Standing { tasks: &tasks, progress, level, possible: BTreeMap::new() });
    let mut found: Vec<(Quest, Vec<Marker>)> = Vec::new();
    for task in tasks.values() {
        let other_side = match (task.faction_name.as_deref(), progress.and_then(|p| p.faction.as_deref())) {
            (Some(quest), Some(player)) => !quest.eq_ignore_ascii_case("any") && !quest.eq_ignore_ascii_case(player),
            _ => false,
        };
        if other_side {
            continue;
        }
        let state = standing.as_mut().map_or(QuestState::Unknown, |s| s.state(task, &name_of));
        let name = names.shown.get(&task.name).cloned().unwrap_or_default();
        let mut search = format!("{name} {}", names.english.get(&task.name).map_or("", String::as_str));
        let (mut goals, mut markers): (Vec<Goal>, Vec<Marker>) = Default::default();
        // A quest that is over is looked at whole.
        let over = matches!(state, QuestState::Done | QuestState::Closed);
        let left = |id: &String| over || progress.is_none_or(|p| !p.objectives.done.contains(id));
        for o in task.objectives.iter().filter(|o| left(&o.id)) {
            let detail = names.shown.get(&o.description).cloned().unwrap_or_default();
            let before = markers.len();
            let mut add = |position: Vec3, shape| {
                if position.is_finite() {
                    markers.push(Marker {
                        shape,
                        detail: detail.clone(),
                        quest: Some(task.id.clone()),
                        task: Some(Task::of(&o.kind)),
                        shared: false,
                        defined: false,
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
            let places = before..markers.len();
            if places.is_empty() {
                continue;
            }
            // The same words for two objectives: one line.
            match goals.iter_mut().find(|g| g.text == detail) {
                Some(known) => known.places.extend(places),
                None => {
                    search.push(' ');
                    search.push_str(&detail);
                    let name = |id: &String| (names.item)(id).or_else(|| names.shown.get(&format!("{id} Name")).cloned());
                    let lists = [&o.items, &o.use_any].into_iter().flatten().filter(|l| l.len() <= MAX_ITEMS).flatten();
                    let items = lists.chain(&o.quest_item).chain(&o.marker_item).filter_map(|id| Some((id.clone(), name(id)?))).collect();
                    let keys = o.required_keys.iter().flatten().map(|any| any.iter().filter_map(name).collect::<Vec<_>>().join(" / "));
                    let keys = keys.filter(|k| !k.is_empty()).collect();
                    goals.push(Goal { text: detail, places: places.collect(), items, keys });
                }
            }
        }
        if !markers.is_empty() {
            let search = ts_core::text::normalize(&search);
            let quest = Quest {
                id: task.id.clone(),
                name,
                state,
                search,
                trader: task.trader.clone(),
                trader_name: names.traders.get(&format!("{} Nickname", task.trader)).cloned().unwrap_or_default(),
                wiki_page: task.wiki_link.as_deref().and_then(ts_core::wiki::page_of),
                goals,
            };
            found.push((quest, markers));
        }
    }
    // The file has no order of its own: the same one at each opening.
    let rank = |q: &Quest| match q.state {
        QuestState::Unknown | QuestState::Open => 0,
        QuestState::Blocked { .. } => 1,
        QuestState::Done | QuestState::Closed => 2,
    };
    found.sort_by(|(a, _), (b, _)| (rank(a), &a.name, &a.id).cmp(&(rank(b), &b.name, &b.id)));
    let (mut quests, mut all) = (Vec::new(), Vec::new());
    for (mut quest, markers) in found {
        for place in quest.goals.iter_mut().flat_map(|g| &mut g.places) {
            *place += first + all.len();
        }
        all.extend(markers);
        quests.push(quest);
    }
    Ok((quests, all))
}

/// Where the player stands in the quests of the file.
struct Standing<'a> {
    tasks: &'a HashMap<String, RawTask>,
    progress: &'a Progress,
    level: Option<u32>,
    /// Quests already looked at: can they be started? `None` while looking, as
    /// nothing says that the file has no loop.
    possible: BTreeMap<&'a str, Option<bool>>,
}

impl<'a> Standing<'a> {
    fn state(&mut self, task: &'a RawTask, name_of: &dyn Fn(&str) -> String) -> QuestState {
        if self.progress.closed_quests.contains(&task.id) {
            return QuestState::Closed;
        }
        if self.progress.quests.contains(&task.id) {
            return QuestState::Done;
        }
        if self.progress.active_quests.contains(&task.id) {
            return QuestState::Open;
        }
        let missing: Vec<&RawRequirement> = task.task_requirements.iter().filter(|r| !self.met(r)).collect();
        let after: Vec<String> = missing.iter().map(|r| name_of(&r.task)).collect();
        let level = self.level.filter(|l| *l < task.min_player_level).map(|_| task.min_player_level);
        if after.is_empty() && level.is_none() { QuestState::Open } else { QuestState::Blocked { after, level } }
    }

    fn met(&mut self, r: &'a RawRequirement) -> bool {
        let asks = |status: &str| r.status.iter().any(|s| s == status);
        self.progress.quests.contains(&r.task)
            || asks("failed") && self.progress.closed_quests.contains(&r.task)
            // Started: the tracker does not always tell. The quest before it
            // being possible is close enough.
            || asks("active") && self.can_start(&r.task)
    }

    fn can_start(&mut self, id: &'a str) -> bool {
        if let Some(known) = self.possible.get(id) {
            return known.unwrap_or(true);
        }
        let Some(task) = self.tasks.get(id) else { return true };
        self.possible.insert(id, None);
        let can = !matches!(self.state(task, &|_| String::new()), QuestState::Blocked { .. });
        self.possible.insert(id, Some(can));
        can
    }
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
        Reader { table: extracts::built_in(), definitions: None, mode: "regular", language: "en" }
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
      "T2":{"id":"T2","name":"T2 name","minPlayerLevel":12,"factionName":"BEAR","taskRequirements":[{"task":"T1","status":["complete"]}],"objectives":[
        {"id":"O3","description":"O3","type":"mark","zones":[{"map":"M1","position":{"x":7,"y":2,"z":3}}]}]}}}}"#;

    fn quests(p: Option<&Progress>) -> (Vec<Quest>, Vec<Marker>) {
        let shown = names(&[("T1 name", "Première"), ("T2 name", "Seconde"), ("O1", "Aller là")]);
        let english = names(&[("T1 name", "First"), ("T2 name", "Second")]);
        read_quests(
            TASKS.as_bytes(),
            "M1",
            &QuestNames { shown: &shown, english: &english, traders: &Names::new(), item: &|_| None },
            p,
            10,
        )
        .unwrap()
    }

    #[test]
    fn a_variant_takes_the_sides_of_the_map_it_comes_from() {
        let json = r#"{"data":{"maps":{
            "A":{"id":"A","name":"A","normalizedName":"ground-zero","extracts":[
                {"name":"car","faction":"pmc","position":{"x":1,"y":2,"z":3}},{"name":"gate","faction":"shared","position":{"x":1,"y":2,"z":3}}]},
            "B":{"id":"B","name":"B","normalizedName":"ground-zero-21","extracts":[
                {"name":"car","position":{"x":1,"y":2,"z":3}},{"name":"gate","position":{"x":1,"y":2,"z":3}}]}}}}"#;
        let map = read_map(json.as_bytes(), "ground-zero-21", &names(&[]), &exits(), &|_| None).unwrap().unwrap();
        let found: Vec<_> = map.markers.iter().map(|m| (m.layer, m.name.as_str(), m.shared)).collect();
        assert_eq!(found, [(Layer::ExtractPmc, "car", false), (Layer::ExtractScav, "gate", true), (Layer::ExtractPmc, "gate", true)]);
    }

    #[test]
    fn each_quest_says_where_the_player_stands() {
        let states = |p: &Progress| quests(Some(p)).0.into_iter().map(|q| (q.name, q.state)).collect::<Vec<_>>();
        let (one, two) = ("Première".to_owned(), "Seconde".to_owned());
        let blocked = |level| QuestState::Blocked { after: vec![one.clone()], level };
        let mut p = Progress::default();
        assert_eq!(states(&p), [(one.clone(), QuestState::Open), (two.clone(), blocked(None))]);
        p.level = Some(5);
        assert_eq!(states(&p)[1].1, blocked(Some(12)));
        p.quests.insert("T1".into());
        let only_level = QuestState::Blocked { after: Vec::new(), level: Some(12) };
        assert_eq!(states(&p), [(two.clone(), only_level), (one.clone(), QuestState::Done)]);
        p.level = Some(1);
        assert_eq!(states(&p)[0], (two.clone(), QuestState::Open), "level never filled in");
        p.quests.clear();
        p.active_quests.insert("T2".into());
        assert_eq!(states(&p)[1], (two.clone(), QuestState::Open), "the tracker knows better");
        p.closed_quests.insert("T1".into());
        assert_eq!(states(&p)[1], (one.clone(), QuestState::Closed));
        p.faction = Some("USEC".into());
        assert_eq!(states(&p).len(), 1, "the other one is for the other side");
        assert!(quests(None).0.iter().all(|q| q.state == QuestState::Unknown));
    }

    #[test]
    fn the_goals_lead_to_their_markers() {
        let mut p = Progress::default();
        let (list, markers) = quests(Some(&p));
        let goals = |q: &Quest| q.goals.iter().map(|g| (g.text.clone(), g.places.clone())).collect::<Vec<_>>();
        assert_eq!(goals(&list[0]), [("Aller là".to_owned(), vec![10]), (String::new(), vec![11, 12])]);
        assert_eq!(goals(&list[1]), [(String::new(), vec![13])]);
        let x: Vec<_> = markers.iter().map(|m| m.position.x).collect();
        assert_eq!(x, [1.0, 5.0, 50.0, 7.0], "two points of one object are one marker");
        assert!(list[0].search.contains("premiere first aller la"), "{}", list[0].search);
        p.objectives.done.insert("O2".into());
        assert_eq!(quests(Some(&p)).0[0].goals.len(), 1, "objective done");
    }

    #[test]
    fn an_objective_says_what_it_needs() {
        let json = r#"{"data":{"tasks":{"T":{"id":"T","name":"n","trader":"P",
            "wikiLink":"https://escapefromtarkov.fandom.com/wiki/The_Quest","objectives":[
            {"id":"a","description":"d","type":"plantItem","items":["I"],"requiredKeys":[["K","L"]],"zones":[{"map":"M1","position":{"x":1,"y":0,"z":1}}]},
            {"id":"b","description":"e","type":"findQuestItem","questItem":"Q","possibleLocations":[{"map":"M1","positions":[{"x":5,"y":0,"z":1}]}]},
            {"id":"c","description":"f","type":"useItem","useAny":["I","K","L","M"],"zones":[{"map":"M1","position":{"x":9,"y":0,"z":1}}]}]}}}}"#;
        let shown = names(&[("n", "The quest"), ("d", "Leave"), ("e", "Find"), ("f", "Use"), ("Q Name", "Folder")]);
        let traders = names(&[("P Nickname", "Prapor")]);
        let item = |id: &str| (id != "Q").then(|| format!("item {id}"));
        let texts = QuestNames { shown: &shown, english: &shown, traders: &traders, item: &item };
        let (quests, markers) = read_quests(json.as_bytes(), "M1", &texts, None, 0).unwrap();
        let q = &quests[0];
        assert_eq!((q.trader.as_str(), q.trader_name.as_str(), q.wiki_page.as_deref()), ("P", "Prapor", Some("The_Quest")));
        assert_eq!(q.goals[0].items, [("I".to_owned(), "item I".to_owned())]);
        assert_eq!(q.goals[0].keys, ["item K / item L"]);
        assert_eq!(q.goals[1].items, [("Q".to_owned(), "Folder".to_owned())]);
        assert!(q.goals[2].items.is_empty(), "too many to name");
        assert_eq!(markers.iter().map(|m| m.task.unwrap()).collect::<Vec<_>>(), [Task::Plant, Task::Find, Task::Act]);
    }

    #[test]
    fn a_quest_to_start_first_must_be_possible() {
        // T3 asks for T2 started, T2 for T1 done; T4 and T5 ask for each other.
        let task = |id: &str, after: &str, status: &str| {
            format!(
                r#""{id}":{{"id":"{id}","name":"{id}","taskRequirements":[{{"task":"{after}","status":["{status}"]}}],"objectives":[
                {{"id":"O{id}","description":"d","type":"visit","zones":[{{"map":"M1","position":{{"x":1,"y":2,"z":3}}}}]}}]}}"#
            )
        };
        let tasks = [task("T1", "gone", "active"), task("T2", "T1", "complete"), task("T3", "T2", "active")];
        let loops = [task("T4", "T5", "active"), task("T5", "T4", "active")];
        let json = format!(r#"{{"data":{{"tasks":{{{},{}}}}}}}"#, tasks.join(","), loops.join(","));
        let none = Names::default();
        let open = |p: &Progress| {
            let (list, _) = read_quests(
                json.as_bytes(),
                "M1",
                &QuestNames { shown: &none, english: &none, traders: &none, item: &|_| None },
                Some(p),
                0,
            )
            .unwrap();
            list.into_iter().filter(|q| q.state == QuestState::Open).map(|q| q.id).collect::<Vec<_>>()
        };
        let mut p = Progress::default();
        assert_eq!(open(&p), ["T1", "T4", "T5"], "T3 waits for T2, which waits for T1");
        p.quests.insert("T1".into());
        assert_eq!(open(&p), ["T2", "T3", "T4", "T5"]);
    }

    #[test]
    fn a_failed_quest_stays_in_the_list() {
        let mut p = Progress::default();
        p.closed_quests.insert("T1".into());
        p.objectives.done.extend(["O1".to_owned(), "O2".to_owned()]);
        assert!(quests(Some(&p)).0.iter().any(|q| q.state == QuestState::Closed));
    }

    #[test]
    fn layer_names_are_unique() {
        for l in Layer::ALL {
            assert_eq!(Layer::from_id(l.id()), Some(l));
        }
    }
}
