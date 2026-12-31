//! Progress of the player: what the traders sell to them.
//!
//! It comes from TarkovTracker, corrected by hand where the tracker is not up
//! to date. A value set by hand always wins.

use crate::ammo::AmmoOffer;
use crate::catalog::Catalog;
use crate::model::Trader;
use crate::needs::Quest;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Highest loyalty level of a trader.
pub const MAX_TRADER_LEVEL: u8 = 4;
/// First edition of the game (Edge of Darkness, then Unheard) that starts with
/// some reputation with every trader, and how much, in hundredths.
const BONUS_EDITION: u8 = 4;
const BONUS_REPUTATION: i32 = 20;

/// What the tracker knows about the player, for one game mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Loyalty level by trader identifier. The tracker leaves out the traders
    /// never filled in.
    pub traders: BTreeMap<String, u8>,
    /// Reputation by trader identifier, in hundredths.
    pub reputation: BTreeMap<String, i32>,
    /// Edition of the game: 1 for Standard, up to 6.
    pub edition: Option<u8>,
    /// Completed quests, by identifier.
    pub quests: BTreeSet<String>,
    /// `None` when the hideout was never filled in.
    pub intel_center_level: Option<u8>,
    /// Quests that can no longer be done: failed, or closed by another choice.
    pub closed_quests: BTreeSet<String>,
    /// Quest objectives: done, or items already handed over.
    pub objectives: Counts,
    /// Hideout levels built.
    pub modules: BTreeSet<String>,
    /// Items already set aside for the hideout levels.
    pub parts: Counts,
    /// Quests the tracker knows to be in progress.
    pub active_quests: BTreeSet<String>,
    /// Level of the character.
    pub level: Option<u32>,
    /// `BEAR` or `USEC`.
    pub faction: Option<String>,
}

impl Progress {
    /// Loyalty level of a trader; `None` when nothing tells.
    ///
    /// The pages of the tracker work it out from the level of the character and
    /// the quests done, but its answer keeps the last value stored, often an
    /// old one: the same is done here. A part of the reputation may be missing,
    /// so this never says more than what is known.
    pub fn trader_level(&self, trader: &Trader, quests: &[Quest]) -> Option<u8> {
        let stored = self.traders.get(&trader.id).copied();
        let earned = self.level.filter(|_| !self.quests.is_empty()).map(|player| {
            let done = quests.iter().filter(|q| self.quests.contains(&q.id)).flat_map(|q| &q.reputation);
            let gained: i32 = done.filter(|(id, _)| *id == trader.id).map(|(_, r)| r).sum();
            let start = if self.edition.is_some_and(|e| e >= BONUS_EDITION) { BONUS_REPUTATION } else { 0 };
            let reputation = (start + gained).max(self.reputation.get(&trader.id).copied().unwrap_or(0));
            let reached = trader.levels.iter().filter(|l| l.player <= player && l.reputation <= reputation).map(|l| l.level);
            reached.max().unwrap_or(1).clamp(1, MAX_TRADER_LEVEL)
        });
        // The tracker leaves out the traders at level 1.
        stored.max(earned).or((!self.traders.is_empty()).then_some(1))
    }
}

/// Things that are gathered one by one, by identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub done: BTreeSet<String>,
    /// Number so far, for those not done.
    pub counts: BTreeMap<String, u32>,
}

impl Counts {
    /// How many are left out of `needed`.
    pub fn left(&self, id: &str, needed: u32) -> u32 {
        if self.done.contains(id) { 0 } else { needed.saturating_sub(self.counts.get(id).copied().unwrap_or(0)) }
    }

    pub fn state(&self, id: &str) -> State {
        if self.done.contains(id) { (0, true) } else { (self.counts.get(id).copied().unwrap_or(0), false) }
    }

    /// Replaces what is known of one of them.
    pub fn set(&mut self, id: &str, count: u32, done: bool) {
        self.done.remove(id);
        self.counts.remove(id);
        if done {
            self.done.insert(id.to_owned());
        } else if count > 0 {
            self.counts.insert(id.to_owned(), count);
        }
    }

    /// With what the player said since the tracker was read.
    pub fn correct(&mut self, steps: &Steps) {
        for (id, step) in steps {
            self.set(id, step.count, step.done);
        }
    }
}

/// How far the player says to be in an objective of a quest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub count: u32,
    pub done: bool,
    /// Date (Unix, ms): tells a choice from the one before.
    pub at: i64,
    /// What the tracker may still say without having been changed since:
    /// what it said then, and the choices before this one.
    #[serde(default)]
    pub known: Vec<State>,
}

/// Number so far and whether it is done; no number once it is.
pub type State = (u32, bool);

impl Step {
    pub fn state(&self) -> State {
        (if self.done { 0 } else { self.count }, self.done)
    }

    /// Choice made at `now`, after `before`, while the tracker says `told`.
    pub fn new(count: u32, done: bool, now: i64, before: Option<&Step>, told: State) -> Step {
        let mut known = before.map(|b| b.known.clone()).unwrap_or_default();
        for state in before.map(Step::state).into_iter().chain([told]) {
            if !known.contains(&state) {
                known.push(state);
            }
        }
        Step { count, done, at: before.map_or(now, |b| now.max(b.at + 1)), known }
    }
}

/// By objective identifier.
pub type Steps = BTreeMap<String, Step>;

