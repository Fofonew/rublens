//! What an item is still needed for: hideout levels and quests.

use crate::progress::Progress;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// An objective that accepts more items than this ("any medical item") points
/// at none of them.
pub const MAX_CHOICES: usize = 12;
/// Roubles, dollars, euros: needed everywhere, worth telling nowhere.
const MONEY: [&str; 3] = ["5449016a4bdc2d6f028b456f", "5696686a4bdc2da3298b456a", "569668774bdc2da2298b4568"];

/// Items to hand over, place or use for a quest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestNeed {
    /// Objective to complete; `None` for a key, needed until the quest is done.
    pub objective: Option<String>,
    /// Any of these items.
    pub items: Vec<String>,
    pub count: u32,
    pub found_in_raid: bool,
    /// Given to the trader. The others are placed or used in raid: once done,
    /// they are gone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handed_over: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quest {
    pub id: String,
    /// In the catalog language; empty in the stored data.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub normalized_name: String,
    /// Page of the wiki (see [`crate::wiki`]).
    pub wiki_page: Option<String>,
    /// `BEAR` or `USEC` when only one side gets it.
    pub faction: Option<String>,
    pub min_level: u8,
    pub needs: Vec<QuestNeed>,
    /// Reputation gained once done, in hundredths, by trader identifier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reputation: Vec<(String, i32)>,
}

impl Quest {
    /// Name to show (falls back to the English name of the address).
    pub fn display_name(&self) -> String {
        if self.name.is_empty() { self.normalized_name.replace('-', " ") } else { self.name.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelNeed {
    pub id: String,
    pub item: String,
    pub count: u32,
    pub found_in_raid: bool,
}

/// One level of a hideout station.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HideoutLevel {
    pub id: String,
    /// Translation key of the station.
    pub station_key: String,
    /// Name of the station, in the catalog language once loaded.
    pub station: String,
    pub level: u8,
    pub needs: Vec<LevelNeed>,
}

/// Quests and hideout levels, with an index by item.
#[derive(Debug, Default)]
pub struct Needs {
    quests: Vec<Quest>,
    hideout: Vec<HideoutLevel>,
    /// Item → (quest, need).
    by_quest: HashMap<String, Vec<(usize, usize)>>,
    /// Item → (level, need).
    by_level: HashMap<String, Vec<(usize, usize)>>,
}

/// Which needs to tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NeedMode {
    Off,
    /// Every quest or level, done or not.
    Always,
    /// Only the quests and levels left to do, from the tracker. Everything
    /// without it.
    #[default]
    Tracker,
}

/// One quest or hideout level that wants an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    /// Quest, or station and level.
    pub name: String,
    /// How many it takes, those already gathered included: they are to be kept
    /// until the level is built or the quest done.
    pub count: u32,
    /// How many of them the tracker says are gathered.
    pub gathered: u32,
    /// How many of them must be found in raid.
    pub in_raid: u32,
    /// Key to open a door: never handed over.
    pub key: bool,
}

/// How many to keep in all; the keys are not counted.
pub fn total(wants: &[Want]) -> u32 {
    wants.iter().filter(|w| !w.key).map(|w| w.count).sum()
}

impl Needs {
    pub fn new(quests: Vec<Quest>, hideout: Vec<HideoutLevel>) -> Needs {
        let mut by_quest: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (q, quest) in quests.iter().enumerate() {
            for (n, need) in quest.needs.iter().enumerate().filter(|(_, n)| n.items.len() <= MAX_CHOICES) {
                for item in need.items.iter().filter(|i| !MONEY.contains(&i.as_str())) {
                    by_quest.entry(item.clone()).or_default().push((q, n));
                }
            }
        }
        let mut by_level: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (l, level) in hideout.iter().enumerate() {
            for (n, need) in level.needs.iter().enumerate().filter(|(_, n)| !MONEY.contains(&n.item.as_str())) {
                by_level.entry(need.item.clone()).or_default().push((l, n));
            }
        }
        Needs { quests, hideout, by_quest, by_level }
    }

    pub fn quests(&self) -> &[Quest] {
        &self.quests
    }

