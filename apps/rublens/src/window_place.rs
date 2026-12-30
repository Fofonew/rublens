//! Where the player left a window: it opens there again. Kept in the cache, one
//! file per window, as each one is a process of its own.

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ts_config::WindowPlace;
use ts_platform::Rect;
use ts_platform::system::QuietWindow;

/// Written once the window has rested this long: a drag moves it at every image.
const REST: Duration = Duration::from_millis(500);
/// While a window opens, it may have the keyboard before the player touches it.
const OPENING: Duration = Duration::from_millis(1500);
/// A window is put back this many times in a row, no more: another program that
/// insists has the last word.
const MAX_RETURNS: u32 = 6;
const IN_A_ROW: Duration = Duration::from_secs(5);
/// Beyond this, the file is damaged.
const FARTHEST: i32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    /// When not maximized.
    place: WindowPlace,
    #[serde(default)]
    maximized: bool,
}

/// Keeps a window on the screen where the player put it. Other programs move the
/// windows that show up: FancyZones, of PowerToys, has an option that sends them
/// all to the active screen, the one of the game.
pub struct Anchor {
    place: Rect,
    opened: Instant,
    returns: u32,
    last_return: Instant,
}

impl Anchor {
    pub fn new(place: Rect) -> Anchor {
        let now = Instant::now();
        Anchor { place, opened: now, returns: 0, last_return: now }
    }

    /// Where the player wants the window.
    pub fn place(&self) -> Rect {
        self.place
    }

    /// The player moved the window there.
    pub fn moved(&mut self, place: Rect) {
        self.place = place;
    }

    /// Puts the window back if something else than the player sent it to
    /// another screen; otherwise takes its new place.
    pub fn hold(&mut self, window: QuietWindow) {
        let Some(now) = window.rect().filter(|r| *r != self.place && window.is_shown() && !window.is_maximized()) else { return };
        // A window moved by its bar or by the keyboard is the active one.
        let by_player = window.is_dragged() || (window.is_foreground() && self.opened.elapsed() > OPENING);
        let monitors: Vec<Rect> = ts_platform::display::monitors().into_iter().map(|m| m.rect).collect();
        if self.goes_back(now, by_player, &monitors) {
            tracing::debug!("window put back on its screen: {now:?} → {:?}", self.place);
            window.place(self.place);
        } else {
            self.place = now;
        }
    }

    fn goes_back(&mut self, now: Rect, by_player: bool, monitors: &[Rect]) -> bool {
        let p = self.place;
        let wanted = WindowPlace { x: p.left, y: p.top, width: p.width(), height: p.height() };
        if by_player || screen_of(now, monitors) == screen_of(p, monitors) || !is_reachable(&wanted, monitors) {
            return false;
        }
        if self.last_return.elapsed() > IN_A_ROW {
            self.returns = 0;
        }
        self.returns += 1;
        self.last_return = Instant::now();
        self.returns <= MAX_RETURNS
    }
}

/// The one that shows most of the window.
fn screen_of(r: Rect, monitors: &[Rect]) -> Option<Rect> {
    let shown = |m: &Rect| m.intersect(&r).map_or(0, |i| u64::from(i.width()) * u64::from(i.height()));
    monitors.iter().copied().filter(|m| shown(m) > 0).max_by_key(shown)
}

/// Follows a window and writes its place.
pub struct PlaceKeeper {
    file: PathBuf,
    window: Option<QuietWindow>,
    saved: Option<Saved>,
    /// Not written yet, and since when.
    pending: Option<(Saved, Instant)>,
    anchor: Option<Anchor>,
}

impl PlaceKeeper {
    /// `name`: "settings" gives `window-settings.json`.
    pub fn load(cache_dir: &Path, name: &str) -> PlaceKeeper {
        let file = cache_dir.join(format!("window-{name}.json"));
        let saved = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(is_sane);
        PlaceKeeper { file, window: None, saved, pending: None, anchor: None }
    }

    /// Saved place, if a screen still shows it.
    pub fn place(&self) -> Option<Rect> {
        let monitors: Vec<Rect> = ts_platform::display::monitors().into_iter().map(|m| m.rect).collect();
        self.saved.map(|s| s.place).filter(|p| is_reachable(p, &monitors)).map(|p| Rect::from_xywh(p.x, p.y, p.width, p.height))
    }

    /// Puts the window titled `title` where it was, and follows it.
    pub fn restore(&mut self, title: &str, ctx: &egui::Context) {
        let place = self.place();
        self.follow(title, place, ctx);
        let (Some(window), Some(place)) = (self.window, place) else { return };
        window.place(place);
        // A screen with another scaling resizes the window as it arrives.
        if window.rect() != Some(place) {
            window.place(place);
        }
        if self.saved.is_some_and(|s| s.maximized) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
    }

    /// Follows the window titled `title`, put at `place` if it is known.
    pub fn follow(&mut self, title: &str, place: Option<Rect>, ctx: &egui::Context) {
        self.window = QuietWindow::find(title);
        if let Some(w) = self.window {
            let ctx = ctx.clone();
            w.on_move(move || ctx.request_repaint());
        }
        self.anchor = place.map(Anchor::new);
    }

