//! Automatic scan: **when** to read the screen.
//!
//! Pure logic (no system call): the application gives it the cursor position
//! at regular intervals and runs the reads it asks for. Nothing is read while
//! the cursor moves. Once it is still, a first read happens after `rest`, then
//! new attempts every `retry` while nothing is found (for at most `search`).
//! Once the item is found, a check every `confirm` detects a change without
//! movement (mouse wheel, item moved), for at most `hold`.

use std::time::{Duration, Instant};
use ts_platform::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoTiming {
    pub rest: Duration,
    pub retry: Duration,
    pub search: Duration,
    pub confirm: Duration,
    pub hold: Duration,
    /// Movement (pixels) below which the cursor counts as still.
    pub tolerance: i32,
}

impl Default for AutoTiming {
    fn default() -> Self {
        AutoTiming {
            rest: Duration::from_millis(150),
            retry: Duration::from_millis(100),
            search: Duration::from_millis(2500),
            confirm: Duration::from_millis(400),
            hold: Duration::from_secs(20),
            tolerance: 2,
        }
    }
}

/// Decision for one cursor sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Read the screen now, then call [`Dwell::probed`].
    Probe,
}

/// Tracks whether the cursor is still.
#[derive(Debug, Clone)]
pub struct Dwell {
    timing: AutoTiming,
    last: Option<Point>,
    still_since: Option<Instant>,
    found_since: Option<Instant>,
    next: Option<Instant>,
}

impl Dwell {
    pub fn new(timing: AutoTiming) -> Self {
        Dwell { timing, last: None, still_since: None, found_since: None, next: None }
    }

    pub fn timing(&self) -> AutoTiming {
        self.timing
    }

    /// Reading is not possible (game in the background, raid, button held):
    /// everything starts over at the next cursor stop.
    pub fn away(&mut self) {
        self.last = None;
        self.still_since = None;
        self.found_since = None;
        self.next = None;
    }

    /// New cursor sample.
    pub fn observe(&mut self, now: Instant, cursor: Point) -> Step {
        let t = self.timing.tolerance;
        let moved = self.last.is_none_or(|p| (p.x - cursor.x).abs() > t || (p.y - cursor.y).abs() > t);
        self.last = Some(cursor);
        if moved {
            self.still_since = Some(now);
            self.found_since = None;
            self.next = Some(now + self.timing.rest);
            return Step::Wait;
        }
        match self.next {
            Some(at) if now >= at => Step::Probe,
            _ => Step::Wait,
        }
    }

    /// Result of the requested read: was an item found?
    pub fn probed(&mut self, now: Instant, found: bool) {
        let timing = self.timing;
        if found {
            let since = *self.found_since.get_or_insert(now);
            self.next = (now - since < timing.hold).then(|| now + timing.confirm);
            return;
        }
        if self.found_since.take().is_some() {
            // The item disappeared without movement: search again.
            self.still_since = Some(now);
        }
        let searching = self.still_since.is_some_and(|s| now - s < timing.search);
        self.next = searching.then(|| now + timing.retry);
    }
}

/// In raid, the game puts the cursor back at the exact centre of its window
/// on every frame: the screen is then never read.
pub fn cursor_locked(client: Rect, cursor: Point) -> bool {
    let c = client.center();
    (cursor.x - c.x).abs() <= 1 && (cursor.y - c.y).abs() <= 1
}

/// When to look for an inspect window: shortly after each click, since the
/// game opens one on a double click or from the context menu, with a short
/// animation. Never otherwise: a whole-window capture is not free.
#[derive(Debug, Clone, Default)]
pub struct InspectLooks {
    was_down: bool,
    due: Vec<Instant>,
}

/// Delays after a click at which an opening inspect window is looked for.
pub const INSPECT_LOOKS: [Duration; 3] = [Duration::from_millis(250), Duration::from_millis(600), Duration::from_millis(1200)];

impl InspectLooks {
    /// New reading of the mouse button. True when a look is due now.
    pub fn observe(&mut self, now: Instant, button_down: bool) -> bool {
        if self.was_down && !button_down {
            // A click just ended: the schedule starts again.
            self.due = INSPECT_LOOKS.iter().map(|d| now + *d).collect();
        }
        self.was_down = button_down;
        let before = self.due.len();
        self.due.retain(|&at| at > now);
        self.due.len() < before
    }

    /// The window was found: no more looks until the next click.
    pub fn done(&mut self) {
        self.due.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_windows_are_looked_for_only_after_a_click() {
        let t0 = Instant::now();
        let mut l = InspectLooks::default();
        assert!(!l.observe(t0, false), "no click, no look");
        assert!(!l.observe(ms(t0, 40), true));
        assert!(!l.observe(ms(t0, 80), false), "released: looks scheduled, none due yet");
        assert!(!l.observe(ms(t0, 200), false));
        assert!(l.observe(ms(t0, 340), false), "first look");
        assert!(!l.observe(ms(t0, 380), false));
        assert!(l.observe(ms(t0, 700), false), "second look");
        l.done();
        assert!(!l.observe(ms(t0, 1400), false), "found: the third look is dropped");
        assert!(!l.observe(ms(t0, 5000), false));
    }

    fn ms(base: Instant, v: u64) -> Instant {
        base + Duration::from_millis(v)
    }

    #[test]
    fn probes_only_once_the_cursor_rests() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(100, 100);
        assert_eq!(d.observe(t0, p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 40), Point::new(130, 100)), Step::Wait); // moves
        assert_eq!(d.observe(ms(t0, 80), Point::new(131, 101)), Step::Wait); // still (tolerance)
        assert_eq!(d.observe(ms(t0, 160), Point::new(131, 101)), Step::Wait); // only 120 ms
        assert_eq!(d.observe(ms(t0, 200), Point::new(131, 101)), Step::Probe);
    }

    #[test]
    fn retries_then_gives_up() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        assert_eq!(d.observe(ms(t0, 150), p), Step::Probe);
        d.probed(ms(t0, 150), false);
        assert_eq!(d.observe(ms(t0, 200), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 250), p), Step::Probe);
        // Past `search`, no more attempts until the cursor moves.
        d.probed(ms(t0, 2600), false);
        assert_eq!(d.observe(ms(t0, 3000), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 3040), Point::new(50, 5)), Step::Wait);
        assert_eq!(d.observe(ms(t0, 3200), Point::new(50, 5)), Step::Probe);
    }

    #[test]
    fn confirms_while_found_then_stops() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.observe(ms(t0, 150), p);
        d.probed(ms(t0, 150), true);
        assert_eq!(d.observe(ms(t0, 500), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 560), p), Step::Probe);
        d.probed(ms(t0, 560), true);
        // After `hold`, no more checks.
        d.probed(ms(t0, 21_000), true);
        assert_eq!(d.observe(ms(t0, 30_000), p), Step::Wait);
    }

    #[test]
    fn away_resets() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.away();
        assert_eq!(d.observe(ms(t0, 200), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 350), p), Step::Probe);
    }

    #[test]
    fn locked_cursor_is_the_window_center() {
        let client = Rect::new(0, 0, 3440, 1440);
        assert!(cursor_locked(client, Point::new(1720, 720)));
        assert!(!cursor_locked(client, Point::new(1655, 240)));
    }
}
