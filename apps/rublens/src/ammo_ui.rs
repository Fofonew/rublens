//! Ammo chart: `rublens --ammo`, opened over the game by its shortcut.
//!
//! Damage and penetration of every round, like the tarkov.dev chart, drawn
//! from the item data the application already keeps on disk: no request, no
//! browser. Separate process, like the settings: nothing stays in memory once
//! it is closed. The same shortcut or Esc closes it; Esc first empties the
//! search.

use crate::i18n::Texts;
use crate::labels;
use crate::theme;
use crate::window_place::PlaceKeeper;
use anyhow::{Context, Result, anyhow};
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::sync::Arc;
use std::time::Duration;
use ts_config::settings::MAX_AMMO_CALIBERS;
use ts_config::{AppPaths, ConfigStore, Hotkey};
use ts_core::ammo::{self, AmmoStats, MAX_ARMOR_CLASS, PENETRATION_PER_CLASS};
use ts_core::{Catalog, Locale, text::normalize};

mod view;

/// Size of the layout in points; the window is scaled to the game screen.
const LAYOUT: Vec2 = Vec2::new(1180.0, 720.0);
/// Above this many rounds found, their names would cover the chart.
const MAX_NAMED: usize = 60;
/// Largest share of the screen width taken by the window.
const MAX_WIDTH: f32 = 0.96;

fn title(locale: Locale) -> &'static str {
    labels::for_locale(locale).ammo_title
}

pub fn run(paths: AppPaths) -> Result<()> {
    let Some(_instance) = ts_platform::system::single_instance("RublensAmmo") else {
        for locale in crate::i18n::available() {
            if ts_platform::system::focus_window(title(locale)) {
                break;
            }
        }
        return Ok(());
    };
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();
    let ui_locale = settings.general.ui_language.resolve(ts_platform::system::user_locale());
    let title = title(ui_locale);
    let catalog = local_catalog(&settings, &paths)?;

    // Its size is a setting: only the place is taken back.
    let mut place = PlaceKeeper::load(&paths.cache_dir, "ammo");
    let mut rect = window_rect(LAYOUT, screen(), settings.ammo.size);
    if let Some(p) = place.place() {
        rect = ts_platform::Rect::from_xywh(p.left, p.top, rect.width(), rect.height());
    }
    let scale = rect.height() as f32 / LAYOUT.y;
    let hide_from_captures = settings.overlay.hide_from_captures;
    let app = AmmoApp::new(&catalog, ui_locale, settings.ammo.toggle, &settings.ammo.calibers, Some(store));
    drop(catalog);

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_icon(crate::window::window_icon())
            .with_inner_size(LAYOUT)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            // Physical pixels, whatever the scaling of the screen.
            if !ts_platform::system::place_own_window(title, rect, hide_from_captures) {
                tracing::warn!("ammo chart: window not placed on the game screen");
            }
            place.follow(title, Some(rect), &cc.egui_ctx);
            Ok(Box::new(Window { app, scale, place }))
        }),
    )
    .map_err(|e| anyhow!("ammo chart: {e}"))
}

/// Items of the last refresh of the application (or the embedded copy).
pub fn local_catalog(settings: &ts_config::Settings, paths: &AppPaths) -> Result<Catalog> {
    let source = ts_data::HttpSource::new(
        &settings.data.base_url,
        Duration::from_secs(settings.data.request_timeout_secs),
        &ts_data::default_user_agent(),
    );
    let locale = settings.general.game_language.resolve(ts_platform::system::detect_game_locale());
    ts_data::Loader::new(Arc::new(source), ts_data::DiskCache::new(&paths.cache_dir))
        .load_local(settings.general.game_mode, locale)
        .context("no item data")
}

/// Area of the game, otherwise the screen under the cursor.
pub fn screen() -> ts_platform::Rect {
    ts_platform::game::find_game_window()
        .filter(|g| !g.minimized)
        .map(|g| g.client_rect)
        .or_else(|| ts_platform::system::cursor_pos().and_then(ts_platform::display::monitor_at).map(|m| m.rect))
        .unwrap_or_else(|| ts_platform::Rect::new(0, 0, 1920, 1080))
}

