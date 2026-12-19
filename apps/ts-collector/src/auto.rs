//! Collecte automatique.
//!
//! Toutes les `poll_ms`, on lit (sans rien simuler) la position du curseur,
//! l'état des boutons de la souris, la visibilité du curseur et la fenêtre au
//! premier plan. Quand le curseur est immobile depuis `rest_ms` dans la fenêtre
//! du jeu, on capture la zone autour de lui et on cherche une infobulle et des
//! fenêtres d'inspection. Une détection **nouvelle** (empreinte jamais vue
//! récemment) est enregistrée.
//!
//! Rien n'est capturé si le jeu n'est pas au premier plan, s'il est réduit ou
//! en raid. En raid, le jeu verrouille le curseur au centre exact de sa
//! fenêtre : c'est ce critère qui est utilisé, plus fiable que l'indicateur de
//! visibilité de Windows (qui est seulement relevé pour le diagnostic).

use crate::session::{Detections, Env, Kind, Session, Shot, Trigger};
use anyhow::Result;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use ts_capture::{Frame, ScreenCapturer};
use ts_config::{AutoCollectSettings, RegionSpec, Settings};
use ts_platform::{GameWindow, Point};
use ts_vision::{UiTheme, find_inspect_windows, find_tooltip, signature};

/// Empreintes récentes gardées pour éviter les doublons.
const RECENT: usize = 512;
/// Déplacement du curseur considéré comme une activité (pixels).
const MOVE_EPSILON: i32 = 2;
/// Fréquence de rafraîchissement complet de la fenêtre du jeu.
const GAME_REFRESH: Duration = Duration::from_secs(2);
/// Écart moyen (0-255) entre vignettes pour considérer que l'écran a changé.
const SCREEN_CHANGED: u32 = 6;

/// Compteurs, pour comprendre ce que fait (ou ne fait pas) la collecte.
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub ticks: u32,
    pub no_game: u32,
    pub background: u32,
    pub outside: u32,
    pub locked: u32,
    pub moving: u32,
    pub resting: u32,
    pub cursor_flag_hidden: u32,
    pub probes: u32,
    pub tooltips: u32,
    pub inspects: u32,
    pub fullscreens: u32,
}

impl Stats {
    /// Résumé lisible de la période écoulée.
    pub fn summary(&self) -> String {
        let pct = |n: u32| n as f64 * 100.0 / self.ticks.max(1) as f64;
        format!(
            "jeu absent {:.0} %, autre fenêtre active {:.0} %, curseur hors du jeu {:.0} %, raid (curseur verrouillé) {:.0} %, \
             curseur en mouvement {:.0} %, immobile {:.0} % ; indicateur « curseur masqué » de Windows {:.0} % ; \
             {} analyses → {} infobulles, {} inspections, {} écrans",
            pct(self.no_game),
            pct(self.background),
            pct(self.outside),
            pct(self.locked),
            pct(self.moving),
            pct(self.resting),
            pct(self.cursor_flag_hidden),
            self.probes,
            self.tooltips,
            self.inspects,
            self.fullscreens
        )
    }
}

pub struct AutoCollector {
    cfg: AutoCollectSettings,
    probe_region: RegionSpec,
    theme: UiTheme,
    game: Option<(GameWindow, Instant)>,
    last_cursor: Option<Point>,
    last_activity: Instant,
    last_probe: Option<Instant>,
    probed_since_activity: bool,
    recent: VecDeque<u64>,
    last_fullscreen: Option<Instant>,
    last_thumb: Option<Vec<u8>>,
    pub stopped: bool,
    pub stats: Stats,
}

impl AutoCollector {
    pub fn new(settings: &Settings) -> Self {
        let c = &settings.collector;
        AutoCollector {
            cfg: c.auto.clone(),
            probe_region: union(c.tooltip.region, c.inspect.region),
            theme: UiTheme::default(),
            game: None,
            last_cursor: None,
            last_activity: Instant::now(),
            last_probe: None,
            probed_since_activity: false,
            recent: VecDeque::with_capacity(RECENT),
            last_fullscreen: None,
            last_thumb: None,
            stopped: false,
            stats: Stats::default(),
        }
    }

    pub fn poll_interval(&self) -> Duration {
        Duration::from_millis(self.cfg.poll_ms)
    }

