//! Collection session: folder, images, metadata and manifest.

use anyhow::{Context, Result};
use serde::Serialize;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use ts_capture::Frame;
use ts_config::RegionSpec;
use ts_platform::{GameSettingsInfo, GameWindow, MonitorInfo, Point, Rect};
use ts_vision::{InspectWindow, TooltipBox};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Tooltip,
    Inspect,
    Icon,
    Fullscreen,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Tooltip => "tooltip",
            Kind::Inspect => "inspect",
            Kind::Icon => "icon",
            Kind::Fullscreen => "fullscreen",
        }
    }
}

/// What triggered the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    Hotkey,
    Auto,
}

/// State of the screen and the game at capture time.
pub struct Env {
    pub cursor: Point,
    pub game: Option<GameWindow>,
    pub monitor: Option<MonitorInfo>,
    pub ui_scale: f32,
    /// Bound of every capture: the game window, otherwise the monitor under
    /// the cursor. Never another monitor or the rest of the desktop.
    pub bounds: Rect,
}

impl Env {
    pub fn new(cursor: Point, game: Option<GameWindow>) -> Option<Env> {
        let monitor = game.as_ref().and_then(|g| g.monitor.clone()).or_else(|| ts_platform::display::monitor_at(cursor));
        let (bounds, ui_scale) = match (&game, &monitor) {
            (Some(g), _) => (g.client_rect, g.ui_scale()),
            (None, Some(m)) => (m.rect, ts_platform::game::ui_scale_for(m.rect.width(), m.rect.height())),
            (None, None) => return None,
        };
        Some(Env { cursor, game, monitor, ui_scale, bounds })
    }

    /// Region relative to the cursor (defined for a 1080p interface), scaled
    /// and clipped to [`Env::bounds`].
    pub fn region(&self, spec: RegionSpec) -> Option<Rect> {
        region_around(self.cursor, spec, self.ui_scale).intersect(&self.bounds)
    }
}

/// Region relative to the cursor, defined for a 1080p UI, then scaled.
pub fn region_around(cursor: Point, spec: RegionSpec, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round();
    Rect::from_xywh(
        cursor.x + s(spec.left as f32) as i32,
        cursor.y + s(spec.top as f32) as i32,
        s(spec.width as f32).max(1.0) as u32,
        s(spec.height as f32).max(1.0) as u32,
    )
}

/// What the detectors found in the image (desktop coordinates).
#[derive(Debug, Default, Clone, Serialize)]
pub struct Detections {
    pub tooltip: Option<TooltipBox>,
    pub inspect: Vec<InspectWindow>,
}

impl Detections {
    pub fn is_empty(&self) -> bool {
        self.tooltip.is_none() && self.inspect.is_empty()
    }
}

#[derive(Serialize)]
struct CaptureMeta<'a> {
    schema: u32,
    kind: Kind,
    trigger: Trigger,
    image: &'a str,
    captured_at_unix_ms: i64,
    app_version: &'static str,
    capture_backend: &'a str,
    capture_ms: f64,
    cursor: Point,
    cursor_in_image: Point,
    requested: Rect,
    captured: Rect,
    bounds: Rect,
    ui_scale: f32,
    monitor: Option<&'a MonitorInfo>,
    game_window: Option<&'a GameWindow>,
    game_settings: &'a GameSettingsInfo,
    game_language: &'a str,
    game_mode: &'a str,
    detections: Option<&'a Detections>,
    /// Filled in during labeling (real item name).
    label: Option<String>,
}

/// A capture to save.
pub struct Shot<'a> {
    pub kind: Kind,
    pub trigger: Trigger,
    pub frame: &'a Frame,
    pub env: &'a Env,
    pub requested: Rect,
    pub backend: &'a str,
    pub capture_ms: f64,
    pub detections: Option<&'a Detections>,
}

pub struct Session {
    pub dir: PathBuf,
    manifest: File,
    counter: u32,
    bytes: u64,
    game_settings: GameSettingsInfo,
    language: String,
    mode: String,
}

impl Session {
    pub fn create(root: &Path, game_settings: GameSettingsInfo, language: &str, mode: &str) -> Result<Session> {
        let dir = root.join(format!("session_{}", ts_core::time::now_unix()));
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let manifest = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("manifest.jsonl"))?;
        Ok(Session { dir, manifest, counter: 0, bytes: 0, game_settings, language: language.to_owned(), mode: mode.to_owned() })
    }

    pub fn count(&self) -> u32 {
        self.counter
    }

    /// Bytes written during the session.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Saves the image, its JSON and a manifest line; returns the image
    /// name.
    pub fn save(&mut self, shot: &Shot) -> Result<String> {
        self.counter += 1;
        let stamp = ts_core::time::now_unix_ms();
        let base = format!("{:04}_{}_{}", self.counter, shot.kind.label(), stamp);
        let image = format!("{base}.png");
        let png_path = self.dir.join(&image);
        shot.frame.save_png(&png_path)?;

        let f = shot.frame;
        let env = shot.env;
        let meta = CaptureMeta {
            schema: 2,
            kind: shot.kind,
            trigger: shot.trigger,
            image: &image,
            captured_at_unix_ms: stamp,
            app_version: env!("CARGO_PKG_VERSION"),
            capture_backend: shot.backend,
            capture_ms: (shot.capture_ms * 10.0).round() / 10.0,
            cursor: env.cursor,
            cursor_in_image: Point::new(env.cursor.x - f.origin.x, env.cursor.y - f.origin.y),
            requested: shot.requested,
            captured: f.rect(),
            bounds: env.bounds,
            ui_scale: env.ui_scale,
            monitor: env.monitor.as_ref(),
            game_window: env.game.as_ref(),
            game_settings: &self.game_settings,
            game_language: &self.language,
            game_mode: &self.mode,
            detections: shot.detections,
            label: None,
        };
        let json_path = self.dir.join(format!("{base}.json"));
        std::fs::write(&json_path, serde_json::to_string_pretty(&meta)?)?;
        writeln!(self.manifest, "{}", serde_json::to_string(&meta)?)?;
        self.manifest.flush()?;
        for p in [&png_path, &json_path] {
            self.bytes += std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_scales_with_ui() {
        let spec = RegionSpec { left: -300, top: -200, width: 1100, height: 400 };
        assert_eq!(region_around(Point::new(1000, 500), spec, 1.0), Rect::new(700, 300, 1800, 700));
        // 1440p: ×1.333
        let r = region_around(Point::new(1000, 500), spec, 4.0 / 3.0);
        assert_eq!((r.left, r.top, r.width(), r.height()), (600, 233, 1467, 533));
    }

    #[test]
    fn region_never_leaves_bounds() {
        // Cursor near the top of the game screen: without a bound, the region
        // would spill onto the monitor above.
        let env = Env { cursor: Point::new(1655, 40), game: None, monitor: None, ui_scale: 4.0 / 3.0, bounds: Rect::new(0, 0, 3440, 1440) };
        let r = env.region(RegionSpec { left: -300, top: -200, width: 1100, height: 400 }).unwrap();
        assert_eq!(r.top, 0);
        assert!(r.bottom <= 1440 && r.left >= 0 && r.right <= 3440);
    }
}
