//! What each map showed last: the window closes with the raid, and the next
//! one starts from there. Kept in the cache, by map.

use super::view::View;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Written once the map has rested this long: a drag moves it at every image.
const REST: Duration = Duration::from_secs(1);

/// Center (map units) and zoom.
type Saved = [f32; 3];

#[derive(Debug, Default)]
pub struct Views {
    /// `None`: nothing is kept (tests, documentation images).
    file: Option<PathBuf>,
    maps: BTreeMap<String, Saved>,
    changed: Option<Instant>,
}

impl Views {
    /// Empty without the file, or when it is not readable.
    pub fn load(file: PathBuf) -> Views {
        let maps: BTreeMap<String, Saved> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Views { file: Some(file), maps, changed: None }
    }

    pub fn get(&self, map: &str) -> Option<View> {
        let &[x, y, zoom] = self.maps.get(map)?;
        (x.is_finite() && y.is_finite() && zoom.is_finite() && zoom > 0.0).then(|| View::at([x, y], zoom))
    }

    /// The map shows this now. Nothing is kept of the `whole` map: it fits the
    /// window, whose size may change.
    pub fn set(&mut self, map: &str, view: View, whole: Option<View>) {
        if self.file.is_none() {
            return;
        }
        if whole.is_some_and(|w| w.goal() == view.goal()) {
            if self.maps.remove(map).is_some() {
                self.changed = Some(Instant::now());
            }
            return;
        }
        let ([x, y], zoom) = view.goal();
        let now = [x, y, zoom];
        if self.maps.get(map) != Some(&now) {
            self.maps.insert(map.to_owned(), now);
            self.changed = Some(Instant::now());
        }
    }

    /// Writes what changed, once the map rests or the window closes.
    pub fn save(&mut self, closing: bool) {
        if !self.changed.is_some_and(|t| closing || t.elapsed() >= REST) {
            return;
        }
        self.changed = None;
        let Some(file) = &self.file else { return };
        let written = serde_json::to_vec(&self.maps).map_err(std::io::Error::other).and_then(|b| {
            let new = file.with_extension("new");
            std::fs::write(&new, b)?;
            std::fs::rename(&new, file)
        });
        if let Err(e) = written {
            tracing::warn!("view of the map not saved: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_map_comes_back_as_it_was() {
        let dir = std::env::temp_dir().join(format!("rublens-views-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("map-views.json");
        let mut views = Views::load(file.clone());
        assert!(views.get("customs").is_none());
        views.set("customs", View::at([10.0, 20.0], 3.0), None);
        views.set("woods", View::at([5.0, 6.0], 0.5), None);
        views.save(false);
        assert!(!file.exists(), "still moving");
        views.save(true);
        let views = Views::load(file.clone());
        assert_eq!((views.get("customs"), views.get("woods")), (Some(View::at([10.0, 20.0], 3.0)), Some(View::at([5.0, 6.0], 0.5))));
        // Written by something else, or cut short.
        std::fs::write(&file, "{\"customs\": [1.0, 2.0, 0.0], \"woods\"").unwrap();
        assert!(Views::load(file.clone()).get("customs").is_none());
        std::fs::write(&file, "{\"customs\": [1.0, 2.0, 0.0]}").unwrap();
        assert!(Views::load(file).get("customs").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
