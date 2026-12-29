//! Progress of the player: what the traders sell to them.
//!
//! It comes from TarkovTracker, corrected by hand where the tracker is not up
//! to date. A value set by hand always wins.

use crate::ammo::AmmoOffer;
use crate::catalog::Catalog;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Highest loyalty level of a trader.
pub const MAX_TRADER_LEVEL: u8 = 4;

/// What the tracker knows about the player, for one game mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Loyalty level by trader identifier. The tracker leaves out the traders
    /// never filled in.
    pub traders: BTreeMap<String, u8>,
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
}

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
    pub fn new(catalog: &Catalog, tracker: Option<&Progress>, manual: Manual) -> Option<Buyer> {
        let mut levels: HashMap<String, u8> =
            tracker.map(|p| p.traders.iter().map(|(id, &l)| (id.clone(), l)).collect()).unwrap_or_default();
        for t in catalog.traders() {
            if let Some(&level) = manual.traders.get(&t.normalized_name) {
                levels.insert(t.id.clone(), level);
            }
        }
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