/// Window centered in `bounds`, `size` of its height, with the proportions of
/// `layout`.
pub fn window_rect(layout: Vec2, bounds: ts_platform::Rect, size: f32) -> ts_platform::Rect {
    let (bw, bh) = (bounds.width() as f32, bounds.height() as f32);
    let k = (bh * size / layout.y).min(bw * MAX_WIDTH / layout.x);
    let (w, h) = ((layout.x * k).round(), (layout.y * k).round());
    ts_platform::Rect::from_xywh(
        bounds.left + ((bw - w) / 2.0).round() as i32,
        bounds.top + ((bh - h) / 2.0).round() as i32,
        w as u32,
        h as u32,
    )
}

struct Window {
    app: AmmoApp,
    /// Physical pixels per layout point.
    scale: f32,
    place: PlaceKeeper,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if (ctx.pixels_per_point() - self.scale).abs() > 0.01 {
            ctx.set_pixels_per_point(self.scale);
        }
        if self.app.draw(ui) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.place.update(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.place.save();
    }
}

struct Round {
    name: String,
    short_name: String,
    caliber: String,
    stats: AmmoStats,
}

/// Words of a search or of a name, without accents, case or punctuation:
/// "AP-20" is found by "ap20", and "5.56x45" by "556".
fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(|w| normalize(w).replace(' ', "")).filter(|w| !w.is_empty()).collect()
}

impl Round {
    /// Is every word of the search in the name or the caliber?
    fn matches(&self, search: &[String]) -> bool {
        let known = [&self.name, &self.short_name, ammo::caliber_label(&self.caliber)].map(words).concat();
        search.iter().all(|s| known.iter().any(|k| k.contains(s.as_str())))
    }
}

/// Does this shortcut also write a character in a text field ("K", "Shift+1")?
fn writes_text(hotkey: &Hotkey) -> bool {
    let keys = hotkey.to_string();
    !keys.contains("Ctrl+") && !keys.contains("Alt+") && keys.rsplit('+').next().is_some_and(|k| k.chars().count() == 1)
}

struct Caliber {
    code: String,
    label: String,
    rounds: usize,
}

/// Calibers being compared: each keeps its color until it is removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Selection(Vec<(usize, String)>);

impl Selection {
    fn new(codes: impl IntoIterator<Item = String>) -> Self {
        Selection(codes.into_iter().take(MAX_AMMO_CALIBERS).enumerate().collect())
    }

    fn slot(&self, code: &str) -> Option<usize> {
        self.0.iter().find(|(_, c)| c == code).map(|(s, _)| *s)
    }

    /// Adds or removes a caliber. When full, the oldest one gives its place.
    fn toggle(&mut self, code: &str) {
        if let Some(i) = self.0.iter().position(|(_, c)| c == code) {
            self.0.remove(i);
            return;
        }
        let slot = if self.0.len() >= MAX_AMMO_CALIBERS {
            self.0.remove(0).0
        } else {
            (0..MAX_AMMO_CALIBERS).find(|s| self.0.iter().all(|(used, _)| used != s)).unwrap_or(0)
        };
        self.0.push((slot, code.to_owned()));
    }

