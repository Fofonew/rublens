//! Automatic scan: **when** to read the screen.
//!
//! Pure logic (no system call): the application gives it the cursor position
//! at regular intervals and runs the reads it asks for. Nothing is read while
//! the cursor moves. Once it is still, a first read happens after `rest`, then
//! new attempts every `retry` while nothing is found (for at most `search`).
//! Once the item is found, a check every `confirm` detects a change without
//! movement (mouse wheel, item moved, menu closed). Past `hold` the checks are
//! spaced out but never stop: a card is only right while its item is there.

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

    /// Was the cursor still at the last sample, taken at `now`?
    pub fn rests(&self, now: Instant) -> bool {
        self.still_since.is_some_and(|s| s < now)
    }

    /// The screen may be changing under a still cursor: read it again soon.
    pub fn recheck(&mut self, now: Instant) {
        if self.last.is_some() {
            self.still_since = Some(now);
            self.next = Some(now + MENU_SETTLE);
        }
    }

    /// Result of the requested read: was an item found?
    pub fn probed(&mut self, now: Instant, found: bool) {
        let timing = self.timing;
        if found {
            let since = *self.found_since.get_or_insert(now);
            let wait = if now - since < timing.hold { timing.confirm } else { timing.confirm.max(IDLE_CONFIRM) };
            self.next = Some(now + wait);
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

/// Between two checks of an item shown for longer than `hold`.
const IDLE_CONFIRM: Duration = Duration::from_secs(1);
/// Time left to a menu to close before the screen is read again.
const MENU_SETTLE: Duration = Duration::from_millis(150);
/// When the item is no longer found (a tooltip covering its name while it
/// appears...), its card stays at least this long.
const MISS_GRACE: Duration = Duration::from_millis(1200);
/// How long a key that closes a menu explains a missing item.
const MENU_KEY_WINDOW: Duration = Duration::from_millis(1500);

/// Must the card go, its item being missing since `missing_since`? Right after
/// a key that closes menus, there is no doubt left: it goes at once, even one
/// asked for by hand, which otherwise only follows its own duration.
pub fn card_gone(now: Instant, missing_since: Option<Instant>, menu_key: Option<Instant>, manual: bool) -> bool {
    let Some(since) = missing_since else { return false };
    let menu_closed = menu_key.is_some_and(|k| since >= k && now.duration_since(k) < MENU_KEY_WINDOW);
    menu_closed || (!manual && now.duration_since(since) >= MISS_GRACE)
}

/// Is `found` the same slot as `shown`? The borders move by a pixel or two
/// from one read to the next.
pub fn same_slot(shown: Rect, found: Rect) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= 4;
    near(shown.left, found.left) && near(shown.top, found.top) && near(shown.right, found.right) && near(shown.bottom, found.bottom)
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
    fn checks_never_stop_while_the_item_is_shown() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.observe(ms(t0, 150), p);
        d.probed(ms(t0, 150), true);
        assert_eq!(d.observe(ms(t0, 500), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 560), p), Step::Probe);
        d.probed(ms(t0, 560), true);
        // After `hold`, checks are only spaced out.
        d.probed(ms(t0, 21_000), true);
        assert_eq!(d.observe(ms(t0, 21_500), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 22_000), p), Step::Probe);
    }

    #[test]
    fn a_menu_key_reads_the_screen_again() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.probed(ms(t0, 2600), false);
        assert_eq!(d.observe(ms(t0, 3000), p), Step::Wait, "gave up");
        d.recheck(ms(t0, 3000));
        assert_eq!(d.observe(ms(t0, 3100), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 3150), p), Step::Probe);
    }

    #[test]
    fn a_card_goes_with_its_item() {
        let t0 = Instant::now();
        assert!(!card_gone(ms(t0, 9000), None, Some(t0), false), "still there");
        // A tooltip may be appearing.
        assert!(!card_gone(ms(t0, 1000), Some(t0), None, false));
        assert!(card_gone(ms(t0, 1200), Some(t0), None, false));
        assert!(!card_gone(ms(t0, 9000), Some(t0), None, true), "asked for by hand");
        // Tab or Escape was pressed: no wait.
        let missing = Some(ms(t0, 150));
        assert!(card_gone(ms(t0, 150), missing, Some(t0), false));
        assert!(card_gone(ms(t0, 150), missing, Some(t0), true));
        assert!(!card_gone(ms(t0, 1700), Some(ms(t0, 1690)), Some(t0), false), "old key press");
    }

    #[test]
    fn a_slot_is_recognized_within_a_few_pixels() {
        let slot = Rect::new(100, 100, 184, 184);
        assert!(same_slot(slot, Rect::new(101, 99, 184, 185)));
        assert!(!same_slot(slot, Rect::new(100, 100, 268, 184)));
        assert!(!same_slot(slot, Rect::new(140, 100, 224, 184)));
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
