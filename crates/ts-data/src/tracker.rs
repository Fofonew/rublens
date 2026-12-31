//! Progress of the player, read from TarkovTracker (`api.tarkovtracker.org`).
//!
//! A thread reads the progress of the current game mode at regular intervals
//! and stores what is useful in the cache folder, without the name of the
//! player: it stays available offline, and the settings window, which is
//! another process, shows it.
//!
//! The same thread tells the tracker the objectives ticked on the map (see
//! [`crate::steps`]).

use crate::raw::hundredths;
use crate::source::HttpSource;
use crate::steps::{self, Fate, Receipts};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ts_core::progress::{MAX_TRADER_LEVEL, Step};
use ts_core::{Counts, GameMode, Progress};

/// Station of the Intelligence Center: its levels are the modules
/// `<station>-1` to `<station>-3`.
const INTEL_CENTER: &str = "5d484fdf654e7600691aadf8";
/// What is kept of an answer. Increment it when more is: an unchanged answer
/// would otherwise never fill the new fields.
const STATE_FORMAT: u32 = 4;
/// Clicks that follow each other are sent at once: the tracker takes 100
/// writes a day.
const QUIET: Duration = Duration::from_secs(3);
/// Objectives without an answer before the others are left for later.
const MAX_ERRORS: u32 = 3;
/// Longest wait after failures.
const MAX_BACKOFF: Duration = Duration::from_secs(3600);

/// Why the last read failed, for the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerError {
    /// Unknown or revoked token, or one without the right to read.
    Token,
    /// Daily quota reached.
    Quota,
    /// No answer, or not the expected one.
    Unavailable,
}

/// Last known progress in one mode, as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackerState {
    pub progress: Option<Progress>,
    /// Date (Unix, s) of the last successful read.
    pub read_at: Option<i64>,
    pub error: Option<TrackerError>,
    etag: Option<String>,
    /// Fingerprint of the token used: the progress of another token is dropped.
    token: u64,
    format: u32,
}

impl TrackerState {
    pub fn path(cache_dir: &Path, mode: GameMode) -> PathBuf {
        cache_dir.join(format!("progress_{}.json", mode.api_path()))
    }

    /// What is stored for this token; empty if there is nothing.
    pub fn load(cache_dir: &Path, mode: GameMode, token: Option<&str>) -> TrackerState {
        let Some(token) = token.map(fingerprint) else { return TrackerState::default() };
        std::fs::read(Self::path(cache_dir, mode))
            .ok()
            .and_then(|b| serde_json::from_slice::<TrackerState>(&b).ok())
            .filter(|s| s.token == token)
            .map(|s| TrackerState { etag: s.etag.filter(|_| s.format == STATE_FORMAT), format: STATE_FORMAT, ..s })
            .unwrap_or(TrackerState { token, format: STATE_FORMAT, ..TrackerState::default() })
    }

    /// Was it read with this token?
    pub fn is_from(&self, token: Option<&str>) -> bool {
        token.is_some_and(|t| fingerprint(t) == self.token)
    }

    fn save(&self, cache_dir: &Path, mode: GameMode) -> std::io::Result<()> {
        std::fs::create_dir_all(cache_dir)?;
        let path = Self::path(cache_dir, mode);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, &path)
    }

    /// Takes the answer of the tracker into account. A failure keeps the
    /// progress already known.
    fn update(&mut self, answer: Answer, now: i64) {
        self.error = match answer {
            Answer::Progress(progress, etag) => {
                self.progress = Some(*progress);
                self.etag = etag;
                self.read_at = Some(now);
                None
            }
            Answer::NotModified => {
                self.read_at = Some(now);
                None
            }
            Answer::Failed(e) => Some(e),
        };
    }
}