    fn codes(&self) -> Vec<String> {
        self.0.iter().map(|(_, c)| c.clone()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Caliber,
    Damage,
    Penetration,
    Class,
    Armor,
    Fragmentation,
}

/// Column, label key, width.
type ColumnSpec = (Column, &'static str, f32);

impl Column {
    fn is_text(self) -> bool {
        matches!(self, Column::Name | Column::Caliber)
    }

    /// Calibers told apart by their markers.
    const COMPARED: [ColumnSpec; 6] = [
        (Column::Name, "name", 118.0),
        (Column::Damage, "damage_short", 58.0),
        (Column::Penetration, "penetration_short", 50.0),
        (Column::Class, "class", 52.0),
        (Column::Armor, "armor_short", 54.0),
        (Column::Fragmentation, "fragmentation_short", 48.0),
    ];
    /// All calibers: several rounds share a short name ("BS", "BP"), so the
    /// caliber is written.
    const ALL_CALIBERS: [ColumnSpec; 6] = [
        (Column::Name, "name", 84.0),
        (Column::Caliber, "caliber", 88.0),
        (Column::Damage, "damage_short", 58.0),
        (Column::Penetration, "penetration_short", 50.0),
        (Column::Class, "class", 52.0),
        (Column::Fragmentation, "fragmentation_short", 48.0),
    ];
}

struct AmmoApp {
    texts: &'static Texts,
    labels: &'static labels::Labels,
    rounds: Vec<Round>,
    calibers: Vec<Caliber>,
    selected: Selection,
    /// Sorted column, descending.
    sort: (Column, bool),
    toggle: Option<Hotkey>,
    /// Round under the cursor (chart or table), found on the previous frame.
    hovered: Option<usize>,
    search: String,
    /// Rounds found by the search, by index; `None` without a search.
    found: Option<Vec<bool>>,
    /// Remembers the calibers (`None` in tests and documentation images).
    store: Option<ConfigStore>,
}

impl AmmoApp {
    fn new(catalog: &Catalog, ui: Locale, toggle: Option<Hotkey>, calibers: &[String], store: Option<ConfigStore>) -> Self {
        let rounds: Vec<Round> = ammo::rounds(catalog.items())
            .map(|(item, stats)| Round {
                name: item.display_name(),
                short_name: if item.short_name.is_empty() { item.display_name() } else { item.short_name.clone() },
                caliber: stats.caliber.clone(),
                stats: stats.clone(),
            })
            .collect();
        let mut groups: Vec<Caliber> = Vec::new();
        for r in &rounds {
            match groups.iter_mut().find(|c| c.code == r.caliber) {
                Some(c) => c.rounds += 1,
                None => groups.push(Caliber { code: r.caliber.clone(), label: ammo::caliber_label(&r.caliber).to_owned(), rounds: 1 }),
            }
        }
        groups.sort_by(|a, b| caliber_order(&a.label).partial_cmp(&caliber_order(&b.label)).unwrap_or(std::cmp::Ordering::Equal));
        // A caliber that left the game is forgotten.
        let known = calibers.iter().filter(|c| groups.iter().any(|g| g.code == **c)).cloned();
        AmmoApp {
            texts: crate::i18n::texts(ui),
            labels: labels::for_locale(ui),
            selected: Selection::new(known),
            rounds,
            calibers: groups,
            sort: (Column::Penetration, true),
            toggle,
            hovered: None,
            search: String::new(),
            found: None,
            store,
        }
    }

    fn t(&self, key: &str) -> &'static str {
        self.texts.get(&format!("ammo.{key}"))
    }

    fn select(&mut self, code: Option<&str>) {
        match code {
            Some(c) => self.selected.toggle(c),
            None => self.selected = Selection::default(),
        }
        if self.sort.0 == Column::Caliber && !self.selected.0.is_empty() {
            self.sort = (Column::Penetration, true);
        }
        let codes = self.selected.codes();
        if let Some(store) = &self.store {
            // The settings may have changed since this window opened.
            let saved = store.reload().and_then(|_| store.update(|s| s.ammo.calibers = codes));
            if let Err(e) = saved {
                tracing::warn!("calibers not saved: {e}");
            }
        }
    }

    /// A search looks in every caliber, whatever the selection.
    fn set_search(&mut self, search: String) {
        let wanted = words(&search);
        self.found = (!wanted.is_empty()).then(|| self.rounds.iter().map(|r| r.matches(&wanted)).collect());
        self.search = search;
    }

    fn is_shown(&self, i: usize) -> bool {
        match &self.found {
            Some(found) => found[i],
            None => self.selected.0.is_empty() || self.selected.slot(&self.rounds[i].caliber).is_some(),
        }
    }

    fn shown(&self) -> Vec<usize> {
        (0..self.rounds.len()).filter(|&i| self.is_shown(i)).collect()
    }

    fn rounds_found(&self, caliber: &Caliber) -> usize {
        match &self.found {
            Some(found) => self.rounds.iter().zip(found).filter(|(r, found)| **found && r.caliber == caliber.code).count(),
            None => caliber.rounds,
        }
    }

    /// Place of a caliber in the list on the left.
    fn caliber_rank(&self, code: &str) -> usize {
        self.calibers.iter().position(|c| c.code == code).unwrap_or(usize::MAX)
    }

    /// Rounds of the table, sorted.
    fn table_order(&self) -> Vec<usize> {
        let mut v = self.shown();
        let (column, descending) = self.sort;
        v.sort_by(|&a, &b| {
            let (x, y) = (&self.rounds[a], &self.rounds[b]);
            let (s, t) = (&x.stats, &y.stats);
            let o = match column {
                Column::Name => x.short_name.to_lowercase().cmp(&y.short_name.to_lowercase()),
                Column::Caliber => self.caliber_rank(&x.caliber).cmp(&self.caliber_rank(&y.caliber)),
                Column::Damage => s.damage.cmp(&t.damage),
                Column::Penetration | Column::Class => s.penetration.cmp(&t.penetration),
                Column::Armor => s.armor_damage.cmp(&t.armor_damage),
                Column::Fragmentation => s.fragmentation.total_cmp(&t.fragmentation),
            };
            let o = if descending { o.reverse() } else { o };
            o.then_with(|| x.name.cmp(&y.name))
        });
        v
    }
}

/// "8 × 39" for buckshot: the damage of each projectile.
fn damage(s: &AmmoStats) -> String {
    if s.projectiles > 1 { format!("{} × {}", s.projectiles, s.damage) } else { s.damage.to_string() }
}

fn armor_class(s: &AmmoStats) -> String {
    s.armor_class().map_or_else(|| "–".to_owned(), |c| c.to_string())
}

fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

/// Calibers by bullet diameter in millimeters: names in inches (".45 ACP")
/// are converted, gauges come last.
fn caliber_order(label: &str) -> (bool, f32, String) {
    let number: String = label.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let value = number.parse::<f32>().unwrap_or(f32::MAX);
    (label.contains('/'), if label.starts_with('.') { value * 25.4 } else { value }, label.to_owned())
}

/// Scales of the chart, fitted to the rounds shown.
struct Axes {
    plot: Rect,
    x_range: (f32, f32),
    y_range: (f32, f32),
}

impl Axes {
    fn new<'a>(plot: Rect, rounds: impl Iterator<Item = &'a AmmoStats>) -> Self {
        let (mut dmg, mut pen) = (0u32, 0u32);
        for s in rounds {
            dmg = dmg.max(s.damage);
            pen = pen.max(s.penetration);
        }
        // Both scales start at 0, and all armor classes stay visible.
        let top = |v: u32, step: u32| ((v / step + 1) * step) as f32;
        let classes = (MAX_ARMOR_CLASS * PENETRATION_PER_CLASS + 5) as f32;
        Axes { plot, x_range: (0.0, top(dmg, 20).max(60.0)), y_range: (0.0, top(pen, 10).max(classes)) }
    }

    fn x(&self, v: f32) -> f32 {
        self.plot.left() + v / self.x_range.1 * self.plot.width()
    }

    fn y(&self, v: f32) -> f32 {
        self.plot.bottom() - v / self.y_range.1 * self.plot.height()
    }

    fn pos(&self, s: &AmmoStats) -> Pos2 {
        Pos2::new(self.x(s.damage as f32), self.y(s.penetration as f32))
    }
}

/// Round values from 0 to `max`, at most about ten.
fn ticks(max: f32) -> impl Iterator<Item = f32> {
    let step = [10.0, 20.0, 50.0, 100.0].into_iter().find(|s| max / s <= 10.0).unwrap_or(200.0);
    (0..=(max / step) as u32).map(move |i| i as f32 * step)
}

/// Point names, placed without covering a point or another name.
struct Placed {
    bounds: Rect,
    taken: Vec<Rect>,
}

impl Placed {
    fn new(bounds: Rect, points: &[Pos2]) -> Self {
        Placed { bounds, taken: points.iter().map(|p| Rect::from_center_size(*p, Vec2::splat(10.0))).collect() }
    }