    /// Une itération ; renvoie les lignes à afficher.
    pub fn tick(&mut self, session: &mut Session, capturer: &mut dyn ScreenCapturer) -> Result<Vec<String>> {
        let mut log = Vec::new();
        if self.stopped {
            return Ok(log);
        }
        let now = Instant::now();
        self.stats.ticks += 1;
        let Some(cursor) = ts_platform::system::cursor_pos() else { return Ok(log) };
        let Some(game) = self.game_window(now) else {
            self.stats.no_game += 1;
            self.activity(now, Some(cursor));
            return Ok(log);
        };
        if ts_platform::system::cursor_state().is_some_and(|c| !c.visible()) {
            self.stats.cursor_flag_hidden += 1;
        }
        if !ts_platform::game::is_foreground(game.hwnd) || game.minimized {
            self.stats.background += 1;
            self.activity(now, Some(cursor));
            return Ok(log);
        }
        if !game.client_rect.contains(cursor) {
            self.stats.outside += 1;
            self.activity(now, Some(cursor));
            return Ok(log);
        }
        if cursor_locked(game.client_rect, cursor) {
            self.stats.locked += 1;
            self.activity(now, Some(cursor));
            return Ok(log);
        }
        let moved = self.last_cursor.is_none_or(|p| (p.x - cursor.x).abs() > MOVE_EPSILON || (p.y - cursor.y).abs() > MOVE_EPSILON);
        if moved || ts_platform::system::mouse_button_down() {
            self.stats.moving += 1;
            self.activity(now, Some(cursor));
            return Ok(log);
        }
        self.stats.resting += 1;
        if now - self.last_activity < Duration::from_millis(self.cfg.rest_ms) {
            return Ok(log);
        }
        let due = !self.probed_since_activity || self.last_probe.is_none_or(|t| now - t >= Duration::from_millis(self.cfg.recheck_ms));
        if !due {
            return Ok(log);
        }
        self.last_probe = Some(now);
        self.probed_since_activity = true;

        // Capture de la zone autour du curseur et détection.
        let Some(env) = Env::new(cursor, Some(game)) else { return Ok(log) };
        let Some(requested) = env.region(self.probe_region) else { return Ok(log) };
        let t = Instant::now();
        let frame = capturer.capture(requested)?;
        let capture_ms = t.elapsed().as_secs_f64() * 1000.0;
        let det = Detections {
            tooltip: find_tooltip(&frame, cursor, env.ui_scale, &self.theme),
            inspect: find_inspect_windows(&frame, env.ui_scale, &self.theme),
        };
        self.stats.probes += 1;

        let new_tooltip = det.tooltip.map(|b| signature(&frame, b.text)).filter(|&s| self.remember(s));
        let inspect_sig = det.inspect.iter().fold(0u64, |acc, w| acc.rotate_left(7) ^ signature(&frame, w.title_text));
        let new_inspect = (!det.inspect.is_empty()).then_some(inspect_sig).filter(|&s| self.remember(s));

        if new_tooltip.is_some() || new_inspect.is_some() {
            let kind = if new_tooltip.is_some() { Kind::Tooltip } else { Kind::Inspect };
            let shot = Shot {
                kind,
                trigger: Trigger::Auto,
                frame: &frame,
                env: &env,
                requested,
                backend: capturer.name(),
                capture_ms,
                detections: Some(&det),
            };
            let image = session.save(&shot)?;
            if new_tooltip.is_some() {
                self.stats.tooltips += 1;
            }
            if new_inspect.is_some() {
                self.stats.inspects += 1;
            }
            log.push(format!(
                "[{:>4}] auto {:<10} {}  ({:.0} ms, {} fenêtre(s) d'inspection)",
                session.count(),
                kind.label(),
                image,
                capture_ms,
                det.inspect.len()
            ));
        }

        // Écran entier, seulement dans un menu (détection présente), espacé et
        // si l'écran a changé.
        if !det.is_empty() && self.fullscreen_due(now) {
            self.last_fullscreen = Some(now);
            let t = Instant::now();
            let full = capturer.capture(env.bounds)?;
            let capture_ms = t.elapsed().as_secs_f64() * 1000.0;
            let thumb = thumbnail(&full);
            let changed = self.last_thumb.as_ref().is_none_or(|prev| mean_abs_diff(prev, &thumb) >= SCREEN_CHANGED);
            if changed {
                let shot = Shot {
                    kind: Kind::Fullscreen,
                    trigger: Trigger::Auto,
                    frame: &full,
                    env: &env,
                    requested: env.bounds,
                    backend: capturer.name(),
                    capture_ms,
                    detections: None,
                };
                let image = session.save(&shot)?;
                self.stats.fullscreens += 1;
                self.last_thumb = Some(thumb);
                log.push(format!("[{:>4}] auto {:<10} {}  ({:.0} ms)", session.count(), "fullscreen", image, capture_ms));
            }
        }

        if session.bytes() >= self.cfg.max_session_mb * 1_000_000 {
            self.stopped = true;
            log.push(format!(
                "collecte automatique arrêtée : limite de {} Mo atteinte (collector.auto.max_session_mb)",
                self.cfg.max_session_mb
            ));
        }
        Ok(log)
    }

