//! Ammo chart: `rublens --ammo`, opened over the game by its shortcut.
//!
//! Damage and penetration of every round, like the tarkov.dev chart, drawn
//! from the item data the application already keeps on disk: no request, no
//! browser. Separate process, like the settings: nothing stays in memory once
//! it is closed. The same shortcut or Esc closes it; Esc first empties the
//! search.

use crate::i18n::Texts;
use crate::labels;
use crate::ui_kit::{self, BAR, BORDER, FIELD, GOLD, GROUND, MUTED, PANEL, TEXT, event_hotkey};
use crate::window_place::PlaceKeeper;
use anyhow::{Context, Result, anyhow};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2};
use std::sync::Arc;
use std::time::Duration;
use ts_config::settings::MAX_AMMO_CALIBERS;
use ts_config::{AppPaths, ConfigStore, Hotkey};
use ts_core::ammo::{self, AmmoStats, MAX_ARMOR_CLASS, PENETRATION_PER_CLASS};
use ts_core::{Catalog, Locale, text::normalize};

/// Size of the layout in points; the window is scaled to the game screen.
const LAYOUT: Vec2 = Vec2::new(1180.0, 720.0);
/// Above this many rounds found, their names would cover the chart.
const MAX_NAMED: usize = 60;
/// Largest share of the screen width taken by the window.
const MAX_WIDTH: f32 = 0.96;

