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
/// Beyond this, the file is damaged.
const FARTHEST: i32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    /// When not maximized.
    place: WindowPlace,
    #[serde(default)]
    maximized: bool,
}

/// Follows a window and writes its place.
pub struct PlaceKeeper {
    file: PathBuf,
    window: Option<QuietWindow>,
    saved: Option<Saved>,
    /// Not written yet, and since when.
    pending: Option<(Saved, Instant)>,
}

impl PlaceKeeper {
    /// `name`: "settings" gives `window-settings.json`.
    pub fn load(cache_dir: &Path, name: &str) -> PlaceKeeper {
        let file = cache_dir.join(format!("window-{name}.json"));
        let saved = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(is_sane);
        PlaceKeeper { file, window: None, saved, pending: None }
    }

    /// Saved place, if a screen still shows it.
    pub fn place(&self) -> Option<Rect> {
        let monitors: Vec<Rect> = ts_platform::display::monitors().into_iter().map(|m| m.rect).collect();
        self.saved.map(|s| s.place).filter(|p| is_reachable(p, &monitors)).map(|p| Rect::from_xywh(p.x, p.y, p.width, p.height))
    }

    /// Puts the window titled `title` where it was, and follows it.
    pub fn restore(&mut self, title: &str, ctx: &egui::Context) {
        let place = self.place();
        self.follow(title);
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

    /// Follows the window titled `title`, where it is.
    pub fn follow(&mut self, title: &str) {
        self.window = QuietWindow::find(title);
    }

    /// To call at each image: the window library draws one after a move.
    pub fn update(&mut self, ctx: &egui::Context) {
        let Some(window) = self.window.filter(|w| w.is_shown()) else { return };
        let Some(r) = window.rect() else { return };
        self.see(r, window.is_maximized());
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
    fn a_window_on_an_unplugged_screen_is_not_reachable() {
        let (main, side) = (Rect::from_xywh(0, 0, 3440, 1440), Rect::from_xywh(770, -1080, 1920, 1080));
        let p = WindowPlace { x: 752, y: -1075, width: 1131, height: 771 };
        assert!(is_reachable(&p, &[main, side]) && !is_reachable(&p, &[main]));
        // The shadow around a window goes a little past the edge.
        assert!(is_reachable(&WindowPlace { x: -8, y: -8, ..p }, &[main]));
        assert!(!is_reachable(&WindowPlace { x: 3400, y: 0, ..p }, &[main]));
    }
}