    fn activity(&mut self, now: Instant, cursor: Option<Point>) {
        self.last_activity = now;
        self.probed_since_activity = false;
        if cursor.is_some() {
            self.last_cursor = cursor;
        }
    }

    /// Fenêtre du jeu, relue complètement au plus toutes les 2 s.
    fn game_window(&mut self, now: Instant) -> Option<GameWindow> {
        let stale = self.game.as_ref().is_none_or(|(_, at)| now - *at >= GAME_REFRESH);
        if stale {
            let fresh = match &self.game {
                Some((g, _)) => ts_platform::game::refresh_game_window(g.hwnd).or_else(ts_platform::game::find_game_window),
                None => ts_platform::game::find_game_window(),
            };
            self.game = fresh.map(|g| (g, now));
        }
        self.game.as_ref().map(|(g, _)| g.clone())
    }

    /// Mémorise une empreinte ; `true` si elle est nouvelle.
    fn remember(&mut self, sig: u64) -> bool {
        if sig == 0 || self.recent.contains(&sig) {
            return false;
        }
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(sig);
        true
    }

    fn fullscreen_due(&self, now: Instant) -> bool {
        self.cfg.fullscreen_interval_secs > 0
            && self.last_fullscreen.is_none_or(|t| now - t >= Duration::from_secs(self.cfg.fullscreen_interval_secs))
    }
}

/// En raid, le jeu ramène le curseur au centre de sa fenêtre à chaque image.
fn cursor_locked(client: ts_platform::Rect, cursor: Point) -> bool {
    let c = client.center();
    (cursor.x - c.x).abs() <= 1 && (cursor.y - c.y).abs() <= 1
}

/// Plus petite zone contenant les deux.
fn union(a: RegionSpec, b: RegionSpec) -> RegionSpec {
    let left = a.left.min(b.left);
    let top = a.top.min(b.top);
    let right = (a.left + a.width as i32).max(b.left + b.width as i32);
    let bottom = (a.top + a.height as i32).max(b.top + b.height as i32);
    RegionSpec { left, top, width: (right - left) as u32, height: (bottom - top) as u32 }
}

/// Vignette 64×36 en niveaux de gris (moyenne par bloc).
fn thumbnail(f: &Frame) -> Vec<u8> {
    const TW: u32 = 64;
    const TH: u32 = 36;
    let mut out = Vec::with_capacity((TW * TH) as usize);
    for ty in 0..TH {
        for tx in 0..TW {
            let (x0, x1) = (tx * f.width / TW, ((tx + 1) * f.width / TW).max(tx * f.width / TW + 1));
            let (y0, y1) = (ty * f.height / TH, ((ty + 1) * f.height / TH).max(ty * f.height / TH + 1));
            let (mut sum, mut n) = (0u64, 0u64);
            for y in (y0..y1.min(f.height)).step_by(4) {
                for x in (x0..x1.min(f.width)).step_by(4) {
                    let [r, g, b] = f.rgb(x, y);
                    sum += (u64::from(r) * 3 + u64::from(g) * 6 + u64::from(b)) / 10;
                    n += 1;
                }
            }
            out.push((sum / n.max(1)) as u8);
        }
    }
    out
}

fn mean_abs_diff(a: &[u8], b: &[u8]) -> u32 {
    if a.len() != b.len() || a.is_empty() {
        return u32::MAX;
    }
    (a.iter().zip(b).map(|(&x, &y)| u64::from(x.abs_diff(y))).sum::<u64>() / a.len() as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_cursor_is_the_window_center() {
        let client = ts_platform::Rect::new(0, 0, 3440, 1440);
        assert!(cursor_locked(client, Point::new(1720, 720)));
        assert!(cursor_locked(client, Point::new(1719, 721)));
        assert!(!cursor_locked(client, Point::new(1655, 240)));
    }

    #[test]
    fn union_of_regions() {
        let a = RegionSpec { left: -300, top: -200, width: 1100, height: 400 };
        let b = RegionSpec { left: -700, top: -300, width: 1400, height: 600 };
        assert_eq!(union(a, b), RegionSpec { left: -700, top: -300, width: 1500, height: 600 });
    }

    #[test]
    fn thumbnails_detect_change() {
        let flat = |v: u8| Frame { width: 128, height: 72, origin: Point::new(0, 0), bgra: [v, v, v, 255].repeat(128 * 72) };
        let a = thumbnail(&flat(10));
        let b = thumbnail(&flat(12));
        let c = thumbnail(&flat(200));
        assert!(mean_abs_diff(&a, &b) < SCREEN_CHANGED);
        assert!(mean_abs_diff(&a, &c) >= SCREEN_CHANGED);
    }
}