const GRID: Color32 = Color32::from_rgb(0x2C, 0x3E, 0x49);
const NEUTRAL: Color32 = Color32::from_rgb(0x9A, 0x9C, 0x96);
/// One color and one shape per compared caliber. These three pass the
/// all-pairs color-blindness checks on this background; a fourth would not.
const SERIES: [Color32; MAX_AMMO_CALIBERS] =
    [Color32::from_rgb(0x33, 0x8C, 0xED), Color32::from_rgb(0xE7, 0x66, 0x24), Color32::from_rgb(0x00, 0xA8, 0x88)];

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
            .with_icon(crate::ui_kit::window_icon())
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
            ui_kit::apply(&cc.egui_ctx);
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

    /// Draws the window; `true` if it must close.
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        // A shortcut that is a letter is written in the search, once clicked.
        let field = ui.scope_id().with("search");
        let writing = self.toggle.as_ref().is_some_and(writes_text) && ui.memory(|m| m.has_focus(field));
        let (escape, toggled) = ui.input(|i| {
            let escape = i.events.iter().any(|ev| matches!(ev, egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }));
            (escape, self.toggle.is_some() && !writing && i.events.iter().any(|ev| event_hotkey(ev) == self.toggle))
        });
        let mut close = toggled || (escape && self.search.is_empty());
        if escape && !close {
            self.set_search(String::new());
        }
        let full = ui.max_rect();
        ui.painter().rect_stroke(full, 0.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);

        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 44.0));
        close |= self.header(ui, header);
        if !self.rounds.is_empty() {
            let left = full.right() - 20.0 - 392.0 - 9.0;
            self.search_field(
                ui,
                field,
                Rect::from_min_max(Pos2::new(left, header.top() + 8.0), Pos2::new(left + 226.0, header.bottom() - 8.0)),
            );
        }
        let body = Rect::from_min_max(Pos2::new(full.left() + 22.0, header.bottom() + 20.0), full.max - Vec2::splat(20.0));
        if self.rounds.is_empty() {
            ui.painter().text(body.center(), Align2::CENTER_CENTER, self.t("no_data"), FontId::proportional(16.0), MUTED);
            return close;
        }
        let calibers = Rect::from_min_size(body.min, Vec2::new(138.0, body.height()));
        let table = Rect::from_min_max(Pos2::new(body.right() - 392.0, body.top()), body.max);
        let chart = Rect::from_min_max(Pos2::new(calibers.right() + 26.0, body.top()), Pos2::new(table.left() - 26.0, body.bottom()));

        for (rect, accent) in [(calibers, ui_kit::GOLD), (chart, ui_kit::BLUE), (table, ui_kit::CORAL)] {
            ui.painter().add(ui_kit::panel_shape(rect.expand(9.0), accent));
        }
        let hovered = self.hovered.take();
        let mut clicked = None;
        self.caliber_list(ui, calibers, &mut clicked);
        self.chart(ui, chart, hovered, &mut clicked);
        self.table(ui, table, hovered);
        if self.hovered != hovered {
            ui.ctx().request_repaint();
        }
        if let Some(code) = clicked {
            // Shows what was clicked rather than what was searched.
            self.set_search(String::new());
            self.select(code.as_deref());
        }
        close
    }

    /// Title, how to close, close button. Dragging it moves the window.
    fn header(&self, ui: &mut egui::Ui, rect: Rect) -> bool {
        let drag = ui.interact(rect, ui.scope_id().with("drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let p = ui.painter();
        p.rect_filled(rect.shrink(1.0), 0.0, BAR);
        let y = rect.center().y;
        let t = p.text(Pos2::new(rect.left() + 14.0, y), Align2::LEFT_CENTER, self.t("title"), ui_kit::display(18.0), GOLD);
        p.text(Pos2::new(t.right() + 14.0, y + 1.0), Align2::LEFT_CENTER, self.t("hint"), FontId::proportional(13.0), MUTED);
        let button = Rect::from_center_size(Pos2::new(rect.right() - 24.0, y), Vec2::splat(28.0));
        let r = ui.interact(button, ui.scope_id().with("close"), Sense::click());
        let color = if r.hovered() { Color32::WHITE } else { MUTED };
        let (c, d) = (button.center(), 5.5);
        ui.painter().line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], Stroke::new(1.6, color));
        ui.painter().line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], Stroke::new(1.6, color));
        let keys = match &self.toggle {
            Some(h) => self.t("close_with").replace("{}", &self.labels.key(h)),
            None => self.t("close_with_esc").to_owned(),
        };
        ui.painter().text(Pos2::new(button.left() - 8.0, y + 1.0), Align2::RIGHT_CENTER, keys, FontId::proportional(13.0), MUTED);
        r.clicked()
    }

    /// Has the keyboard from the start: typing is enough.
    fn search_field(&mut self, ui: &mut egui::Ui, id: egui::Id, rect: Rect) {
        let clear = Rect::from_center_size(Pos2::new(rect.right() - 14.0, rect.center().y), Vec2::splat(20.0));
        let mut search = self.search.clone();
        let margin = egui::Margin { left: 8, right: 26, top: 0, bottom: 0 };
        let field = egui::TextEdit::singleline(&mut search)
            .id(id)
            .hint_text(self.t("search"))
            .font(FontId::proportional(14.0))
            .margin(margin)
            .align(egui::Align2::LEFT_CENTER)
            .char_limit(40);
        let field = ui.put(rect, field);
        if !self.toggle.as_ref().is_some_and(writes_text) && ui.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
        if !search.is_empty() {
            let r = ui.interact(clear, id.with("clear"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let stroke = Stroke::new(1.4, if r.hovered() { Color32::WHITE } else { MUTED });
            let (c, d) = (clear.center(), 4.0);
            ui.painter().line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], stroke);
            ui.painter().line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], stroke);
            if r.clicked() {
                search.clear();
            }
        }
        if search != self.search {
            self.set_search(search);
            ui.ctx().request_repaint();
        }
    }

    fn caliber_list(&self, ui: &mut egui::Ui, rect: Rect, clicked: &mut Option<Option<String>>) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("calibers"));
        ui.spacing_mut().item_spacing.y = 0.0;
        // Every caliber fits without scrolling, down to a readable height.
        let rows = self.calibers.len() + 1;
        let h = (rect.height() / rows as f32).clamp(19.0, 26.0);
        egui::ScrollArea::vertical().id_salt("calibers_scroll").auto_shrink(false).show(&mut ui, |ui| {
            if caliber_row(ui, h, self.t("all_calibers"), None, None, self.found.is_none() && self.selected.0.is_empty()).clicked() {
                *clicked = Some(None);
            }
            for c in &self.calibers {
                let slot = self.selected.slot(&c.code);
                let rounds = match &self.found {
                    Some(found) => self.rounds.iter().zip(found).filter(|(r, found)| **found && r.caliber == c.code).count(),
                    None => c.rounds,
                };
                if caliber_row(ui, h, &c.label, Some(rounds), slot, slot.is_some()).clicked() {
                    *clicked = Some(Some(c.code.clone()));
                }
            }
        });
    }

    fn chart(&mut self, ui: &mut egui::Ui, rect: Rect, highlighted: Option<usize>, clicked: &mut Option<Option<String>>) {
        let plot = Rect::from_min_max(rect.min + Vec2::new(34.0, 22.0), rect.max - Vec2::new(14.0, 40.0));
        let shown = self.shown();
        // One scale for every search: the points stay in place while typing.
        let scaled = |i: &usize| self.found.is_some() || self.is_shown(*i);
        let axes = Axes::new(plot, (0..self.rounds.len()).filter(scaled).map(|i| &self.rounds[i].stats));
        let painter = ui.painter().with_clip_rect(rect);
        let small = FontId::proportional(12.0);

        // Armor classes: penetration levels, named on the right.
        for class in 1..=MAX_ARMOR_CLASS {
            let y = axes.y((class * PENETRATION_PER_CLASS) as f32);
            painter.hline(plot.x_range(), y, Stroke::new(1.0, GRID));
            let label = self.t("class_n").replace("{}", &class.to_string());
            painter.text(Pos2::new(plot.right(), y - 2.0), Align2::RIGHT_BOTTOM, label, small.clone(), MUTED);
        }
        for v in ticks(axes.y_range.1) {
            painter.text(Pos2::new(plot.left() - 8.0, axes.y(v)), Align2::RIGHT_CENTER, format!("{v:.0}"), small.clone(), MUTED);
        }
        for v in ticks(axes.x_range.1) {
            let x = axes.x(v);
            painter.vline(x, plot.y_range(), Stroke::new(1.0, GRID.gamma_multiply(0.6)));
            painter.text(Pos2::new(x, plot.bottom() + 6.0), Align2::CENTER_TOP, format!("{v:.0}"), small.clone(), MUTED);
        }
        painter.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, BORDER));
        painter.text(rect.left_top(), Align2::LEFT_TOP, self.t("penetration"), small.clone(), TEXT);
        painter.text(Pos2::new(plot.right(), rect.bottom()), Align2::RIGHT_BOTTOM, self.t("damage"), small.clone(), TEXT);

        // The other rounds stay as a faint background.
        let back = painter.with_clip_rect(plot.expand(4.0));
        for i in (0..self.rounds.len()).filter(|&i| !self.is_shown(i)) {
            back.circle_filled(axes.pos(&self.rounds[i].stats), 2.0, NEUTRAL.gamma_multiply(0.22));
        }
        let points: Vec<Pos2> = shown.iter().map(|&i| axes.pos(&self.rounds[i].stats)).collect();
        for (&i, &p) in shown.iter().zip(&points) {
            marker(&painter, p, self.selected.slot(&self.rounds[i].caliber));
        }
        let named = if self.found.is_some() { shown.len() <= MAX_NAMED } else { !self.selected.0.is_empty() };
        if named {
            let mut placed = Placed::new(rect, &points);
            for (&i, &p) in shown.iter().zip(&points) {
                let galley = painter.layout_no_wrap(self.rounds[i].short_name.clone(), small.clone(), TEXT);
                if let Some(at) = placed.label(p, galley.size()) {
                    painter.galley(at.min, galley, TEXT);
                }
            }
        }

        // Nearest round under the cursor; a click selects its caliber.
        let response = ui.interact(rect, ui.scope_id().with("chart"), Sense::click());
        if let Some(cursor) = response.hover_pos() {
            let nearest = shown
                .iter()
                .zip(&points)
                .map(|(&i, p)| (i, p.distance(cursor)))
                .filter(|(_, d)| *d <= 14.0)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = nearest {
                self.hovered = Some(i);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    *clicked = Some(Some(self.rounds[i].caliber.clone()));
                }
            }
        }
        if let Some(i) = self.hovered.or(highlighted)
            && let Some(k) = shown.iter().position(|&s| s == i)
        {
            painter.circle_stroke(points[k], 9.0, Stroke::new(1.6, GOLD));
            self.details(&painter, rect, points[k], &self.rounds[i]);
        }
    }

    /// Statistics of the highlighted round, next to its point.
    fn details(&self, painter: &egui::Painter, bounds: Rect, at: Pos2, r: &Round) {
        let l = self.labels;
        let s = &r.stats;
        let lines = [
            l.pair(self.t("damage"), &damage(s)),
            l.pair(self.t("penetration"), &s.penetration.to_string()),
            l.pair(self.t("armor_class"), &armor_class(s)),
            l.pair(self.t("armor_damage"), &format!("{} %", s.armor_damage)),
            l.pair(self.t("fragmentation"), &percent(s.fragmentation)),
            l.pair(self.t("speed"), &format!("{} m/s", s.speed)),
        ];
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = 260.0;
        let format = |size: f32, color: Color32| egui::TextFormat { font_id: FontId::proportional(size), color, ..Default::default() };
        job.append(&r.name, 0.0, format(14.0, GOLD));
        job.append(&format!("\n{}", ammo::caliber_label(&r.caliber)), 0.0, format(12.0, MUTED));
        for line in lines {
            job.append(&format!("\n{line}"), 0.0, format(13.0, TEXT));
        }
        let galley = painter.layout_job(job);
        let size = galley.size() + Vec2::new(20.0, 16.0);
        let x = if at.x + 16.0 + size.x <= bounds.right() { at.x + 16.0 } else { at.x - 16.0 - size.x };
        let y = (at.y - size.y / 2.0).clamp(bounds.top(), (bounds.bottom() - size.y).max(bounds.top()));
        let frame = Rect::from_min_size(Pos2::new(x.max(bounds.left()), y), size);
        painter.rect(frame, 3.0, FIELD, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        painter.galley(frame.min + Vec2::new(10.0, 8.0), galley, TEXT);
    }

    fn table(&mut self, ui: &mut egui::Ui, rect: Rect, highlighted: Option<usize>) {
        const ROW: f32 = 23.0;
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW));
        let columns = if self.found.is_some() || self.selected.0.is_empty() { Column::ALL_CALIBERS } else { Column::COMPARED };
        let mut x = rect.left() + 8.0;
        for (column, key, width) in columns {
            let cell = Rect::from_min_size(Pos2::new(x, header.top()), Vec2::new(width, ROW));
            x += width;
            let r = ui.interact(cell, ui.scope_id().with(("column", key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                // Statistics start from the highest, texts from A.
                self.sort = if self.sort.0 == column { (column, !self.sort.1) } else { (column, !column.is_text()) };
            }
            let color = if self.sort.0 == column {
                GOLD
            } else if r.hovered() {
                TEXT
            } else {
                MUTED
            };
            let (at, align) = cell_anchor(column, cell);
            ui.painter().text(at, align, self.t(key), FontId::proportional(12.5), color);
        }
        ui.painter().hline(rect.x_range(), header.bottom(), Stroke::new(1.0, BORDER));

        let order = self.table_order();
        let body = Rect::from_min_max(Pos2::new(rect.left(), header.bottom() + 2.0), rect.max);
        if order.is_empty() {
            ui.painter().text(
                body.center_top() + Vec2::new(0.0, 24.0),
                Align2::CENTER_TOP,
                self.t("not_found"),
                FontId::proportional(13.5),
                MUTED,
            );
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("rounds"));
        child.spacing_mut().item_spacing.y = 0.0;
        let mut hovered = None;
        egui::ScrollArea::vertical().id_salt("rounds_scroll").auto_shrink(false).show_rows(&mut child, ROW, order.len(), |ui, range| {
            for &i in &order[range] {
                let r = &self.rounds[i];
                let (row, response) = ui.allocate_exact_size(Vec2::new(rect.width(), ROW), Sense::hover());
                if response.hovered() {
                    hovered = Some(i);
                }
                if highlighted == Some(i) || response.hovered() {
                    ui.painter().rect_filled(row, 2.0, GOLD.gamma_multiply(0.14));
                }
                let mut x = row.left() + 8.0;
                for (column, _, width) in columns {
                    let cell = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(width, ROW));
                    x += width;
                    let s = &r.stats;
                    let text = match column {
                        Column::Name => r.short_name.clone(),
                        Column::Caliber => ammo::caliber_label(&r.caliber).to_owned(),
                        Column::Damage => damage(s),
                        Column::Penetration => s.penetration.to_string(),
                        Column::Class => armor_class(s),
                        Column::Armor => format!("{} %", s.armor_damage),
                        Column::Fragmentation => percent(s.fragmentation),
                    };
                    let (at, align) = cell_anchor(column, cell);
                    let slot = self.selected.slot(&r.caliber).filter(|_| column == Column::Name);
                    let at = if slot.is_some() { at + Vec2::new(16.0, 0.0) } else { at };
                    if slot.is_some() {
                        marker(ui.painter(), Pos2::new(cell.left() + 5.0, cell.center().y), slot);
                    }
                    let color = if column == Column::Caliber { MUTED } else { TEXT };
                    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                    painter.text(at, align, text, FontId::proportional(13.5), color);
                }
            }
        });
        if hovered.is_some() {
            self.hovered = hovered;
        }
    }
}