    /// Free place around `p` for a name of this size; `None` if there is none
    /// (the table and the hover still name the round).
    fn label(&mut self, p: Pos2, size: Vec2) -> Option<Rect> {
        let d = 9.0;
        let spots = [
            Pos2::new(p.x + d, p.y - size.y / 2.0),
            Pos2::new(p.x - d - size.x, p.y - size.y / 2.0),
            Pos2::new(p.x - size.x / 2.0, p.y - d - size.y + 2.0),
            Pos2::new(p.x - size.x / 2.0, p.y + d - 2.0),
        ];
        let free = spots
            .into_iter()
            .map(|at| Rect::from_min_size(at, size))
            .find(|r| self.bounds.contains_rect(*r) && !self.taken.iter().any(|t| t.intersects(*r)))?;
        self.taken.push(free);
        Some(free)
    }
}

/// Documentation image: the chart with three calibers, rendered off screen.
pub fn readme_shot(paths: &AppPaths, dir: &std::path::Path) -> Result<()> {
    let settings = ts_config::Settings {
        general: ts_config::settings::GeneralSettings {
            game_language: ts_config::LanguageSetting::Fixed(Locale::En),
            ..Default::default()
        },
        ..Default::default()
    };
    let catalog = local_catalog(&settings, paths)?;
    let calibers = ["Caliber556x45NATO", "Caliber545x39", "Caliber762x39"].map(str::to_owned);
    let mut app = AmmoApp::new(&catalog, Locale::En, settings.ammo.toggle, &calibers, None);
    // A round pointed at, with its statistics.
    app.hovered = app.rounds.iter().position(|r| r.short_name == "M855A1");
    shot(&mut app, &dir.join("ammo.png"))
}

/// Renders the window into an image, without showing it.
fn shot(app: &mut AmmoApp, file: &std::path::Path) -> Result<()> {
    const SCALE: f32 = 2.0;
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let size = LAYOUT * SCALE;
    let hovered = app.hovered;
    let canvas = crate::snapshot::Snapshot::new(ctx).render((size.x as u32, size.y as u32), SCALE, theme::color::WINDOW, |ui| {
        app.hovered = hovered;
        app.draw(ui);
    });
    let frame =
        ts_capture::Frame { width: canvas.width, height: canvas.height, origin: ts_platform::Point::new(0, 0), bgra: canvas.to_bgra() };
    frame.save_png(file)?;
    println!("ammo chart → {}", file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_core::{DataOrigin, FleaMarket, GameMode};

    /// Real rounds, from the embedded snapshot (never from the player's
    /// cache).
    fn catalog(locale: Locale) -> Catalog {
        let nowhere = std::env::temp_dir().join(format!("ts-ammo-none-{}", std::process::id()));
        let source = ts_data::HttpSource::new("https://localhost", Duration::from_secs(1), "test");
        ts_data::Loader::new(Arc::new(source), ts_data::DiskCache::new(nowhere)).load_local(GameMode::Regular, locale).expect("snapshot")
    }

    fn app(calibers: &[&str], store: Option<ConfigStore>) -> AmmoApp {
        let calibers: Vec<String> = calibers.iter().map(|c| (*c).to_owned()).collect();
        AmmoApp::new(&catalog(Locale::En), Locale::En, Some(Hotkey::must("F5")), &calibers, store)
    }

    /// One frame with these events; `true` if the window must close.
    fn frame(ctx: &egui::Context, app: &mut AmmoApp, events: Vec<egui::Event>) -> bool {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, LAYOUT)), events, ..Default::default() };
        let mut close = false;
        let mut out = ctx.run_ui(input, |ui| close |= app.draw(ui));
        out.textures_delta.clear();
        close
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers, repeat: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers }
    }

    #[test]
    fn the_snapshot_has_the_known_rounds() {
        let a = app(&[], None);
        let m995 = a.rounds.iter().find(|r| r.short_name == "M995").expect("M995");
        assert_eq!(m995.caliber, "Caliber556x45NATO");
        assert!(m995.stats.penetration >= 50 && m995.stats.damage > 30, "{:?}", m995.stats);
        assert!(a.calibers.iter().any(|c| c.label == "5.56x45" && c.rounds > 5));
        // Flares and grenades are not compared.
        assert!(a.calibers.iter().all(|c| !c.code.contains("26x75") && !c.code.contains("40mmRU")));
    }

    #[test]
    fn the_shortcut_and_escape_close_but_a_held_key_does_not() {
        let ctx = egui::Context::default();
        let mut a = app(&[], None);
        let none = egui::Modifiers::NONE;
        assert!(!frame(&ctx, &mut a, vec![]));
        assert!(frame(&ctx, &mut a, vec![key(egui::Key::F5, none, false)]));
        assert!(frame(&ctx, &mut a, vec![key(egui::Key::Escape, none, false)]));
        // Still held from the opening, or another shortcut.
        assert!(!frame(&ctx, &mut a, vec![key(egui::Key::F5, none, true)]));
        assert!(!frame(&ctx, &mut a, vec![key(egui::Key::F5, egui::Modifiers::SHIFT, false)]));
        a.toggle = None;
        assert!(!frame(&ctx, &mut a, vec![key(egui::Key::F5, none, false)]));
        assert!(frame(&ctx, &mut a, vec![key(egui::Key::Escape, none, false)]));
    }

    #[test]
    fn a_caliber_keeps_its_color_while_others_change() {
        let mut s = Selection::new(["a".to_owned(), "b".to_owned()]);
        s.toggle("c");
        assert_eq!((s.slot("a"), s.slot("b"), s.slot("c")), (Some(0), Some(1), Some(2)));
        s.toggle("a");
        assert_eq!((s.slot("a"), s.slot("b"), s.slot("c")), (None, Some(1), Some(2)));
        s.toggle("d");
        assert_eq!(s.slot("d"), Some(0));
        // Full: the oldest one (b) gives its place, the others do not move.
        s.toggle("e");
        assert_eq!((s.slot("b"), s.slot("c"), s.slot("d"), s.slot("e")), (None, Some(2), Some(0), Some(1)));
    }

    #[test]
    fn a_click_on_a_caliber_is_remembered_and_keeps_the_other_settings() {
        let dir = std::env::temp_dir().join(format!("ts-ammo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        let mut a = app(&[], Some(ConfigStore::open(&file).unwrap().0));
        // Changed in the settings window meanwhile.
        ConfigStore::open(&file).unwrap().0.update(|s| s.overlay.scale = 1.5).unwrap();

        let ctx = egui::Context::default();
        frame(&ctx, &mut a, vec![]);
        // First caliber, under "All calibers".
        let pos = Pos2::new(60.0, 44.0 + 4.0 + 28.0);
        let button =
            |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&ctx, &mut a, vec![egui::Event::PointerMoved(pos)]);
        frame(&ctx, &mut a, vec![button(true)]);
        frame(&ctx, &mut a, vec![button(false)]);
        let saved = ConfigStore::open(&file).unwrap().0.get();
        assert_eq!(saved.ammo.calibers, a.selected.codes());
        assert_eq!(saved.ammo.calibers.len(), 1);
        assert_eq!(saved.overlay.scale, 1.5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_table_sorts_and_filters() {
        let mut a = app(&["Caliber556x45NATO", "gone"], None);
        assert_eq!(a.selected.codes(), ["Caliber556x45NATO"], "unknown caliber dropped");
        let order = a.table_order();
        assert!(order.iter().all(|&i| a.rounds[i].caliber == "Caliber556x45NATO"));
        assert!(order.windows(2).all(|w| a.rounds[w[0]].stats.penetration >= a.rounds[w[1]].stats.penetration));
        a.select(None);
        a.sort = (Column::Caliber, false);
        let ranks: Vec<usize> = a.table_order().iter().map(|&i| a.caliber_rank(&a.rounds[i].caliber)).collect();
        assert!(ranks.is_sorted() && ranks.last() == Some(&(a.calibers.len() - 1)));
        // This column only exists for all calibers.
        a.select(Some("Caliber556x45NATO"));
        assert_eq!(a.sort, (Column::Penetration, true));
        a.sort = (Column::Damage, false);
        assert!(a.table_order().windows(2).all(|w| a.rounds[w[0]].stats.damage <= a.rounds[w[1]].stats.damage));
    }

    fn found(a: &mut AmmoApp, search: &str) -> Vec<String> {
        a.set_search(search.to_owned());
        a.table_order().iter().map(|&i| format!("{} {}", ammo::caliber_label(&a.rounds[i].caliber), a.rounds[i].short_name)).collect()
    }

    #[test]
    fn the_search_looks_in_every_caliber() {
        let mut a = app(&["Caliber12g"], None);
        // "7.62x25mm TT M995", shortened to "TT 995", is found by its full name.
        assert_eq!(found(&mut a, "m995"), ["5.56x45 M995", "7.62x25 TT TT 995"]);
        assert!(found(&mut a, "ap20").contains(&"12/70 AP-20".to_owned()));
        // Every word counts, in any order; the dot of a caliber is optional.
        let both = found(&mut a, "bp 7.62x39");
        assert!(both.contains(&"7.62x39 BP".to_owned()) && both.iter().all(|r| r.starts_with("7.62x39")), "{both:?}");
        assert_eq!(found(&mut a, "762x39 bp"), both);
        assert!(found(&mut a, "zzz").is_empty());
        // Nothing to look for: the chosen calibers are back.
        assert!(found(&mut a, " - ").iter().all(|r| r.starts_with("12/70")));
        assert_eq!(a.selected.codes(), ["Caliber12g"]);
    }

    #[test]
    fn typing_searches_and_escape_clears_before_closing() {
        let ctx = egui::Context::default();
        let mut a = app(&[], None);
        frame(&ctx, &mut a, vec![]);
        frame(&ctx, &mut a, vec![egui::Event::Text("m995".into())]);
        assert_eq!((a.search.as_str(), a.table_order().len()), ("m995", 2));
        let escape = || vec![key(egui::Key::Escape, egui::Modifiers::NONE, false)];
        assert!(!frame(&ctx, &mut a, escape()));
        assert_eq!((a.search.as_str(), a.table_order().len()), ("", a.rounds.len()));
        // The keyboard comes back to the search.
        frame(&ctx, &mut a, vec![]);
        frame(&ctx, &mut a, vec![egui::Event::Text("bp".into())]);
        assert_eq!(a.search, "bp");
        assert!(frame(&ctx, &mut a, vec![key(egui::Key::F5, egui::Modifiers::NONE, false)]), "the shortcut closes during a search");
        frame(&ctx, &mut a, escape());
        assert!(frame(&ctx, &mut a, escape()));
    }

    #[test]
    fn a_letter_as_shortcut_still_closes() {
        assert!(writes_text(&Hotkey::must("K")) && writes_text(&Hotkey::must("Shift+K")));
        assert!(!writes_text(&Hotkey::must("F5")) && !writes_text(&Hotkey::must("Ctrl+K")) && !writes_text(&Hotkey::must("Ctrl+Alt+K")));
        let ctx = egui::Context::default();
        let mut a = app(&[], None);
        a.toggle = Some(Hotkey::must("K"));
        frame(&ctx, &mut a, vec![]);
        assert!(frame(&ctx, &mut a, vec![key(egui::Key::K, egui::Modifiers::NONE, false), egui::Event::Text("k".into())]));
        assert_eq!(a.search, "");
    }

    #[test]
    fn calibers_are_sorted_by_diameter() {
        let mut v = ["12/70", "9x19", ".45 ACP", "5.45x39", ".300 Blackout", "20/70"];
        v.sort_by(|a, b| caliber_order(a).partial_cmp(&caliber_order(b)).unwrap());
        assert_eq!(v, ["5.45x39", ".300 Blackout", "9x19", ".45 ACP", "12/70", "20/70"]);
    }

    #[test]
    fn the_window_fits_the_screen() {
        let r = window_rect(LAYOUT, ts_platform::Rect::new(0, 0, 2560, 1440), 0.7);
        assert_eq!((r.height(), r.width()), (1008, 1652));
        assert_eq!((r.left, r.top), (454, 216));
        // Narrow or portrait screen: limited by the width, second screen kept.
        let r = window_rect(LAYOUT, ts_platform::Rect::new(2560, 0, 3640, 1920), 1.0);
        assert!(r.left >= 2560 && r.right <= 3640 && r.top >= 0 && r.bottom <= 1920, "{r:?}");
    }

    #[test]
    fn names_never_overlap() {
        let points = [Pos2::new(50.0, 50.0), Pos2::new(56.0, 52.0), Pos2::new(60.0, 48.0)];
        let mut placed = Placed::new(Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0)), &points);
        let rects: Vec<Rect> = points.iter().filter_map(|&p| placed.label(p, Vec2::new(30.0, 12.0))).collect();
        assert!(!rects.is_empty());
        for (i, a) in rects.iter().enumerate() {
            assert!(rects[i + 1..].iter().all(|b| !a.intersects(*b)), "{rects:?}");
        }
    }

    #[test]
    fn no_data_is_said() {
        let empty = Catalog::new(GameMode::Regular, Locale::En, DataOrigin::Empty, 0, vec![], vec![], FleaMarket::default());
        let mut a = AmmoApp::new(&empty, Locale::En, None, &[], None);
        assert!(!frame(&egui::Context::default(), &mut a, vec![]));
    }

    /// Off-screen render for review: `RUBLENS_SHOTS=<dir> cargo test -p rublens
    /// review_ -- --ignored`.
    #[test]
    #[ignore = "writes images for a manual review"]
    fn review_ammo() {
        let dir = std::path::PathBuf::from(std::env::var("RUBLENS_SHOTS").expect("RUBLENS_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        for (ui, code) in [(Locale::Fr, "fr"), (Locale::En, "en")] {
            for (name, calibers) in
                [("all", vec![]), ("one", vec!["Caliber545x39"]), ("three", vec!["Caliber556x45NATO", "Caliber762x39", "Caliber12g"])]
            {
                let calibers: Vec<String> = calibers.into_iter().map(str::to_owned).collect();
                let mut a = AmmoApp::new(&catalog(Locale::En), ui, Some(Hotkey::must("F5")), &calibers, None);
                if name != "three" {
                    a.hovered = a.rounds.iter().position(|r| r.short_name == "BT");
                }
                shot(&mut a, &dir.join(format!("{code}-ammo-{name}.png"))).unwrap();
            }
            for (name, search) in [("search", "bp"), ("search-caliber", "5.45"), ("search-none", "zzz")] {
                let mut a = AmmoApp::new(&catalog(Locale::En), ui, Some(Hotkey::must("F5")), &["Caliber762x39".to_owned()], None);
                a.set_search(search.to_owned());
                shot(&mut a, &dir.join(format!("{code}-ammo-{name}.png"))).unwrap();
            }
        }
    }
}
