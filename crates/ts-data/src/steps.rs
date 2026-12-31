//! Objectives of quests ticked by the player on the map.
//!
//! Each file has one writer. The map writes what the player ticks (`steps`);
//! the thread that talks to the tracker writes what became of it
//! (`receipts`). What the player said counts at once, with or without a
//! tracker, until the tracker says the same, or something else than when it
//! was ticked: it was then changed on the site, which wins.

use crate::tracker::TrackerError;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use ts_core::progress::{Step, Steps};
use ts_core::{Counts, GameMode};

/// Accepted by the tracker for so long (s), a step is no longer ours: it may
/// have been changed on the site since.
const TRUSTED_AFTER: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    /// Accepted at this date (Unix, s), not seen in the progress yet.
    Sent(i64),
    /// The progress read since says it: nothing to add to it.
    Settled,
    /// The tracker does not want it: kept here only.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Receipt {
    /// Date of the step it is about.
    at: i64,
    fate: Fate,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Receipts {
    steps: BTreeMap<String, Receipt>,
    /// Why the last sending failed.
    pub error: Option<TrackerError>,
}

fn steps_file(cache_dir: &Path, mode: GameMode) -> PathBuf {
    cache_dir.join(format!("steps_{}.json", mode.api_path()))
}

fn receipts_file(cache_dir: &Path, mode: GameMode) -> PathBuf {
    cache_dir.join(format!("steps-sent_{}.json", mode.api_path()))
}

/// `None` without the file, or when it is not readable. While the other
/// program replaces it, Windows may say that it does not exist: tried again.
fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    for wait in [2, 5, 10, 0] {
        if let Some(read) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            return Some(read);
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
    None
}

fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, path)
}

impl Receipts {
    pub fn load(cache_dir: &Path, mode: GameMode) -> Receipts {
        load(&receipts_file(cache_dir, mode)).unwrap_or_default()
    }

    pub(crate) fn save(&self, cache_dir: &Path, mode: GameMode) -> std::io::Result<()> {
        save(&receipts_file(cache_dir, mode), self)
    }

    fn fate(&self, id: &str, step: &Step) -> Option<Fate> {
        self.steps.get(id).filter(|r| r.at == step.at).map(|r| r.fate)
    }

    pub(crate) fn set(&mut self, id: &str, step: &Step, fate: Fate) {
        self.steps.insert(id.to_owned(), Receipt { at: step.at, fate });
    }

    /// Steps the tracker has not been told, oldest first.
    pub(crate) fn unsent(&self, steps: &Steps) -> Vec<(String, Step)> {
        let mut left: Vec<_> = steps.iter().filter(|(id, s)| self.fate(id, s).is_none()).map(|(id, s)| (id.clone(), s.clone())).collect();
        left.sort_by_key(|(_, s)| s.at);
        left
    }

    /// What was refused is worth another try.
    pub(crate) fn forget_refused(&mut self) -> bool {
        let before = self.steps.len();
        self.steps.retain(|_, r| r.fate != Fate::Refused);
        self.steps.len() != before
    }

    /// The progress was asked for at `now` (ms): what it says already is not
    /// ours any more, nor what was changed on the site. Whether something
    /// changed.
    pub(crate) fn settle(&mut self, steps: &Steps, read: &Counts, now: i64) -> bool {
        let before = self.clone();
        // The steps that are gone need no receipt.
        self.steps.retain(|id, _| steps.contains_key(id));
        for (id, step) in steps {
            let fate = self.fate(id, step);
            // Ticked since the progress was asked for: it does not know.
            if fate == Some(Fate::Settled) || step.at > now {
                continue;
            }
            let state = read.state(id);
            // Without a tracker at the time, only what it never said is safe.
            let moved = !step.known.contains(&state) && (state != (0, false) || !step.known.is_empty());
            let old = matches!(fate, Some(Fate::Sent(since)) if now / 1000 - since >= TRUSTED_AFTER);
            if state == step.state() || moved || old {
                self.set(id, step, Fate::Settled);
            }
        }
        *self != before
    }
}

/// What the player ticked, as written by the map; `None` when it cannot be
/// read, or was never written.
pub fn read(cache_dir: &Path, mode: GameMode) -> Option<Steps> {
    load(&steps_file(cache_dir, mode))
}

/// Writes them, without those the tracker has. Only the map does it.
pub fn write(cache_dir: &Path, mode: GameMode, steps: &mut Steps) -> std::io::Result<()> {
    let receipts = Receipts::load(cache_dir, mode);
    steps.retain(|id, step| receipts.fate(id, step) != Some(Fate::Settled));
    save(&steps_file(cache_dir, mode), steps)
}