/// Text anchor of a table cell: texts on the left, numbers on the right.
fn cell_anchor(column: Column, cell: Rect) -> (Pos2, Align2) {
    if column.is_text() { (cell.left_center(), Align2::LEFT_CENTER) } else { (cell.right_center(), Align2::RIGHT_CENTER) }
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

fn caliber_row(ui: &mut egui::Ui, height: f32, label: &str, rounds: Option<usize>, slot: Option<usize>, active: bool) -> egui::Response {
    let (row, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(row, 3.0, GOLD.gamma_multiply(if active { 0.14 } else { 0.07 }));
    }
    if slot.is_some() {
        marker(p, Pos2::new(row.left() + 11.0, row.center().y), slot);
    }
    // Nothing found by the search in this caliber.
    let color = if rounds == Some(0) {
        MUTED.gamma_multiply(0.5)
    } else if active {
        Color32::WHITE
    } else {
        TEXT
    };
    p.text(Pos2::new(row.left() + 22.0, row.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.5), color);
    if let Some(n) = rounds.filter(|n| *n > 0) {
        p.text(Pos2::new(row.right() - 6.0, row.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(12.0), MUTED);
    }
    response
}

/// Point of a round: color **and** shape of its caliber, neutral when no
/// caliber is selected. The dark ring separates points that overlap.
fn marker(painter: &egui::Painter, p: Pos2, slot: Option<usize>) {
    let ring = Stroke::new(1.5, PANEL);
    let polygon = |points: &[(f32, f32)], color| {
        let points = points.iter().map(|&(x, y)| p + Vec2::new(x, y)).collect();
        painter.add(Shape::convex_polygon(points, color, ring));
    };
    match slot {
        Some(0) => {
            painter.circle(p, 5.0, SERIES[0], ring);
        }
        Some(1) => polygon(&[(0.0, -6.5), (6.5, 0.0), (0.0, 6.5), (-6.5, 0.0)], SERIES[1]),
        Some(n) => polygon(&[(0.0, -6.0), (6.0, 4.8), (-6.0, 4.8)], SERIES[n.min(SERIES.len() - 1)]),
        None => {
            painter.circle(p, 4.0, NEUTRAL, ring);
        }
    }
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
    ui_kit::apply(&ctx);
    let size = LAYOUT * SCALE;
    let hovered = app.hovered;
    let canvas = crate::snapshot::Snapshot::new(ctx).render((size.x as u32, size.y as u32), SCALE, GROUND, |ui| {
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
        let pos = Pos2::new(60.0, 44.0 + 20.0 + 26.0 + 8.0);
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