    /// To call at each image: a move asks for one.
    pub fn update(&mut self, ctx: &egui::Context) {
        let Some(window) = self.window.filter(|w| w.is_shown()) else { return };
        let Some(now) = window.rect() else { return };
        let maximized = window.is_maximized();
        let anchor = self.anchor.get_or_insert_with(|| Anchor::new(now));
        anchor.hold(window);
        let place = anchor.place();
        self.see(place, maximized);
        if self.pending.is_some_and(|(_, since)| since.elapsed() >= REST) {
            self.save();
        } else if self.pending.is_some() {
            ctx.request_repaint_after(REST);
        }
    }

    fn see(&mut self, r: Rect, maximized: bool) {
        let place = WindowPlace { x: r.left, y: r.top, width: r.width(), height: r.height() };
        let known = self.pending.map(|(s, _)| s).or(self.saved);
        // Maximized: the place to go back to is the last one known.
        let now = if maximized { Saved { place: known.map_or(place, |s| s.place), maximized } } else { Saved { place, maximized } };
        if known != Some(now) {
            self.pending = Some((now, Instant::now()));
        }
    }

    /// Writes what changed. Also to call when the window closes.
    pub fn save(&mut self) {
        let Some((now, _)) = self.pending.take() else { return };
        self.saved = Some(now);
        let written = serde_json::to_vec(&now).map_err(std::io::Error::other).and_then(|b| {
            let new = self.file.with_extension("new");
            std::fs::write(&new, b)?;
            std::fs::rename(&new, &self.file)
        });
        if let Err(e) = written {
            tracing::warn!("place of the window not saved: {e}");
        }
    }
}

fn is_sane(s: &Saved) -> bool {
    let p = &s.place;
    let limit = FARTHEST.unsigned_abs();
    p.x.unsigned_abs() <= limit && p.y.unsigned_abs() <= limit && (1..=limit).contains(&p.width) && (1..=limit).contains(&p.height)
}

/// Can the bar at the top be caught on one of the screens?
pub fn is_reachable(p: &WindowPlace, monitors: &[Rect]) -> bool {
    let bar = Rect::from_xywh(p.x, p.y, p.width, 30);
    monitors.iter().filter_map(|m| m.intersect(&bar)).any(|r| r.width() >= 120 && r.height() >= 15)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_keeps_its_place_and_its_size() {
        let dir = std::env::temp_dir().join(format!("rublens-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let load = || PlaceKeeper::load(&dir, "test");
        let mut k = load();
        assert_eq!(k.saved, None);
        k.see(Rect::from_xywh(-800, 50, 1300, 900), false);
        k.save();
        let place = WindowPlace { x: -800, y: 50, width: 1300, height: 900 };
        assert_eq!(load().saved, Some(Saved { place, maximized: false }));
        // Nothing moved: nothing to write.
        let mut k = load();
        k.see(Rect::from_xywh(-800, 50, 1300, 900), false);
        assert!(k.pending.is_none());
        // Maximized: the size to go back to is not lost.
        k.see(Rect::from_xywh(-8, -8, 3456, 1408), true);
        k.save();
        assert_eq!(load().saved, Some(Saved { place, maximized: true }));
        // A damaged file is ignored.
        for bad in ["{", r#"{"place":{"x":2147483647,"y":0,"width":900,"height":700}}"#] {
            std::fs::write(dir.join("window-test.json"), bad).unwrap();
            assert_eq!(load().saved, None);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_window_sent_to_another_screen_goes_back() {
        let (main, side) = (Rect::from_xywh(0, 0, 3440, 1440), Rect::from_xywh(770, -1080, 1920, 1080));
        let (wanted, sent) = (Rect::from_xywh(762, -1066, 1131, 1018), Rect::from_xywh(0, 14, 1131, 1018));
        let both = [main, side];
        assert!(Anchor::new(wanted).goes_back(sent, false, &both));
        assert!(!Anchor::new(wanted).goes_back(sent, true, &both), "moved by the player");
        assert!(!Anchor::new(wanted).goes_back(sent, false, &[main]), "its screen is gone");
        assert!(!Anchor::new(wanted).goes_back(Rect::from_xywh(900, -900, 1131, 800), false, &both), "same screen");
        // No endless fight with a program that insists.
        let mut a = Anchor::new(wanted);
        assert_eq!((0..20).filter(|_| a.goes_back(sent, false, &both)).count(), MAX_RETURNS as usize);
    }

    #[test]
    fn a_window_on_an_unplugged_screen_is_not_reachable() {
        let (main, side) = (Rect::from_xywh(0, 0, 3440, 1440), Rect::from_xywh(770, -1080, 1920, 1080));
        let p = WindowPlace { x: 752, y: -1075, width: 1131, height: 771 };
        assert!(is_reachable(&p, &[main, side]) && !is_reachable(&p, &[main]));
        // The shadow around a window goes a little past the edge.
        assert!(is_reachable(&WindowPlace { x: -8, y: -8, ..p }, &[main]));
        assert!(!is_reachable(&WindowPlace { x: 3400, y: 0, ..p }, &[main]));
    }
}