/// Loyalty level by trader identifier, read on the screen of the game.
pub type SeenTraders = BTreeMap<String, u8>;

/// Corrections made by hand.
#[derive(Debug, Clone, Copy)]
pub struct Manual<'a> {
    /// Loyalty level by English trader name (`prapor`).
    pub traders: &'a BTreeMap<String, u8>,
    /// Quest identifier → completed or not.
    pub quests: &'a BTreeMap<String, bool>,
}

/// What the player can buy from the traders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buyer {
    levels: HashMap<String, u8>,
    quests: HashSet<String>,
}

impl Buyer {
    /// `None` while no trader level is known: judging the rounds as if every
    /// trader were at level 1 would tell the player to keep nearly all of them.
    /// A level set by hand comes first, then what the game showed, then the
    /// tracker.
    pub fn new(catalog: &Catalog, tracker: Option<&Progress>, seen: &SeenTraders, manual: Manual) -> Option<Buyer> {
        let quests = catalog.needs().quests();
        let level = |t: &Trader| {
            let known = manual.traders.get(&t.normalized_name).or_else(|| seen.get(&t.id)).copied();
            known.or_else(|| tracker?.trader_level(t, quests))
        };
        let levels: HashMap<String, u8> = catalog.traders().iter().filter_map(|t| Some((t.id.clone(), level(t)?))).collect();
        if levels.is_empty() {
            return None;
        }
        let mut quests: HashSet<String> = tracker.map(|p| p.quests.iter().cloned().collect()).unwrap_or_default();
        for (id, &done) in manual.quests {
            if done {
                quests.insert(id.clone());
            } else {
                quests.remove(id);
            }
        }
        Some(Buyer { levels, quests })
    }

    /// Level of a trader; 1 when only other traders are known.
    pub fn level(&self, trader_id: &str) -> u8 {
        self.levels.get(trader_id).copied().unwrap_or(1)
    }

    pub fn can_buy(&self, offer: &AmmoOffer) -> bool {
        self.level(&offer.trader_id) >= offer.level && !self.lacks_quest(offer)
    }

    /// Is the offer behind a quest that is not done?
    pub fn lacks_quest(&self, offer: &AmmoOffer) -> bool {
        offer.quest.as_ref().is_some_and(|q| !self.quests.contains(q))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LoyaltyLevel;

    /// Skier, in the season of December 2026.
    fn skier() -> Trader {
        let level = |level, player, reputation| LoyaltyLevel { level, player, reputation };
        Trader {
            id: "skier".into(),
            levels: vec![level(1, 1, 0), level(2, 7, 60), level(3, 22, 210), level(4, 38, 580)],
            ..Trader::default()
        }
    }

    #[test]
    fn a_trader_level_follows_the_quests_done() {
        let quest = |id: &str, reputation: i32| Quest {
            id: id.into(),
            reputation: vec![("skier".into(), reputation), ("prapor".into(), 500)],
            ..Quest::default()
        };
        let quests = [quest("a", 10), quest("b", 30), quest("c", 200)];
        let player = |level: u32, edition: u8, done: &[&str]| Progress {
            traders: [("skier".to_owned(), 1)].into(),
            reputation: [("skier".to_owned(), 50)].into(),
            quests: done.iter().map(|q| q.to_string()).collect(),
            level: Some(level),
            edition: Some(edition),
            ..Progress::default()
        };
        let level = |p: &Progress| p.trader_level(&skier(), &quests);
        // The answer of the tracker still says level 1 and 0.50.
        assert_eq!(level(&player(20, 6, &["a", "b"])), Some(2));
        // Without the reputation the edition starts with; too low a character.
        assert_eq!(level(&player(20, 1, &["a", "b"])), Some(1));
        assert_eq!(level(&player(6, 6, &["a", "b"])), Some(1));
        assert_eq!((level(&player(21, 6, &["a", "b", "c"])), level(&player(22, 6, &["a", "b", "c"]))), (Some(2), Some(3)));
        // A level set on the site is never lowered.
        assert_eq!(level(&Progress { traders: [("skier".to_owned(), 4)].into(), ..player(20, 6, &["a"]) }), Some(4));
    }

    #[test]
    fn a_choice_of_the_player_replaces_what_the_tracker_said() {
        let mut c = Counts { done: ["a".to_owned(), "b".into()].into(), counts: [("c".to_owned(), 2), ("d".to_owned(), 1)].into() };
        let step = |count, done| Step::new(count, done, 1, None, (0, false));
        let said = [("a", step(0, false)), ("b", step(1, false)), ("c", step(3, true)), ("d", step(0, false))];
        c.correct(&said.map(|(id, s)| (id.to_owned(), s)).into());
        assert_eq!([c.left("a", 1), c.left("b", 3), c.left("c", 3), c.left("d", 3)], [1, 2, 0, 3]);
        assert_eq!((c.done.len(), c.counts.len()), (1, 1), "nothing is known twice");
    }

    #[test]
    fn a_tracker_never_filled_in_says_nothing_of_the_traders() {
        assert_eq!(Progress { level: Some(1), ..Progress::default() }.trader_level(&skier(), &[]), None);
        let other = Progress { traders: [("prapor".to_owned(), 2)].into(), ..Progress::default() };
        assert_eq!(other.trader_level(&skier(), &[]), Some(1));
    }
}