/// FNV-1a: tells two tokens apart, without storing them a second time.
fn fingerprint(token: &str) -> u64 {
    token.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

#[derive(Debug, PartialEq)]
enum Answer {
    Progress(Box<Progress>, Option<String>),
    NotModified,
    Failed(TrackerError),
}

#[derive(Clone, PartialEq, Eq)]
pub struct TrackerConfig {
    pub mode: GameMode,
    /// `None`: nothing is read.
    pub token: Option<String>,
    /// Tokens of the other modes: read once, to know whether they work.
    pub others: Vec<(GameMode, String)>,
    pub base_url: String,
    pub interval: Duration,
    pub timeout: Duration,
    /// Tell the tracker what is ticked on the map.
    pub send: bool,
}

/// Least time between two reads asked for by hand.
const MIN_GAP: Duration = Duration::from_secs(15);

enum Order {
    Config(TrackerConfig),
    Refresh,
    Steps,
}

/// Reads the progress in the background. The thread sleeps while the active mode
/// has no token.
pub struct TrackerService {
    config: TrackerConfig,
    tx: Sender<Order>,
    events: Receiver<(GameMode, TrackerState)>,
}

impl TrackerService {
    pub fn start(config: TrackerConfig, cache_dir: PathBuf) -> TrackerService {
        let (tx, rx) = unbounded();
        let (event_tx, events) = unbounded();
        let first = config.clone();
        let spawned = std::thread::Builder::new().name("ts-tracker".into()).spawn(move || worker(first, &cache_dir, &rx, &event_tx));
        if let Err(e) = spawned {
            tracing::warn!("TarkovTracker unavailable: {e}");
        }
        TrackerService { config, tx, events }
    }

    /// New settings: read again at once if they changed.
    pub fn set(&mut self, config: TrackerConfig) {
        if config != self.config {
            self.config = config.clone();
            let _ = self.tx.send(Order::Config(config));
        }
    }

    /// Reads again without waiting for the interval.
    pub fn refresh_now(&self) {
        let _ = self.tx.send(Order::Refresh);
    }

    /// Objectives were ticked on the map.
    pub fn steps_changed(&self) {
        let _ = self.tx.send(Order::Steps);
    }

    /// State after each read.
    pub fn events(&self) -> &Receiver<(GameMode, TrackerState)> {
        &self.events
    }
}

fn worker(mut config: TrackerConfig, cache_dir: &Path, rx: &Receiver<Order>, events: &Sender<(GameMode, TrackerState)>) {
    let mut failures = 0;
    let mut next = Instant::now();
    let mut last: Option<Instant> = None;
    // Read the other tokens that failed again.
    let mut retry = false;
    // Next sending: those left from the last time first.
    let mut sending = Some(Instant::now());
    let mut refused = 0;
    loop {
        // The active mode goes first.
        if config.token.is_none() || next > Instant::now() {
            let again = std::mem::take(&mut retry);
            for (mode, token) in &config.others {
                let state = TrackerState::load(cache_dir, *mode, Some(token));
                let unknown = state.read_at.is_none() && state.error.is_none();
                if (unknown || (again && state.error.is_some())) && read(&config, *mode, token, cache_dir, events).is_none() {
                    return;
                }
            }
        }
        let received = match &config.token {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(_) => {
                let until = sending.filter(|_| config.send).map_or(next, |s| s.min(next));
                rx.recv_timeout(until.saturating_duration_since(Instant::now()))
            }
        };
        match received {
            Ok(Order::Refresh) => {
                next = asked(next, last, Instant::now());
                retry = true;
                try_refused(cache_dir, config.mode);
                (sending, refused) = (Some(Instant::now()), 0);
                continue;
            }
            Ok(Order::Steps) => {
                // A tracker that does not answer is left alone.
                if refused == 0 {
                    sending = Some(Instant::now() + QUIET);
                }
                continue;
            }
            Ok(Order::Config(new)) => {
                if new.base_url != config.base_url {
                    try_refused(cache_dir, new.mode);
                }
                config = new;
                failures = 0;
                next = Instant::now();
                (sending, refused) = (Some(Instant::now()), 0);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let Some(token) = &config.token else { continue };
        if config.send && sending.is_some_and(|s| s <= Instant::now()) {
            // What the site says now comes first: it may have been changed
            // there, or the token may be another one.
            if unsent(cache_dir, config.mode) {
                let Some(good) = read(&config, config.mode, token, cache_dir, events) else { return };
                failures = if good { 0 } else { failures + 1 };
                last = Some(Instant::now());
                next = Instant::now() + delay(config.interval, failures);
                if !good {
                    let mut receipts = Receipts::load(cache_dir, config.mode);
                    receipts.error = TrackerState::load(cache_dir, config.mode, Some(token)).error;
                    keep(&receipts, cache_dir, config.mode);
                    refused += 1;
                    sending = Some(Instant::now() + delay(config.interval, refused - 1));
                    continue;
                }
            }
            let (sent, good) = send(&config, token, cache_dir);
            refused = if good { 0 } else { refused + 1 };
            sending = (!good).then(|| Instant::now() + delay(config.interval, refused - 1));
            if sent {
                next = asked(next, last, Instant::now());
            }
            if next > Instant::now() {
                continue;
            }
        }
        let Some(good) = read(&config, config.mode, token, cache_dir, events) else { return };
        failures = if good { 0 } else { failures + 1 };
        last = Some(Instant::now());
        next = Instant::now() + delay(config.interval, failures);
    }
}

/// Reads and stores the progress of a mode. Whether it worked; `None` once
/// nobody listens any more.
fn read(config: &TrackerConfig, mode: GameMode, token: &str, cache_dir: &Path, events: &Sender<(GameMode, TrackerState)>) -> Option<bool> {
    let mut state = TrackerState::load(cache_dir, mode, Some(token));
    let asked_at = ts_core::time::now_unix_ms();
    state.update(fetch(config, token, state.etag.as_deref()), ts_core::time::now_unix());
    match state.error {
        None => tracing::info!("TarkovTracker: progress read ({mode})"),
        Some(e) => tracing::warn!("TarkovTracker: {e:?} ({mode})"),
    }
    if let Err(e) = state.save(cache_dir, mode) {
        tracing::warn!("progress not stored: {e}");
    }
    let good = state.error.is_none();
    if let Some(progress) = state.progress.as_ref().filter(|_| good)
        && let Some(steps) = steps::read(cache_dir, mode)
    {
        let mut receipts = Receipts::load(cache_dir, mode);
        if receipts.settle(&steps, &progress.objectives, asked_at) {
            keep(&receipts, cache_dir, mode);
        }
    }
    events.send((mode, state)).ok().map(|()| good)
}

fn keep(receipts: &Receipts, cache_dir: &Path, mode: GameMode) {
    if let Err(e) = receipts.save(cache_dir, mode) {
        tracing::warn!("receipts of the tracker not stored: {e}");
    }
}

fn unsent(cache_dir: &Path, mode: GameMode) -> bool {
    steps::read(cache_dir, mode).is_some_and(|s| !Receipts::load(cache_dir, mode).unsent(&s).is_empty())
}

fn try_refused(cache_dir: &Path, mode: GameMode) {
    let mut receipts = Receipts::load(cache_dir, mode);
    if receipts.forget_refused() {
        keep(&receipts, cache_dir, mode);
    }
}

/// Tells the tracker what was ticked since the last time. Whether it took
/// something, and whether nothing is left.
fn send(config: &TrackerConfig, token: &str, cache_dir: &Path) -> (bool, bool) {
    let mut receipts = Receipts::load(cache_dir, config.mode);
    let (mut sent, mut error, mut errors) = (false, None, 0);
    let unsent = receipts.unsent(&steps::read(cache_dir, config.mode).unwrap_or_default());
    if unsent.is_empty() && receipts.error.is_none() {
        return (false, true);
    }
    for (id, step) in unsent {
        match post(config, token, &id, &step) {
            Ok(fate) => {
                sent |= matches!(fate, Fate::Sent(_));
                receipts.set(&id, &step, fate);
                keep(&receipts, cache_dir, config.mode);
            }
            Err(e) => {
                tracing::warn!("TarkovTracker: objectives not sent: {e:?} ({})", config.mode);
                error = Some(e);
                errors += 1;
                // One it cannot take must not hold the others back.
                if e != TrackerError::Unavailable || errors == MAX_ERRORS {
                    break;
                }
            }
        }
    }
    if sent {
        tracing::info!("TarkovTracker: objectives sent ({})", config.mode);
    }
    if receipts.error != error {
        receipts.error = error;
        keep(&receipts, cache_dir, config.mode);
    }
    (sent, error.is_none())
}

fn body(step: &Step) -> String {
    let state = if step.done { "completed" } else { "uncompleted" };
    format!(r#"{{"state":"{state}","count":{}}}"#, step.count)
}

/// What an answer to a step means. An error is worth another try later.
fn fate(status: u16, now: i64) -> Result<Fate, TrackerError> {
    match status {
        200..=299 => Ok(Fate::Sent(now)),
        // Objective it does not know, or a value it does not take.
        400 | 404 | 422 => Ok(Fate::Refused),
        401 | 403 => Err(TrackerError::Token),
        429 => Err(TrackerError::Quota),
        // 409: no writing between two seasons.
        _ => Err(TrackerError::Unavailable),
    }
}

fn post(config: &TrackerConfig, token: &str, id: &str, step: &Step) -> Result<Fate, TrackerError> {
    // It goes in the address.
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Ok(Fate::Refused);
    }
    let url = format!("{}/progress/task/objective/{id}", config.base_url);
    let agent = HttpSource::agent(config.timeout, &crate::default_user_agent());
    let request = agent.post(&url).header("Authorization", format!("Bearer {token}")).header("Content-Type", "application/json");
    let answer = request.send(body(step)).map_err(|e| {
        tracing::debug!("TarkovTracker: {e}");
        TrackerError::Unavailable
    })?;
    fate(answer.status().as_u16(), ts_core::time::now_unix())
}

/// Time of the next read once one is asked for: now, but not in a burst.
fn asked(next: Instant, last: Option<Instant>, now: Instant) -> Instant {
    next.min(last.map_or(now, |l| now.max(l + MIN_GAP)))
}

fn delay(interval: Duration, failures: u32) -> Duration {
    interval.saturating_mul(1 << failures.min(10)).min(MAX_BACKOFF.max(interval))
}

fn fetch(config: &TrackerConfig, token: &str, etag: Option<&str>) -> Answer {
    let url = format!("{}/progress", config.base_url);
    let agent = HttpSource::agent(config.timeout, &crate::default_user_agent());
    let mut req = agent.get(&url).header("Authorization", format!("Bearer {token}"));
    if let Some(etag) = etag {
        req = req.header("If-None-Match", etag);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("TarkovTracker: {e}");
            return Answer::Failed(TrackerError::Unavailable);
        }
    };
    match resp.status().as_u16() {
        200 => {
            let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
            let body = resp.into_body().into_with_config().limit(16 * 1024 * 1024).reader();
            match serde_json::from_reader::<_, RawAnswer>(body) {
                Ok(raw) => Answer::Progress(Box::new(raw.data.into_progress()), etag),
                Err(e) => {
                    tracing::warn!("TarkovTracker: unexpected answer: {e}");
                    Answer::Failed(TrackerError::Unavailable)
                }
            }
        }
        304 => Answer::NotModified,
        401 | 403 => Answer::Failed(TrackerError::Token),
        429 => Answer::Failed(TrackerError::Quota),
        status => {
            tracing::debug!("TarkovTracker: HTTP {status}");
            Answer::Failed(TrackerError::Unavailable)
        }
    }
}

#[derive(Deserialize)]
struct RawAnswer {
    data: RawProgress,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProgress {
    #[serde(default)]
    tasks_progress: Vec<RawDone>,
    #[serde(default)]
    hideout_modules_progress: Vec<RawDone>,
    #[serde(default)]
    traders_progress: Vec<RawTrader>,
    #[serde(default)]
    task_objectives_progress: Vec<RawDone>,
    #[serde(default)]
    hideout_parts_progress: Vec<RawDone>,
    #[serde(default)]
    pmc_faction: Option<String>,
    #[serde(default)]
    player_level: Option<f64>,
    #[serde(default)]
    game_edition: Option<f64>,
}

#[derive(Deserialize)]
struct RawDone {
    id: String,
    #[serde(default)]
    complete: bool,
    /// A failed quest may be marked complete too: it unlocks nothing.
    #[serde(default)]
    failed: bool,
    /// Closed by another choice.
    #[serde(default)]
    invalid: bool,
    #[serde(default)]
    active: Option<bool>,
    /// Items so far, when it takes several.
    #[serde(default)]
    count: Option<f64>,
}

#[derive(Deserialize)]
struct RawTrader {
    id: String,
    /// Lenient: an odd value must not lose the rest of the answer.
    #[serde(default)]
    level: Option<f64>,
    #[serde(default)]
    reputation: Option<f64>,
}

impl RawProgress {
    fn into_progress(self) -> Progress {
        let done = |v: Vec<RawDone>| -> BTreeSet<String> { v.into_iter().filter(|d| d.complete && !d.failed).map(|d| d.id).collect() };
        let modules = done(self.hideout_modules_progress);
        let level = |id: &String| id.strip_prefix(INTEL_CENTER)?.strip_prefix('-')?.parse::<u8>().ok();
        // Without a single module, the hideout was never filled in: level 0
        // would be a guess.
        let intel_center_level = (!modules.is_empty()).then(|| modules.iter().filter_map(level).max().unwrap_or(0).min(3));
        let reputation = self.traders_progress.iter().filter_map(|t| Some((t.id.clone(), hundredths(t.reputation?)))).collect();
        let traders: BTreeMap<_, _> =
            self.traders_progress.into_iter().filter_map(|t| Some((t.id, (t.level? as u8).clamp(1, MAX_TRADER_LEVEL)))).collect();
        let counts = |v: Vec<RawDone>| {
            let counts = v.iter().filter(|d| !d.complete).filter_map(|d| Some((d.id.clone(), d.count? as u32))).collect();
            Counts { counts, done: v.into_iter().filter(|d| d.complete || d.invalid).map(|d| d.id).collect() }
        };
        let closed_quests = self.tasks_progress.iter().filter(|d| d.failed || d.invalid).map(|d| d.id.clone()).collect();
        let active_quests = self.tasks_progress.iter().filter(|d| d.active == Some(true) && !d.complete).map(|d| d.id.clone()).collect();
        Progress {
            traders,
            reputation,
            edition: self.game_edition.map(|e| e as u8),
            quests: done(self.tasks_progress),
            intel_center_level,
            closed_quests,
            objectives: counts(self.task_objectives_progress),
            modules,
            parts: counts(self.hideout_parts_progress),
            active_quests,
            level: self.player_level.map(|l| l as u32),
            faction: self.pmc_faction,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Progress {
        serde_json::from_str::<RawAnswer>(json).unwrap().data.into_progress()
    }

    #[test]
    fn a_read_asked_for_comes_at_once_but_not_in_a_burst() {
        let now = Instant::now();
        let later = now + Duration::from_secs(300);
        assert_eq!(asked(later, None, now), now);
        assert_eq!(asked(later, now.checked_sub(MIN_GAP * 2), now), now);
        assert_eq!(asked(later, Some(now), now), now + MIN_GAP);
        // Never later than what was planned.
        assert_eq!(asked(now, Some(now), now), now);
    }

    #[test]
    fn reads_the_answer_of_the_tracker() {
        let p = parse(
            r#"{"success": true, "data": {
                "tasksProgress": [{"id": "q1", "complete": true}, {"id": "q2", "complete": false, "active": true},
                                  {"id": "q3", "complete": true, "failed": true}],
                "taskObjectivesProgress": [{"id": "o1", "complete": true, "count": 3}, {"id": "o2", "complete": false, "count": 2}],
                "hideoutPartsProgress": [{"id": "p1", "complete": false, "count": 4}, {"id": "p2", "complete": true}],
                "hideoutModulesProgress": [{"id": "5d484fdf654e7600691aadf8-1", "complete": true},
                    {"id": "5d484fdf654e7600691aadf8-2", "complete": true}, {"id": "5d484fdf654e7600691aadf8-3", "complete": false}],
                "tradersProgress": [{"id": "54cb", "level": 2, "reputation": 0.35}, {"id": "odd", "level": 9.0, "reputation": 1}, {"id": "null", "level": null}],
                "displayName": "Someone", "userId": "u", "playerLevel": 10, "gameEdition": 1, "pmcFaction": "USEC"}, "meta": {}}"#,
        );
        assert_eq!(p.quests, ["q1".to_owned()].into());
        assert_eq!(p.traders, [("54cb".to_owned(), 2), ("odd".to_owned(), 4)].into());
        assert_eq!((p.reputation.get("54cb"), p.reputation.get("null"), p.edition), (Some(&35), None, Some(1)));
        assert_eq!(p.intel_center_level, Some(2));
        assert_eq!((p.level, p.active_quests), (Some(10), ["q2".to_owned()].into()));
        assert_eq!((p.closed_quests, p.faction), (["q3".to_owned()].into(), Some("USEC".into())));
        assert_eq!((p.objectives.left("o1", 3), p.objectives.left("o2", 5), p.objectives.left("o3", 1)), (0, 3, 1));
        assert_eq!((p.parts.left("p1", 5), p.parts.left("p2", 5), p.modules.len()), (1, 0, 2));
        // Hideout filled in without the Intelligence Center, or not at all.
        assert_eq!(parse(r#"{"data": {"hideoutModulesProgress": [{"id": "x-1", "complete": true}]}}"#).intel_center_level, Some(0));
        assert_eq!(parse(r#"{"data": {}}"#), Progress::default());
    }

    #[test]
    fn a_failure_keeps_the_progress_and_another_token_drops_it() {
        let dir = std::env::temp_dir().join(format!("ts-tracker-{}", std::process::id()));
        let mode = GameMode::Regular;
        let progress = Progress { intel_center_level: Some(1), ..Progress::default() };
        let mut s = TrackerState::load(&dir, mode, Some("PVP_a"));
        s.update(Answer::Progress(Box::new(progress.clone()), Some("e".into())), 10);
        s.update(Answer::Failed(TrackerError::Unavailable), 20);
        s.save(&dir, mode).unwrap();
        let stored = std::fs::read_to_string(TrackerState::path(&dir, mode)).unwrap();
        assert!(!stored.contains("PVP_a"));
        let back = TrackerState::load(&dir, mode, Some("PVP_a"));
        assert_eq!((back.progress.as_ref(), back.read_at, back.error), (Some(&progress), Some(10), Some(TrackerError::Unavailable)));
        assert_eq!(TrackerState::load(&dir, mode, Some("PVP_b")).progress, None);
        assert_eq!(TrackerState::load(&dir, mode, None).progress, None);
        assert_eq!(TrackerState::load(&dir, GameMode::Pve, Some("PVP_a")).progress, None);
        // Stored by an older version: asked for in full again.
        assert!(back.etag.is_some());
        std::fs::write(TrackerState::path(&dir, mode), stored.replace(&format!("\"format\":{STATE_FORMAT}"), "\"format\":2")).unwrap();
        let old = TrackerState::load(&dir, mode, Some("PVP_a"));
        assert_eq!((old.progress, old.etag), (Some(progress), None));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Real call: `cargo test -p ts-data refused_token -- --ignored`.
    #[test]
    #[ignore = "network"]
    fn refused_token() {
        let secs = Duration::from_secs;
        let base_url = "https://api.tarkovtracker.org".to_owned();
        let config = TrackerConfig {
            mode: GameMode::Regular,
            token: None,
            others: vec![],
            base_url,
            interval: secs(300),
            timeout: secs(15),
            send: false,
        };
        assert_eq!(fetch(&config, "PVP_not_a_real_token", None), Answer::Failed(TrackerError::Token));
        let nowhere = TrackerConfig { base_url: "https://localhost:9".into(), ..config };
        assert_eq!(fetch(&nowhere, "PVP_x", None), Answer::Failed(TrackerError::Unavailable));
    }

    /// Real call: `RUBLENS_TRACKER_TOKEN=<token> cargo test -p ts-data
    /// real_progress -- --ignored --nocapture`. Prints how many to keep, by item.
    #[test]
    #[ignore = "network, needs a token"]
    fn real_progress() {
        use ts_core::needs::{NeedMode, total};
        let token = std::env::var("RUBLENS_TRACKER_TOKEN").expect("RUBLENS_TRACKER_TOKEN");
        let mode = if token.starts_with("SZN_") { GameMode::Season } else { GameMode::Regular };
        let secs = Duration::from_secs;
        let config = TrackerConfig {
            mode,
            token: None,
            others: vec![],
            base_url: "https://api.tarkovtracker.org".into(),
            interval: secs(300),
            timeout: secs(15),
            send: false,
        };
        let Answer::Progress(progress, ..) = fetch(&config, &token, None) else { panic!("no progress") };
        println!(
            "{mode:?}: {} quests done, {} closed, {} objectives, {} hideout levels, {} parts",
            progress.quests.len(),
            progress.closed_quests.len(),
            progress.objectives.done.len(),
            progress.modules.len(),
            progress.parts.done.len()
        );
        let dir = std::env::temp_dir().join(format!("rublens-real-progress-{}", std::process::id()));
        let source = std::sync::Arc::new(crate::HttpSource::new("https://localhost:9", secs(1), "test"));
        let catalog = crate::Loader::new(source, crate::DiskCache::new(dir)).load_local(mode, ts_core::Locale::En).expect("snapshot");
        for t in catalog.traders().iter().filter(|t| t.pays_by_level()) {
            let stored = (progress.traders.get(&t.id), progress.reputation.get(&t.id));
            println!("{}: stored {stored:?}, level {:?}", t.normalized_name, progress.trader_level(t, catalog.needs().quests()));
        }
        for name in ["Spark plug", "Bolts", "Salewa first aid kit", "Dorm room 206 key", "Gas analyzer", "CPU fan"] {
            let Some(item) = catalog.items().iter().find(|i| i.name == name) else { continue };
            let count = |m| {
                let p = Some(&*progress);
                (
                    total(&catalog.needs().for_hideout(&item.id, m, p)),
                    total(&catalog.needs().for_quests(&item.id, m, p, &Default::default())),
                )
            };
            println!("{name}: hideout, quests: all {:?}, to keep {:?}", count(NeedMode::Always), count(NeedMode::Tracker));
        }
    }

    #[test]
    fn the_tokens_of_the_other_modes_are_checked_once() {
        let dir = std::env::temp_dir().join(format!("ts-tracker-others-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let secs = Duration::from_secs;
        let config = TrackerConfig {
            mode: GameMode::Regular,
            token: None,
            others: vec![(GameMode::Pve, "PVE_a".into()), (GameMode::Season, "SZN_a".into())],
            base_url: "https://127.0.0.1:9".into(),
            interval: secs(300),
            timeout: secs(5),
            send: false,
        };
        let service = TrackerService::start(config, dir.clone());
        let next = |wait| service.events().recv_timeout(wait).ok().map(|(mode, state)| (mode, state.error));
        let failed = Some(TrackerError::Unavailable);
        let both = [Some((GameMode::Pve, failed)), Some((GameMode::Season, failed))];
        assert_eq!([next(secs(20)), next(secs(20))], both);
        assert_eq!(next(Duration::from_millis(300)), None, "not in a loop");
        service.refresh_now();
        assert_eq!([next(secs(20)), next(secs(20))], both, "again when asked for");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_ticked_is_told_and_kept_when_nobody_answers() {
        let step = |count, done| Step::new(count, done, 1, None, (0, false));
        assert_eq!(body(&step(3, true)), r#"{"state":"completed","count":3}"#);
        assert_eq!(body(&step(1, false)), r#"{"state":"uncompleted","count":1}"#);
        assert_eq!([200, 400, 404].map(|s| fate(s, 5)), [Ok(Fate::Sent(5)), Ok(Fate::Refused), Ok(Fate::Refused)]);
        let errors = [TrackerError::Token, TrackerError::Unavailable, TrackerError::Quota, TrackerError::Unavailable];
        assert_eq!([403, 409, 429, 500].map(|s| fate(s, 5)), errors.map(Err), "tried again");

        let dir = std::env::temp_dir().join(format!("ts-tracker-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mode = GameMode::Regular;
        let config = TrackerConfig {
            mode,
            token: Some("PVP_a".into()),
            others: vec![],
            base_url: "https://127.0.0.1:9".into(),
            interval: Duration::from_secs(300),
            timeout: Duration::from_secs(5),
            send: true,
        };
        assert_eq!(send(&config, "PVP_a", &dir), (false, true), "nothing to say");
        let mut steps = ts_core::progress::Steps::from([("o1".into(), step(1, true)), ("../x".into(), Step { at: 0, ..step(1, true) })]);
        steps::write(&dir, mode, &mut steps).unwrap();
        assert_eq!(send(&config, "PVP_a", &dir), (false, false));
        let receipts = Receipts::load(&dir, mode);
        assert_eq!(receipts.error, Some(TrackerError::Unavailable));
        assert_eq!(receipts.unsent(&steps).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["o1"], "the other is no identifier");
        assert_eq!(steps::unsettled(&dir, mode).len(), 2, "both count for the player");
        assert!(unsent(&dir, mode) && !unsent(&dir, GameMode::Pve));
        try_refused(&dir, mode);
        assert_eq!(Receipts::load(&dir, mode).unsent(&steps).len(), 2, "asked again by hand");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failures_space_out_the_reads() {
        let i = Duration::from_secs(300);
        assert_eq!(delay(i, 0), i);
        assert_eq!(delay(i, 1), i * 2);
        assert_eq!(delay(i, 30), MAX_BACKOFF);
        assert_eq!(delay(MAX_BACKOFF * 2, 3), MAX_BACKOFF * 2);
    }
}