    pub fn hideout(&self) -> &[HideoutLevel] {
        &self.hideout
    }

    /// Hideout levels that want the item, lowest level first.
    pub fn for_hideout(&self, item: &str, mode: NeedMode, progress: Option<&Progress>) -> Vec<Want> {
        let done = progress.filter(|_| mode == NeedMode::Tracker);
        let uses = self.by_level.get(item).filter(|_| mode != NeedMode::Off).into_iter().flatten();
        let mut found: Vec<(u8, Want)> = uses
            .map(|&(l, n)| (&self.hideout[l], &self.hideout[l].needs[n]))
            .filter(|(level, need)| need.count > 0 && !done.is_some_and(|p| p.modules.contains(&level.id)))
            .map(|(level, need)| {
                let count = need.count;
                let gathered = done.map_or(0, |p| count - p.parts.left(&need.id, count));
                let name = format!("{} {}", level.station, level.level);
                (level.level, Want { name, count, gathered, in_raid: if need.found_in_raid { count } else { 0 }, key: false })
            })
            .collect();
        found.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        found.into_iter().map(|(_, w)| w).collect()
    }

    /// Quests that want the item, the first available first. `manual`: quests
    /// set by hand as done or not, which win over the tracker.
    pub fn for_quests(&self, item: &str, mode: NeedMode, progress: Option<&Progress>, manual: &BTreeMap<String, bool>) -> Vec<Want> {
        let uses: Vec<(usize, usize)> = self.by_quest.get(item).filter(|_| mode != NeedMode::Off).cloned().unwrap_or_default();
        let follow = mode == NeedMode::Tracker;
        let p = progress.filter(|_| follow);
        let complete = |q: &Quest| follow && manual.get(&q.id).copied().unwrap_or_else(|| p.is_some_and(|p| p.quests.contains(&q.id)));
        // Two variants of a quest share a page: doing one is enough.
        let pages: HashSet<&str> = if uses.is_empty() {
            HashSet::new()
        } else {
            self.quests.iter().filter(|q| complete(q)).filter_map(|q| q.wiki_page.as_deref()).collect()
        };
        let closed = |q: &Quest| {
            complete(q)
                || q.wiki_page.as_deref().is_some_and(|w| pages.contains(w))
                || p.is_some_and(|p| {
                    let other_side = matches!((&q.faction, &p.faction), (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b));
                    other_side || (p.closed_quests.contains(&q.id) && !manual.contains_key(&q.id))
                })
        };
        // By quest: several objectives of one quest add up, its variants do not.
        let mut quests: Vec<(usize, Want)> = Vec::new();
        for (q, n) in uses {
            let (quest, need) = (&self.quests[q], &self.quests[q].needs[n]);
            if closed(quest) {
                continue;
            }
            let key = need.objective.is_none();
            // Set by hand as not done: the objectives of the tracker are wrong too.
            let left = match (&need.objective, p.filter(|_| !manual.contains_key(&quest.id))) {
                (Some(id), Some(p)) => p.objectives.left(id, need.count),
                _ => need.count,
            };
            // What was placed or used is gone. What is to hand over is still
            // in the stash, as far as the tracker can tell.
            let count = if need.handed_over { need.count } else { left };
            if count == 0 {
                continue;
            }
            let gathered = count - left;
            let in_raid = if need.found_in_raid { count } else { 0 };
            match quests.iter_mut().find(|(i, _)| *i == q) {
                Some((_, w)) if w.key => *w = Want { count, gathered, in_raid, key, ..w.clone() },
                Some((_, w)) if !key => {
                    w.count += count;
                    w.gathered += gathered;
                    w.in_raid += in_raid;
                }
                Some(_) => {}
                None => quests.push((q, Want { name: quest.display_name(), count, gathered, in_raid, key })),
            }
        }
        quests.sort_by(|a, b| (self.quests[a.0].min_level, &a.1.name).cmp(&(self.quests[b.0].min_level, &b.1.name)));
        let mut out: Vec<Want> = Vec::new();
        for (_, w) in quests {
            match out.iter_mut().find(|o| o.name == w.name) {
                Some(same) if same.count < w.count => *same = w,
                Some(_) => {}
                None => out.push(w),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::Counts;

    fn need(objective: Option<&str>, items: &[&str], count: u32) -> QuestNeed {
        QuestNeed {
            objective: objective.map(Into::into),
            items: items.iter().map(|&i| i.into()).collect(),
            count,
            found_in_raid: objective.is_some(),
            handed_over: false,
        }
    }

    fn quest(id: &str, name: &str, min_level: u8, needs: Vec<QuestNeed>) -> Quest {
        Quest { id: id.into(), name: name.into(), wiki_page: Some(name.into()), min_level, needs, ..Quest::default() }
    }

    fn needs() -> Needs {
        let level = |id: &str, level: u8, count: u32| HideoutLevel {
            id: id.into(),
            station: "Vents".into(),
            level,
            needs: vec![LevelNeed { id: format!("{id}-0"), item: "bolts".into(), count, found_in_raid: false }],
            ..HideoutLevel::default()
        };
        let many: Vec<String> = (0..=MAX_CHOICES).map(|i| format!("m{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let side = |id: &str, faction: &str| Quest {
            faction: Some(faction.into()),
            ..quest(id, "Textile", 9, vec![need(Some(id), &["cloth"], 5)])
        };
        Needs::new(
            vec![
                quest("q2", "Late", 20, vec![need(Some("o2"), &["bolts"], 4), need(Some("o3"), &["bolts"], 1)]),
                quest("q1", "Early", 2, vec![need(Some("o1"), &["bolts", "nuts"], 3), need(None, &["key"], 1)]),
                quest("any", "Any", 1, vec![need(Some("oa"), &many, 3)]),
                side("bear", "BEAR"),
                side("usec", "USEC"),
            ],
            vec![level("v-2", 2, 6), level("v-1", 1, 2)],
        )
    }

    fn told(wants: &[Want]) -> Vec<(&str, u32)> {
        wants.iter().map(|w| (w.name.as_str(), w.count)).collect()
    }

    #[test]
    fn without_a_tracker_everything_is_told() {
        let (n, by_hand) = (needs(), BTreeMap::new());
        for mode in [NeedMode::Always, NeedMode::Tracker] {
            assert_eq!(told(&n.for_hideout("bolts", mode, None)), [("Vents 1", 2), ("Vents 2", 6)]);
            assert_eq!(told(&n.for_quests("bolts", mode, None, &by_hand)), [("Early", 3), ("Late", 5)]);
        }
        assert!(n.for_hideout("bolts", NeedMode::Off, None).is_empty());
        assert!(n.for_quests("bolts", NeedMode::Off, None, &by_hand).is_empty());
        // "Any medical item" points at nothing, a key is not counted.
        assert!(n.for_quests("m0", NeedMode::Always, None, &by_hand).is_empty());
        let key = n.for_quests("key", NeedMode::Always, None, &by_hand);
        assert!(key[0].key && total(&key) == 0);
        // The same quest of both sides counts once.
        assert_eq!(told(&n.for_quests("cloth", NeedMode::Always, None, &by_hand)), [("Textile", 5)]);
    }

    #[test]
    fn what_is_gathered_is_kept_until_the_level_or_the_quest_is_done() {
        let give = |id: &str, count| QuestNeed { handed_over: true, ..need(Some(id), &["kit"], count) };
        let level = |id: &str, level, count, found_in_raid| HideoutLevel {
            id: id.into(),
            station: "Vents".into(),
            level,
            needs: vec![LevelNeed { id: format!("{id}-0"), item: "kit".into(), count, found_in_raid }],
            ..HideoutLevel::default()
        };
        let n = Needs::new(
            vec![
                quest("q", "Give", 1, vec![give("g", 5), need(Some("placed"), &["kit"], 2)]),
                quest("r", "Place", 2, vec![need(Some("p"), &["kit"], 3)]),
            ],
            vec![level("v-1", 1, 1, true), level("v-2", 2, 2, false)],
        );
        let mut p = Progress {
            parts: Counts { done: ["v-1-0".to_owned(), "v-2-0".to_owned()].into(), ..Counts::default() },
            objectives: Counts { done: ["placed".to_owned()].into(), counts: [("g".to_owned(), 4), ("p".to_owned(), 1)].into() },
            ..Progress::default()
        };
        let told = |wants: Vec<Want>| -> Vec<_> { wants.into_iter().map(|w| (w.name, w.gathered, w.count, w.in_raid)).collect() };
        let line = |name: &str, gathered, count, in_raid| (name.to_owned(), gathered, count, in_raid);
        let hideout = |p: &Progress| told(n.for_hideout("kit", NeedMode::Tracker, Some(p)));
        let quests = |p: &Progress| told(n.for_quests("kit", NeedMode::Tracker, Some(p), &BTreeMap::new()));
        assert_eq!(hideout(&p), [line("Vents 1", 1, 1, 1), line("Vents 2", 2, 2, 0)]);
        // What was placed is gone, what is to hand over is not.
        assert_eq!(quests(&p), [line("Give", 4, 5, 5), line("Place", 0, 2, 2)]);
        p.objectives.done.extend(["g".to_owned(), "p".to_owned()]);
        assert_eq!(quests(&p), [line("Give", 5, 5, 5)]);
        p.modules.insert("v-1".into());
        p.quests.insert("q".into());
        assert_eq!((hideout(&p), quests(&p)), (vec![line("Vents 2", 2, 2, 0)], vec![]));
    }

    #[test]
    fn the_tracker_leaves_what_is_not_done() {
        let (n, by_hand) = (needs(), BTreeMap::new());
        let p = Progress {
            quests: ["q1".to_owned()].into(),
            objectives: Counts { done: ["o3".to_owned()].into(), counts: [("o2".to_owned(), 1)].into() },
            modules: ["v-1".to_owned()].into(),
            parts: Counts { counts: [("v-2-0".to_owned(), 4)].into(), ..Counts::default() },
            faction: Some("USEC".into()),
            ..Progress::default()
        };
        assert_eq!(told(&n.for_hideout("bolts", NeedMode::Tracker, Some(&p))), [("Vents 2", 6)]);
        assert_eq!(told(&n.for_quests("bolts", NeedMode::Tracker, Some(&p), &by_hand)), [("Late", 3)]);
        assert!(n.for_quests("key", NeedMode::Tracker, Some(&p), &by_hand).is_empty());
        // Not followed: the tracker changes nothing.
        assert_eq!(total(&n.for_hideout("bolts", NeedMode::Always, Some(&p))), 8);
        assert_eq!(total(&n.for_quests("bolts", NeedMode::Always, Some(&p), &by_hand)), 8);
        // Failed: no longer needed. Set by hand: wins over the tracker.
        let failed = Progress { closed_quests: ["q2".to_owned()].into(), ..Progress::default() };
        assert_eq!(told(&n.for_quests("bolts", NeedMode::Tracker, Some(&failed), &by_hand)), [("Early", 3)]);
        let p = Progress { objectives: Counts { done: ["o1".to_owned(), "o3".to_owned()].into(), ..Counts::default() }, ..p };
        let by_hand = [("q1".to_owned(), false), ("q2".to_owned(), true)].into();
        assert_eq!(told(&n.for_quests("bolts", NeedMode::Tracker, Some(&p), &by_hand)), [("Early", 3)]);
        // A quest of the other side is never asked for.
        let one_side = Needs::new(
            vec![Quest { faction: Some("BEAR".into()), ..quest("b", "Bear only", 1, vec![need(Some("ob"), &["cap"], 2)]) }],
            Vec::new(),
        );
        let cap = |faction: &str| {
            let p = Progress { faction: Some(faction.into()), ..Progress::default() };
            total(&one_side.for_quests("cap", NeedMode::Tracker, Some(&p), &BTreeMap::new()))
        };
        assert_eq!((cap("USEC"), cap("Bear")), (0, 2));
        // One side done closes its twin of the other side.
        let bear = Progress { quests: ["bear".to_owned()].into(), ..Progress::default() };
        assert!(n.for_quests("cloth", NeedMode::Tracker, Some(&bear), &BTreeMap::new()).is_empty());
    }
}