/// What the tracker does not say yet. Read before its progress: a step settled
/// in between is then in the progress.
pub fn unsettled(cache_dir: &Path, mode: GameMode) -> Steps {
    let mut steps = read(cache_dir, mode).unwrap_or_default();
    if !steps.is_empty() {
        let receipts = Receipts::load(cache_dir, mode);
        steps.retain(|id, step| receipts.fate(id, step) != Some(Fate::Settled));
    }
    steps
}

/// Files that change what is known of the objectives.
pub fn files(cache_dir: &Path, mode: GameMode) -> [PathBuf; 3] {
    [steps_file(cache_dir, mode), receipts_file(cache_dir, mode), crate::TrackerState::path(cache_dir, mode)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(count: u32, done: bool, at: i64) -> Step {
        Step::new(count, done, at, None, (0, false))
    }

    #[test]
    fn a_step_counts_until_the_tracker_says_the_same() {
        let dir = std::env::temp_dir().join(format!("ts-steps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mode = GameMode::Season;
        let mut steps = Steps::from([("a".into(), step(1, true, 20)), ("b".into(), step(2, false, 10))]);
        write(&dir, mode, &mut steps).unwrap();
        assert_eq!(unsettled(&dir, mode), steps);
        let mut receipts = Receipts::load(&dir, mode);
        assert_eq!(receipts.unsent(&steps).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        for (id, s) in receipts.unsent(&steps) {
            receipts.set(&id, &s, Fate::Sent(100));
        }
        assert!(receipts.unsent(&steps).is_empty());
        // The answer of the tracker is late for one of them.
        let mut read = Counts::default();
        read.set("a", 1, true);
        assert!(receipts.settle(&steps, &read, 101_000));
        receipts.save(&dir, mode).unwrap();
        assert_eq!(unsettled(&dir, mode).into_keys().collect::<Vec<_>>(), ["b"]);
        assert!(!receipts.settle(&steps, &read, 102_000));
        assert!(receipts.settle(&steps, &read, (100 + TRUSTED_AFTER) * 1000), "changed on the site since");
        // Ticked again: another choice.
        steps.insert("a".into(), step(0, false, 30));
        assert_eq!(receipts.unsent(&steps), [("a".to_owned(), step(0, false, 30))]);
        receipts.save(&dir, mode).unwrap();
        write(&dir, mode, &mut steps).unwrap();
        assert_eq!(super::read(&dir, mode).unwrap().into_keys().collect::<Vec<_>>(), ["a"], "the settled one is gone");
        receipts.settle(&steps, &Counts::default(), 29);
        assert_eq!(receipts.unsent(&steps).len(), 1, "asked before the click: it says nothing of it");
        receipts.settle(&steps, &Counts::default(), 200);
        assert!(receipts.unsent(&steps).is_empty(), "it says so already");
        assert_eq!(receipts.steps.len(), 1);
        assert!(unsettled(&dir, GameMode::Pve).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_changed_on_the_site_is_not_written_over() {
        let says = |count, done| {
            let mut c = Counts::default();
            c.set("a", count, done);
            c
        };
        // Whether the step still counts once the tracker says this.
        let holds = |step: &Step, read: &Counts, fate: Option<Fate>| {
            let steps = Steps::from([("a".into(), step.clone())]);
            let mut receipts = Receipts::default();
            if let Some(fate) = fate {
                receipts.set("a", step, fate);
            }
            receipts.settle(&steps, read, 1000);
            receipts.fate("a", step) != Some(Fate::Settled)
        };
        // One of three, never sent: then all three on the site.
        let one = step(1, false, 10);
        for fate in [None, Some(Fate::Refused), Some(Fate::Sent(0))] {
            assert!(holds(&one, &says(0, false), fate), "nothing new there");
            assert!(!holds(&one, &says(3, true), fate) && !holds(&one, &says(1, false), fate));
        }
        // Two clicks: the tracker may only know the first.
        let two = Step::new(2, false, 5, Some(&one), (0, false));
        assert_eq!(two.at, 11, "always after the one before");
        assert!(holds(&two, &says(1, false), None) && holds(&two, &says(0, false), None) && !holds(&two, &says(3, true), None));
        // Taken back, then a new season on the site.
        let back = Step::new(1, false, 20, None, (0, true));
        assert!(holds(&back, &says(0, true), None) && !holds(&back, &says(0, false), None));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_one() {
        let dir = std::env::temp_dir().join(format!("ts-steps-none-{}", std::process::id()));
        assert_eq!(read(&dir, GameMode::Season), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(steps_file(&dir, GameMode::Season), "{").unwrap();
        assert_eq!(read(&dir, GameMode::Season), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
