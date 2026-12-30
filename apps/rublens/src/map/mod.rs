//! Raid map: `rublens --map`, opened when a raid loads.
//!
//! The game writes the position in the name of each screenshot the player
//! takes: the map shows it, and passes it on to the mates who share an invite
//! code. Separate process, like the ammo chart: nothing stays in memory out of
//! a raid. The window never takes the focus from the game, except to type a
//! name or a code.

mod bring;
mod cards;
mod details;
mod icons;
mod load;
mod paint;
mod panels;
mod pins;
mod view;
mod views;
mod worker;

use crate::i18n::Texts;
use crate::ui_kit::{self, GROUND, window_icon};
use crate::window_place::Anchor;
use anyhow::{Result, anyhow};
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, Rect, Vec2};
pub use load::key_maps;
use load::{Loaded, Picture, Source, TileImage};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};
use ts_config::{AppPaths, ConfigStore, MapSettings, Settings, WindowPlace};
use ts_core::Locale;
use ts_group::{Event, InviteCode, Mark, Roster, Status};
use ts_map::{Layer, Vec3, meta};
use ts_platform::game_logs::Raid;
use ts_platform::system::QuietWindow;
use view::View;
use views::Views;
use worker::{Order, Squad, Update, Worker};

/// A picture that did not come is asked for again after this.
const PICTURE_RETRY: Duration = Duration::from_secs(60);
const LOCK: &str = "RublensMap";
/// Shown when no map was before.
const FIRST_MAP: &str = "customs";
/// Ages on screen and settings are looked at this often: the rest of the time,
/// nothing is drawn unless something moves.
const REFRESH: Duration = Duration::from_secs(10);
/// Meters shown at least around a position when the map moves to it.
const AROUND: f32 = 320.0;
/// Closest zoom, in points per meter.
const CLOSEST: f32 = 16.0;
/// Smallest window, in physical pixels at 100 %.
const MIN_WINDOW: (u32, u32) = (420, 260);

/// Folder of the game screenshots: the one of the settings, else the usual one.
fn screenshots_dir(settings: &Settings) -> Option<std::path::PathBuf> {
    ts_platform::game_logs::typed_dir(&settings.map.screenshots_dir).or_else(ts_platform::screenshots::default_dir)
}

/// Raid whose screenshots are no longer of use.
#[derive(Default)]
pub struct Purge {
    raid: Option<String>,
}

impl Purge {
    /// `raid`: start of the current raid. Start of the one that just ended, and
    /// of the one that followed at once, if any.
    fn over(&mut self, raid: Option<&str>) -> Option<(String, Option<String>)> {
        if self.raid.as_deref() == raid {
            return None;
        }
        let ended = std::mem::replace(&mut self.raid, raid.map(str::to_owned))?;
        Some((ended, self.raid.clone()))
    }

    /// Moves the screenshots of the raid that just ended to the Recycle Bin.
    pub fn follow(&mut self, raid: Option<&str>, settings: &Settings) {
        let Some((since, until)) = self.over(raid).filter(|_| settings.map.purge_screenshots) else { return };
        let Some(dir) = screenshots_dir(settings) else { return };
        // The Recycle Bin can take a while.
        std::thread::spawn(move || match ts_platform::screenshots::purge(&dir, &since, until.as_deref()) {
            Ok(n) => tracing::info!("{n} screenshots of the raid moved to the Recycle Bin"),
            Err(e) => tracing::warn!("screenshots of the raid not removed: {e}"),
        });
    }
}

/// Asked from the window library, never set behind its back: it writes the
/// styles of the window again now and then.
fn level(on_top: bool) -> egui::WindowLevel {
    if on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }
}

fn title(locale: Locale) -> &'static str {
    crate::i18n::texts(locale).get("map.window_title")
}

pub fn run(paths: AppPaths) -> Result<()> {
    let Some(_instance) = ts_platform::system::single_instance(&paths.lock_name(LOCK)) else { return Ok(()) };
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();
    let locale = settings.general.ui_language.resolve(ts_platform::system::user_locale());
    let title = title(locale);
    let place = window_place(settings.map.window);
    let hide_from_captures = settings.overlay.hide_from_captures;
    let standard = settings.map.standard_window;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        // The map is made of plain triangles: their edges are smoothed here.
        multisampling: 4,
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_icon(window_icon())
            .with_inner_size([place.width() as f32, place.height() as f32])
            .with_min_inner_size([MIN_WINDOW.0 as f32, MIN_WINDOW.1 as f32])
            .with_decorations(standard)
            .with_resizable(standard)
            .with_active(false)
            .with_window_level(level(settings.map.on_top)),
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            ui_kit::apply(&cc.egui_ctx);
            let window = QuietWindow::find(title);
            match window {
                Some(w) => {
                    if !standard {
                        w.set_typing(false, &mut None);
                    }
                    w.place(place);
                    let ctx = cc.egui_ctx.clone();
                    w.on_move(move || ctx.request_repaint());
                    if hide_from_captures {
                        w.hide_from_captures();
                    }
                }
                None => tracing::warn!("map: window not placed"),
            }
            let screenshots = screenshots_dir(&settings);
            let game_open = || ts_platform::game::find_game_window().is_some();
            let ctx = cc.egui_ctx.clone();
            let worker = Worker::start(settings.general.game_dir.clone(), screenshots, game_open, move || ctx.request_repaint())?;
            let mut app = MapApp::new(&settings, &paths, locale, cc.egui_ctx.clone());
            app.config_mtime = mtime(&paths);
            app.worker = Some(worker);
            app.store = Some(store);
            app.views = Views::load(paths.cache_dir.join("map-views.json"));
            app.window = window;
            app.anchor = Some(Anchor::new(place));
            app.join_saved();
            app.show_map(first_map(&settings.map));
            Ok(Box::new(Window(app)))
        }),
    )
    .map_err(|e| anyhow!("map: {e}"))
}

/// Saved place if it is still on a screen; otherwise most of another screen
/// than the one of the game, or a corner of it.
fn window_place(saved: Option<WindowPlace>) -> ts_platform::Rect {
    let monitors: Vec<_> = ts_platform::display::monitors().into_iter().map(|m| (m.rect, m.work_rect, m.primary)).collect();
    let game = ts_platform::game::find_game_window().map(|g| g.client_rect);
    choose_place(saved, game, &monitors)
}

fn choose_place(
    saved: Option<WindowPlace>,
    game: Option<ts_platform::Rect>,
    monitors: &[(ts_platform::Rect, ts_platform::Rect, bool)],
) -> ts_platform::Rect {
    if let Some(p) = saved {
        let rect = ts_platform::Rect::from_xywh(p.x, p.y, p.width.max(MIN_WINDOW.0), p.height.max(MIN_WINDOW.1));
        let screens: Vec<_> = monitors.iter().map(|(m, ..)| *m).collect();
        if crate::window_place::is_reachable(&p, &screens) {
            return rect;
        }
    }
    let of_game = |m: &ts_platform::Rect| game.map(|g| m.contains(g.center()));
    let other = monitors.iter().find(|(m, _, primary)| !of_game(m).unwrap_or(*primary));
    if let Some((_, work, _)) = other {
        let (w, h) = (work.width() * 9 / 10, work.height() * 9 / 10);
        return ts_platform::Rect::from_xywh(work.left + (work.width() - w) as i32 / 2, work.top + (work.height() - h) as i32 / 2, w, h);
    }
    let screen = game.or_else(|| monitors.first().map(|(m, ..)| *m)).unwrap_or(ts_platform::Rect::new(0, 0, 1920, 1080));
    let side = (screen.height() * 38 / 100).max(MIN_WINDOW.0);
    let margin = (screen.height() / 60) as i32;
    ts_platform::Rect::from_xywh(screen.right - side as i32 - margin, screen.top + margin, side, side)
}

/// The map shown last, even in another session. A raid shows its own after.
fn first_map(settings: &MapSettings) -> &str {
    // As it was saved: a night map is a variant, with its own markers.
    if meta::by_key(&settings.shown).is_some() { &settings.shown } else { FIRST_MAP }
}

fn mtime(paths: &AppPaths) -> Option<SystemTime> {
    std::fs::metadata(&paths.config_file).and_then(|m| m.modified()).ok()
}

/// The window: draws the map, and stops the worker when it closes.
struct Window(MapApp);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.0.draw(ui) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.0.views.save(true);
        self.0.save_place(true);
        if let Some(w) = &self.0.worker {
            w.quit();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Layers,
    Quests,
    /// What to bring for the quests.
    Bring,
    Squad,
}

/// Last position of the player.
struct Me {
    position: Vec3,
    heading: f32,
    at: SystemTime,
}

/// Movement of the window in progress: cursor and window at its start, and
/// which edges follow the cursor (left, right, bottom; none: the whole window).
struct Grab {
    cursor: ts_platform::Point,
    window: ts_platform::Rect,
    edges: (bool, bool, bool),
}

enum Ready {
    /// With the number of the request.
    Map(Box<Result<Loaded>>, u32),
    Floor(String, usize, Result<TileImage>),
    Picture(String, Result<egui::ColorImage>),
}

struct MapApp {
    texts: &'static Texts,
    ctx: egui::Context,
    settings: MapSettings,
    source: Source,
    paths: AppPaths,
    config_mtime: Option<SystemTime>,
    config_checked: Instant,
    /// `None` in tests and documentation images.
    store: Option<ConfigStore>,
    worker: Option<Worker>,
    window: Option<QuietWindow>,

    /// Map asked for: shown as soon as it is read.
    wanted: String,
    loading: bool,
    /// Number of the last request: the answers to the others are dropped.
    request: u32,
    floors_loading: Vec<usize>,
    map: Option<Loaded>,
    ready: (Sender<Ready>, Receiver<Ready>),
    /// Images of the tiled maps, by floor.
    tiles: Vec<(Option<usize>, egui::TextureHandle, [f32; 4])>,
    canvas: paint::Canvas,
    view: Option<View>,
    /// What each map showed last.
    views: Views,
    /// `None`: main floor.
    floor: Option<usize>,

    raid: Option<Raid>,
    me: Option<Me>,
    /// Screenshots of the raid, oldest first.
    path: Vec<(Vec3, SystemTime)>,
    /// Place this player shows to the squad.
    mark: Option<Mark>,
    roster: Roster,
    status: Status,
    code: Option<InviteCode>,

    panel: Option<Panel>,
    name_edit: String,
    code_edit: String,
    code_refused: bool,
    /// A screenshot was taken in a raid that the logs of the game do not tell.
    raid_missed: bool,
    /// Folder of the game given to the worker.
    game_dir: String,
    /// Is the window on top? The setting reaches it once it is shown.
    on_top_now: bool,
    /// Same for its frame.
    standard_now: bool,
    anchor: Option<Anchor>,
    /// A standard window has moved, not saved yet.
    moved: Option<Instant>,
    copied: Option<Instant>,
    /// Marker whose card stays open.
    pinned: Option<usize>,
    /// Markers whose list is open.
    group: Option<Vec<usize>>,
    /// Card under the cursor: its marker and its place.
    hover_card: Option<(usize, Rect)>,
    /// Spawn points that another one stands for.
    spare_spawns: HashSet<usize>,
    /// Portraits and items, by file. `None`: on their way, or not found.
    pictures: HashMap<String, Option<egui::TextureHandle>>,
    /// When each was last asked for.
    pictures_asked: HashMap<String, Instant>,
    /// Quest brought out until another click, and the one under the cursor.
    quest_chosen: Option<String>,
    quest_hovered: Option<String>,
    hover_from_panel: bool,
    /// Quests on the map; the others only show when they are brought out.
    quests_on: HashSet<String>,
    /// Quests that are over, shown again until the window closes.
    quests_again: BTreeSet<String>,
    quest_search: String,
    /// A text field is in use: the window needs the keyboard.
    typing: bool,
    /// The window had the keyboard at the last image.
    had_keyboard: bool,
    /// Window that had the keyboard before the typing.
    keyboard_of: Option<QuietWindow>,
    grab: Option<Grab>,
}

impl MapApp {
    fn new(settings: &Settings, paths: &AppPaths, locale: Locale, ctx: egui::Context) -> Self {
        MapApp {
            texts: crate::i18n::texts(locale),
            ctx,
            name_edit: settings.map.squad.name.clone(),
            settings: settings.map.clone(),
            source: source(settings, paths, locale),
            paths: paths.clone(),
            config_mtime: None,
            config_checked: Instant::now(),
            store: None,
            worker: None,
            window: None,
            wanted: String::new(),
            loading: false,
            request: 0,
            floors_loading: Vec::new(),
            map: None,
            ready: unbounded(),
            tiles: Vec::new(),
            canvas: paint::Canvas::default(),
            view: None,
            views: Views::default(),
            floor: None,
            raid: None,
            me: None,
            path: Vec::new(),
            mark: None,
            roster: Roster::new(&settings.map.squad.member),
            status: Status::default(),
            code: None,
            panel: None,
            code_edit: String::new(),
            code_refused: false,
            raid_missed: false,
            game_dir: settings.general.game_dir.clone(),
            on_top_now: settings.map.on_top,
            standard_now: settings.map.standard_window,
            anchor: None,
            moved: None,
            copied: None,
            pinned: None,
            group: None,
            hover_card: None,
            spare_spawns: HashSet::new(),
            pictures: HashMap::new(),
            pictures_asked: HashMap::new(),
            quest_chosen: None,
            quest_hovered: None,
            hover_from_panel: false,
            quests_on: HashSet::new(),
            quests_again: BTreeSet::new(),
            quest_search: String::new(),
            had_keyboard: false,
            typing: false,
            keyboard_of: None,
            grab: None,
        }
    }

    fn t(&self, key: &str) -> &'static str {
        self.texts.get(&format!("map.{key}"))
    }

    /// Changes the saved settings: another window may have changed them too.
    fn save(&mut self, change: impl Fn(&mut MapSettings)) {
        change(&mut self.settings);
        let Some(store) = &self.store else { return };
        // Changed elsewhere too: still to be taken by `follow_settings`.
        let seen = mtime(&self.paths) == self.config_mtime;
        if let Err(e) = store.reload().and_then(|_| store.update(|s| change(&mut s.map))) {
            tracing::warn!("map settings not saved: {e}");
        }
        if seen {
            self.config_mtime = mtime(&self.paths);
        }
    }

    /// Takes the changes made in the settings window.
    fn follow_settings(&mut self) {
        if self.config_checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.config_checked = Instant::now();
        let now = mtime(&self.paths);
        let Some(store) = self.store.as_ref().filter(|_| now != self.config_mtime) else { return };
        self.config_mtime = now;
        if let Err(e) = store.reload() {
            tracing::warn!("map settings: {e}");
            return;
        }
        let relay = self.settings.squad.relay_url.clone();
        let saved = store.get();
        self.settings = saved.map.clone();
        if saved.general.game_dir != self.game_dir {
            self.game_dir.clone_from(&saved.general.game_dir);
            if let Some(w) = &self.worker {
                w.order(Order::GameDir(self.game_dir.clone()));
            }
        }
        if self.settings.squad.relay_url != relay {
            self.join_saved();
        }
        self.refresh_source();
        self.choose_quests();
    }

    /// Reads the map again if the mode, the language of the interface or the
    /// quests of the player changed.
    fn refresh_source(&mut self) {
        let Some(store) = &self.store else { return };
        let settings = store.get();
        let locale = settings.general.ui_language.resolve(ts_platform::system::user_locale());
        let now = source(&settings, &self.paths, locale);
        if now != self.source {
            self.texts = crate::i18n::texts(locale);
            self.source = now;
            self.load_wanted();
        }
    }

    /// Is the map asked for on screen, with its image and its markers?
    /// Otherwise, asking for it again tries again.
    fn complete(&self) -> bool {
        let Some(map) = self.map.as_ref().filter(|m| m.key == self.wanted) else { return false };
        !map.no_data && (map.picture.is_ok() || !self.tiles.is_empty())
    }

    fn show_map(&mut self, key: &str) {
        if self.wanted == key && (self.loading || self.complete()) {
            return;
        }
        self.wanted = key.to_owned();
        if self.settings.shown != key {
            self.save(|m| m.shown = key.to_owned());
        }
        self.load_wanted();
    }

    fn load_wanted(&mut self) {
        self.loading = true;
        self.request += 1;
        let (source, key, request) = (self.source.clone(), self.wanted.clone(), self.request);
        let (tx, ctx) = (self.ready.0.clone(), self.ctx.clone());
        load::spawn(
            move || source.load(&key),
            move |loaded| {
                let _ = tx.send(Ready::Map(Box::new(loaded), request));
                ctx.request_repaint();
            },
        );
    }

    fn show_floor(&mut self, floor: Option<usize>) {
        self.floor = floor;
        let (Some(map), Some(i)) = (&self.map, floor) else { return };
        if map.meta.svg.is_some() || self.has_tiles(floor) || self.floors_loading.contains(&i) {
            return;
        }
        self.floors_loading.push(i);
        let (source, meta, key) = (self.source.clone(), map.meta, map.key.clone());
        let (tx, ctx) = (self.ready.0.clone(), self.ctx.clone());
        load::spawn(
            move || source.floor(meta, i),
            move |image| {
                let _ = tx.send(Ready::Floor(key, i, image));
                ctx.request_repaint();
            },
        );
    }

    fn on_ready(&mut self, ready: Ready) {
        match ready {
            // Another map was asked for since.
            Ready::Map(_, request) if request != self.request => {}
            Ready::Map(loaded, _) => {
                self.loading = false;
                match *loaded {
                    Ok(loaded) => self.take_map(loaded),
                    Err(e) => tracing::warn!("map {}: {e:#}", self.wanted),
                }
            }
            Ready::Floor(key, ..) if self.map.as_ref().is_none_or(|m| m.key != key) => {}
            Ready::Floor(key, floor, image) => {
                self.floors_loading.retain(|f| *f != floor);
                match image {
                    Ok(image) => self.add_tiles(Some(floor), image),
                    Err(e) => tracing::warn!("floor of {key}: {e:#}"),
                }
            }
            Ready::Picture(name, Ok(image)) => {
                let texture = self.ctx.load_texture(&name, image, egui::TextureOptions::LINEAR);
                self.pictures.insert(name, Some(texture));
            }
            Ready::Picture(name, Err(e)) => tracing::info!("picture {name}: {e:#}"),
        }
    }

    fn take_map(&mut self, mut loaded: Loaded) {
        // The same map with newer data stays as it was on screen.
        let kept = self.map.as_ref().is_some_and(|m| m.key == loaded.key).then(|| (self.view, self.floor, self.quest_chosen.take()));
        self.tiles.clear();
        self.floors_loading.clear();
        // The size of the window is still known.
        let screen = self.canvas.screen;
        self.canvas = paint::Canvas::default();
        self.canvas.screen = screen;
        self.view = self.views.get(&loaded.key);
        self.floor = None;
        (self.pinned, self.quest_chosen, self.quest_hovered) = (None, None, None);
        (self.group, self.hover_card) = (None, None);
        self.spare_spawns = pins::spare_spawns(&loaded.markers);
        // The pixels go to the graphics card: not kept twice.
        if matches!(loaded.picture, Ok(Picture::Tiles(_)))
            && let Ok(Picture::Tiles(image)) = std::mem::replace(&mut loaded.picture, Err(String::new()))
        {
            self.add_tiles(None, image);
        }
        self.map = Some(loaded);
        self.choose_quests();
        if let Some((view, floor, quest)) = kept {
            (self.view, self.quest_chosen) = (view, quest);
            self.show_floor(floor);
            return;
        }
        // Its position means nothing on another map than the one of the raid.
        if self.me.is_some() && self.on_raid_map() {
            self.floor_of_me();
            self.center_on_me();
        }
    }

    /// Asks for the missing pictures of a card, again after a while.
    fn want_pictures(&mut self, names: Vec<String>) {
        for name in names {
            if self.pictures_asked.get(&name).is_some_and(|t| t.elapsed() < PICTURE_RETRY) {
                continue;
            }
            self.pictures_asked.insert(name.clone(), Instant::now());
            self.pictures.entry(name.clone()).or_default();
            let (source, tx, ctx) = (self.source.clone(), self.ready.0.clone(), self.ctx.clone());
            load::spawn(
                move || (source.picture(&name), name),
                move |(picture, name)| {
                    let _ = tx.send(Ready::Picture(name, picture));
                    ctx.request_repaint();
                },
            );
        }
    }

    fn has_tiles(&self, floor: Option<usize>) -> bool {
        self.tiles.iter().any(|(f, ..)| *f == floor)
    }

    fn add_tiles(&mut self, floor: Option<usize>, image: TileImage) {
        if self.has_tiles(floor) {
            return;
        }
        let texture = self.ctx.load_texture("tiles", image.image, egui::TextureOptions::LINEAR);
        self.tiles.push((floor, texture, image.area));
    }

    /// Is the map on screen the one of the raid?
    fn on_raid_map(&self) -> bool {
        match (&self.raid, &self.map) {
            (Some(r), Some(m)) => meta::key_of_game_name(&r.map).and_then(meta::by_key).is_some_and(|k| std::ptr::eq(k, m.meta)),
            // Without a raid in the logs, the position goes on the chosen map.
            (None, _) => true,
            _ => false,
        }
    }

    fn on_update(&mut self, update: Update) {
        match update {
            Update::Raid(raid) => {
                self.raid_missed = false;
                let same = matches!((&raid, &self.raid), (Some(a), Some(b)) if a.since == b.since);
                self.raid = raid;
                if !same {
                    self.me = None;
                    self.path.clear();
                    self.refresh_source();
                }
                if let Some(raid) = &self.raid {
                    match meta::key_of_game_name(&raid.map) {
                        Some(key) => self.show_map(key),
                        None => tracing::info!("no map for {}", raid.map),
                    }
                }
            }
            Update::Path(shots) => {
                self.path = shots.into_iter().map(|(s, at)| (Vec3::new(s.position[0], s.position[1], s.position[2]), at)).collect();
            }
            Update::MarkGone => self.mark = None,
            Update::Shot(shot, at) => {
                // Only a raid gives a position.
                self.raid_missed = self.raid.is_none();
                let [x, y, z] = shot.position;
                if self.path.last().is_none_or(|(_, last)| *last < at) {
                    self.path.push((Vec3::new(x, y, z), at));
                }
                self.me = Some(Me { position: Vec3::new(x, y, z), heading: shot.heading, at });
                if self.on_raid_map() {
                    self.floor_of_me();
                    if self.settings.follow {
                        self.center(self.me.as_ref().map(|m| m.position), self.settings.zoom);
                    }
                }
            }
            Update::Squad(Event::Status(status)) => self.status = status,
            Update::Squad(Event::Message(message, at)) => {
                self.roster.apply(*message, at);
            }
        }
    }

    fn floor_of_me(&mut self) {
        let floor = self.map.as_ref().zip(self.me.as_ref()).and_then(|(map, me)| map.meta.floor_at(me.position));
        self.show_floor(floor);
    }

    fn center_on_me(&mut self) {
        self.center(self.me.as_ref().map(|m| m.position), true);
    }

    /// Zoom that shows the surroundings of a place.
    fn zoom_around(&self, map: &Loaded) -> f32 {
        self.canvas.screen.map_or(500.0, |s| s.height()).max(100.0) / (AROUND * map.projection.scale())
    }

    /// Brings an area of the map in sight.
    fn frame(&mut self, area: Rect) {
        let Some(map) = &self.map else { return };
        let (closest, whole) = (self.zoom_around(map), map_area(map));
        let screen = self.canvas.screen.unwrap_or(Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0)));
        let clear = self.clear(screen);
        self.view.get_or_insert_with(|| View::fit(whole, screen.size())).show(area, screen, clear, closest);
    }

    fn center_on(&mut self, position: Vec3) {
        self.center(Some(position), true);
    }

    /// `closer`: zooms in on the place if the map is seen from further.
    fn center(&mut self, position: Option<Vec3>, closer: bool) {
        let Some((map, position)) = self.map.as_ref().zip(position) else { return };
        let at = map.projection.to_map(position);
        let zoom = if closer { self.zoom_around(map) } else { 0.0 };
        // Before the first image, there is no window size to fit the map in.
        let area = map_area(map);
        let view = self.view.get_or_insert_with(|| View::fit(area, Vec2::splat(500.0)));
        view.go_to(Vec2::from(at), zoom);
    }

    fn layer_on(&self, layer: Layer) -> bool {
        self.settings.layers.iter().any(|l| l == layer.id())
    }

    /// Shows a place to the squad, or takes it back.
    fn show_place(&mut self, at: Option<[f32; 2]>) {
        let map = self.map.as_ref().map(|m| m.key.clone());
        self.mark = at.zip(map).map(|(at, map)| Mark { map, raid: ts_group::RaidId::default(), at, set: worker::now_ms() });
        if let Some(w) = &self.worker {
            w.order(Order::Mark(self.mark.clone()));
        }
    }

    /// Joins the squad of the settings, if there is one.
    fn join_saved(&mut self) {
        if let Some(code) = InviteCode::parse(&self.settings.squad.code.0) {
            self.join(code);
        }
    }

    fn join(&mut self, code: InviteCode) {
        let typed = ts_group::message::clean_name(&self.name_edit);
        let name = if typed.is_empty() { self.t("default_name").to_owned() } else { typed };
        let member = match (self.settings.squad.member.as_str(), ts_group::crypto::random_id()) {
            ("", Ok(id)) => id,
            ("", Err(e)) => {
                tracing::warn!("squad unavailable: {e}");
                return;
            }
            (known, _) => known.to_owned(),
        };
        self.save(|m| {
            m.squad.name.clone_from(&name);
            m.squad.member.clone_from(&member);
            m.squad.code.0 = code.to_string();
        });
        self.roster = Roster::new(&member);
        self.status = Status::Connecting;
        if let Some(w) = &self.worker {
            let relay_url = self.settings.squad.relay_url.clone();
            w.order(Order::Join(Squad { code: code.clone(), name: name.clone(), member, relay_url }));
        }
        self.name_edit = name;
        self.code = Some(code);
    }

    fn leave(&mut self) {
        if let Some(w) = &self.worker {
            w.order(Order::Leave);
        }
        self.code = None;
        self.roster = Roster::new(&self.settings.squad.member);
        self.save(|m| m.squad.code.0.clear());
    }

    /// Draws the window; `true` if it must close.
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        self.follow_settings();
        let updates: Vec<Update> = self.worker.as_ref().map(|w| w.updates().try_iter().collect()).unwrap_or_default();
        for update in updates {
            self.on_update(update);
        }
        let ready: Vec<Ready> = self.ready.1.try_iter().collect();
        for r in ready {
            self.on_ready(r);
        }
        self.roster.forget(ts_core::time::now_unix());

        self.follow_keyboard(ui.ctx());

        let full = ui.max_rect();
        if full.height() <= panels::HEADER {
            // Minimized: the view must not be fitted to nothing.
            ui.ctx().request_repaint_after(REFRESH);
            return false;
        }
        self.hold_place();
        // The window library shows a hidden window when its level changes.
        if self.on_top_now != self.settings.on_top && self.window.is_none_or(QuietWindow::is_shown) {
            self.on_top_now = self.settings.on_top;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level(self.on_top_now)));
        }
        if self.standard_now != self.settings.standard_window && self.window.is_none_or(QuietWindow::is_shown) {
            self.standard_now = self.settings.standard_window;
            if !self.standard_now {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            }
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(self.standard_now));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(self.standard_now));
        }
        if let Some(w) = self.window.filter(|_| !self.standard_now && !self.settings.on_top && ui.input(|i| i.pointer.any_pressed())) {
            w.raise();
        }
        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), panels::HEADER));
        let body = Rect::from_min_max(header.left_bottom(), full.max);
        self.canvas(ui, body);
        if let Some((map, view)) = self.map.as_ref().zip(self.view) {
            let whole = self.canvas.screen.map(|s| View::fit(map_area(map), s.size()));
            self.views.set(&map.key, view, whole);
        }
        self.views.save(false);
        let close = self.header(ui, header);
        match self.panel {
            Some(Panel::Layers) => self.layers_panel(ui, body),
            Some(Panel::Quests) => self.quests_panel(ui, body),
            Some(Panel::Bring) => self.bring_panel(ui, body),
            Some(Panel::Squad) => self.squad_panel(ui, body),
            None => {}
        }
        if self.standard_now {
            self.save_place(false);
        } else {
            self.edges(ui, full);
        }
        ui.painter().rect_stroke(full, 0.0, egui::Stroke::new(1.0, paint::BORDER), egui::StrokeKind::Inside);

        if let Some(w) = self.window {
            if self.standard_now {
                w.allow_focus();
            } else {
                w.set_typing(self.typing, &mut self.keyboard_of);
            }
        }
        ui.ctx().request_repaint_after(REFRESH);
        close
    }

    /// The panels say at each image whether a field is in use. Once the player
    /// goes back to the game, none is any more: a click on the map must not
    /// take the keyboard again.
    fn follow_keyboard(&mut self, ctx: &egui::Context) {
        self.typing = false;
        let has = ctx.input(|i| i.focused);
        if std::mem::replace(&mut self.had_keyboard, has) && !has {
            ctx.memory_mut(|m| {
                if let Some(field) = m.focused() {
                    m.surrender_focus(field);
                }
            });
        }
    }

    /// Another program must not send the window to another screen.
    fn hold_place(&mut self) {
        let (Some(window), Some(anchor)) = (self.window, &mut self.anchor) else { return };
        let before = anchor.place();
        anchor.hold(window);
        if self.standard_now && anchor.place() != before {
            self.moved = Some(Instant::now());
        }
    }

    /// Windows moves and resizes a standard window: its place is saved once it
    /// rests, or when it closes.
    fn save_place(&mut self, closing: bool) {
        const REST: Duration = Duration::from_millis(500);
        let (Some(since), Some(r)) = (self.moved, self.anchor.as_ref().map(Anchor::place)) else { return };
        if closing || since.elapsed() >= REST {
            self.moved = None;
            self.save(|m| m.window = Some(WindowPlace { x: r.left, y: r.top, width: r.width(), height: r.height() }));
        } else {
            self.ctx.request_repaint_after(REST);
        }
    }

    /// Follows the cursor while the window is moved or resized.
    fn grab(&mut self, response: &egui::Response, edges: (bool, bool, bool)) {
        let Some(window) = self.window else { return };
        let cursor = ts_platform::system::cursor_pos();
        if response.drag_started() {
            self.grab = cursor.zip(window.rect()).map(|(cursor, window)| Grab { cursor, window, edges });
        }
        if response.dragged()
            && let (Some(g), Some(c)) = (&self.grab, cursor)
        {
            let place = grabbed(g, c, self.ctx.pixels_per_point());
            window.place(place);
            if let Some(a) = &mut self.anchor {
                a.moved(place);
            }
        }
        if response.drag_stopped()
            && self.grab.take().is_some()
            && let Some(r) = window.rect()
        {
            self.save(|m| m.window = Some(WindowPlace { x: r.left, y: r.top, width: r.width(), height: r.height() }));
        }
    }
}

/// Window rectangle once the cursor has moved to `cursor`.
fn grabbed(g: &Grab, cursor: ts_platform::Point, scale: f32) -> ts_platform::Rect {
    let (dx, dy) = (cursor.x - g.cursor.x, cursor.y - g.cursor.y);
    let mut r = g.window;
    let (min_w, min_h) = ((MIN_WINDOW.0 as f32 * scale) as i32, (MIN_WINDOW.1 as f32 * scale) as i32);
    match g.edges {
        (false, false, false) => ts_platform::Rect::new(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy),
        (left, right, bottom) => {
            if left {
                r.left = (r.left + dx).min(r.right - min_w);
            }
            if right {
                r.right = (r.right + dx).max(r.left + min_w);
            }
            if bottom {
                r.bottom = (r.bottom + dy).max(r.top + min_h);
            }
            r
        }
    }
}

/// Is the field in use? `Response::has_focus` says no as long as the window
/// lacks the keyboard, which it only gets once a field is in use.
fn has_keyboard(field: &egui::Response) -> bool {
    field.ctx.memory(|m| m.has_focus(field.id))
}

/// What the settings and the last known progress of the player ask to load.
fn source(settings: &Settings, paths: &AppPaths, locale: Locale) -> Source {
    let general = &settings.general;
    Source {
        base_url: settings.data.base_url.clone(),
        extracts_url: settings.data.extracts_url.clone(),
        extract_rules_url: settings.data.extract_rules_url.clone(),
        quests_url: settings.data.quests_url.clone(),
        icons_url: settings.data.icons_url.clone(),
        cache_dir: paths.cache_dir.clone(),
        timeout: Duration::from_secs(settings.data.request_timeout_secs),
        mode: general.game_mode,
        locale,
        progress: crate::app::tracked_progress(settings, paths),
    }
}

fn map_area(map: &Loaded) -> Rect {
    let [l, t, r, b] = map.area;
    Rect::from_min_max(egui::pos2(l, t), egui::pos2(r, b))
}

/// Window of a map this application did not open: left by an earlier one, or
/// started from a terminal.
pub fn other_window(paths: &AppPaths) -> Option<QuietWindow> {
    if !ts_platform::system::instance_running(&paths.lock_name(LOCK)) {
        return None;
    }
    crate::i18n::available().into_iter().find_map(|l| window_of(ts_platform::system::window_process(title(l))?))
}

/// Window of the map run by the process `pid`, even hidden.
pub fn window_of(pid: u32) -> Option<QuietWindow> {
    crate::i18n::available().into_iter().find_map(|l| QuietWindow::find_of(pid, title(l)))
}

/// Closes a map left open without its application, whatever its language.
pub fn close_open(timeout: Duration) {
    for locale in crate::i18n::available() {
        if let Some(pid) = ts_platform::system::window_process(title(locale)) {
            if let Some(window) = QuietWindow::find_of(pid, title(locale)) {
                window.close();
            }
            ts_platform::system::wait_for_process(pid, timeout);
        }
    }
}

/// What the end or the start of a raid changes for the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Open,
    /// Already open: shown if it was hidden.
    Show,
    Close,
}

/// Opens the map at each raid and closes it after. A map opened by hand is not
/// closed, and one closed during a raid stays closed.
#[derive(Debug, Default)]
pub struct AutoOpen {
    /// Raid already dealt with, and whether the map was opened for it.
    raid: Option<(String, bool)>,
}

impl AutoOpen {
    /// The player opened the map: it does not go with the raid.
    pub fn opened_by_hand(&mut self) {
        if let Some((_, ours)) = &mut self.raid {
            *ours = false;
        }
    }

    /// `raid`: start of the raid in progress.
    pub fn follow(&mut self, raid: Option<&str>, enabled: bool, open: bool) -> Option<Change> {
        let before = self.raid.as_ref();
        if before.map(|(r, _)| r.as_str()) == raid {
            return None;
        }
        let ours = before.is_some_and(|(_, ours)| *ours);
        let Some(raid) = raid else {
            self.raid = None;
            return (ours && open).then_some(Change::Close);
        };
        // Turned on during a raid: this one still counts.
        if !enabled {
            return None;
        }
        // Already open: by hand, or left from the raid before.
        self.raid = Some((raid.to_owned(), ours || !open));
        Some(if open { Change::Show } else { Change::Open })
    }
}

/// Draws the map `key` into an image, without a window, with the positions of
/// screenshots named `shots`: shows whether the projection is right.
pub fn preview(paths: &AppPaths, key: &str, shots: &[String], file: &std::path::Path) -> Result<()> {
    let settings = ConfigStore::open(&paths.config_file)?.0.get();
    let locale = settings.general.ui_language.resolve(ts_platform::system::user_locale());
    let mut app = offscreen(&settings, paths, locale, key)?;
    let shots = shots.iter().filter_map(|s| ts_platform::screenshots::parse_name(s));
    app.canvas.trail = shots.map(|s| Vec3::new(s.position[0], s.position[1], s.position[2])).collect();
    shoot(app, (2000, 1500), file)
}

/// A made-up squad on Customs, to look at the panels.
#[cfg(test)]
fn demo(paths: &AppPaths, locale: Locale, panel: Panel, file: &std::path::Path) -> Result<()> {
    let mut settings = Settings::default();
    settings.general.ui_language = ts_config::LanguageSetting::Fixed(locale);
    settings.map.layers.push(Layer::Boss.id().to_owned());
    let mut app = offscreen(&settings, paths, locale, FIRST_MAP)?;
    // A new player: the first quests are open.
    app.source.progress = Some(Default::default());
    let loaded = app.source.load(FIRST_MAP)?;
    app.take_map(loaded);
    app.code = InviteCode::parse("RVB1-ENSM-AP00");
    app.status = Status::Connected;
    app.panel = Some(panel);
    let now = ts_core::time::now_unix();
    let mates = [("Alex", [215.0, 1.0, 130.0], 2.2), ("Sasha", [120.0, 1.0, -60.0], 0.4), ("Mika", [330.0, 1.0, 40.0], 4.6)];
    for (i, (name, at, heading)) in mates.into_iter().enumerate() {
        let place = ts_group::Place { map: FIRST_MAP.into(), raid: ts_group::RaidId::default(), at: Some((at, heading)), taken: None };
        app.roster.apply(ts_group::Message::new(name, name, 1, Some(place)), now - 45 * i as i64);
    }
    // Alex shows a place; the player shows another one, out of sight.
    let mark = Mark { map: FIRST_MAP.into(), raid: ts_group::RaidId::default(), at: [180.0, 60.0], set: 0 };
    let place =
        ts_group::Place { map: FIRST_MAP.into(), raid: ts_group::RaidId::default(), at: Some(([215.0, 1.0, 130.0], 2.2)), taken: None };
    app.roster.apply(ts_group::Message::new("Alex", "Alex", 2, Some(place)).with_mark(Some(mark)), now);
    app.show_place(Some([-150.0, -60.0]));
    for (i, position) in [[330.0, 1.0, 110.0], [290.0, 1.0, 70.0], [262.0, 1.0, 45.0], [232.0, 1.0, 20.0]].into_iter().enumerate() {
        let shot = ts_platform::screenshots::Shot { minute: String::new(), position, heading: 5.2 };
        app.on_update(Update::Shot(shot, SystemTime::now() - Duration::from_secs(200 - 60 * i as u64)));
    }
    if panel == Panel::Quests {
        // The first quest is chosen, and the card of an extract open.
        let map = app.map.as_ref().expect("loaded");
        app.quest_chosen = map.quests.first().map(|q| q.id.clone());
        app.pinned = map.markers.iter().position(|m| m.rules.len() > 1);
        let place = app.pinned.map(|i| map.markers[i].position);
        app.settings.follow = false;
        let [x, y] = map.projection.to_map(place.expect("an extract with conditions"));
        app.canvas.screen = Some(Rect::from_min_size(egui::pos2(0.0, panels::HEADER), Vec2::new(750.0, 468.0)));
        app.frame(Rect::from_min_size(egui::pos2(x, y), Vec2::ZERO));
    }
    shoot(app, (1500, 1000), file)
}

/// The markers as icons, with the card of a quest or the list of a group.
#[cfg(test)]
fn icons(paths: &AppPaths, locale: Locale, key: &str, open: &str, file: &std::path::Path) -> Result<()> {
    let mut settings = Settings::default();
    settings.map.marker_style = ts_config::MarkerStyle::Icons;
    settings.general.game_mode = ts_core::GameMode::Season;
    settings.map.layers =
        Layer::ALL.iter().filter(|l| ![Layer::Container, Layer::SpawnScav].contains(l)).map(|l| l.id().to_owned()).collect();
    let mut app = offscreen(&settings, paths, locale, key)?;
    // Without a tracker, no quest is ticked.
    app.quests_on = app.map.iter().flat_map(|m| &m.quests).map(|q| q.id.clone()).collect();
    let map = app.map.as_ref().expect("loaded");
    let quests: Vec<usize> = (0..map.markers.len()).filter(|i| map.markers[*i].quest.is_some()).collect();
    if open == "extract" {
        app.pinned = (0..map.markers.len()).max_by_key(|i| map.markers[*i].rules.len());
    } else if open == "group" {
        let zoom = 1.6 * 768.0 / map_area(map).height();
        app.group = app.groups(map, Layer::Quest, zoom).into_iter().max_by_key(Vec::len);
    } else {
        let has_item = |i: &usize| map.quests.iter().flat_map(|q| &q.goals).any(|g| g.places.contains(i) && !g.items.is_empty());
        app.pinned = quests.into_iter().find(has_item);
    }
    let at = app.pinned.or(app.group.as_ref().map(|g| g[0])).map(|i| map.markers[i].position).expect("a quest");
    let [x, y] = map.projection.to_map(at);
    let area = map_area(map);
    app.view = Some(View::at([(x + area.center().x) / 2.0, (y + area.center().y) / 2.0], 1.6 * 768.0 / area.height()));
    app.panel = match (open, key) {
        ("bring" | "small", _) => Some(Panel::Bring),
        (_, "customs") => Some(Panel::Layers),
        _ => None,
    };
    if open == "bring" {
        app.pinned = None;
    }
    // The first image asks for the pictures.
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 800.0))), ..Default::default() };
    let mut output = app.ctx.clone().run_ui(input, |ui| {
        app.draw(ui);
    });
    output.textures_delta.clear();
    while app.pictures.values().any(Option::is_none) {
        let ready = app.ready.1.recv_timeout(Duration::from_secs(20))?;
        app.on_ready(ready);
    }
    // The smallest window: the buttons of the card must still be there.
    let size = if open == "small" { (840, 520) } else { (2000, 1600) };
    shoot(app, size, file)
}

fn offscreen(settings: &Settings, paths: &AppPaths, locale: Locale, key: &str) -> Result<MapApp> {
    let ctx = egui::Context::default();
    ui_kit::apply(&ctx);
    let mut app = MapApp::new(settings, paths, locale, ctx);
    app.wanted = key.to_owned();
    app.take_map(app.source.load(key)?);
    Ok(app)
}

fn shoot(mut app: MapApp, size: (u32, u32), file: &std::path::Path) -> Result<()> {
    const SCALE: f32 = 2.0;
    let canvas = crate::snapshot::Snapshot::new(app.ctx.clone()).render(size, SCALE, GROUND, |ui| {
        app.draw(ui);
        // Movements are finished at once.
        while app.view.as_mut().is_some_and(|v| v.animate(0.1)) {}
    });
    let frame =
        ts_capture::Frame { width: canvas.width, height: canvas.height, origin: ts_platform::Point::new(0, 0), bgra: canvas.to_bgra() };
    frame.save_png(file)?;
    println!("map → {}", file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_platform::{Point, Rect as R};

    const MAIN: (R, R, bool) = (R { left: 0, top: 0, right: 3440, bottom: 1440 }, R { left: 0, top: 0, right: 3440, bottom: 1400 }, true);
    const SIDE: (R, R, bool) =
        (R { left: 770, top: -1080, right: 2690, bottom: 0 }, R { left: 770, top: -1080, right: 2690, bottom: -40 }, false);

    /// `cargo test -p rublens draw_the_panels -- --ignored`, then look at the
    /// images in the temporary folder.
    #[test]
    #[ignore = "network, and images to look at"]
    fn draw_the_panels() {
        let dir = std::env::temp_dir().join("rublens-map");
        std::fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::under(&dir, true);
        demo(&paths, Locale::Fr, Panel::Layers, &dir.join("layers.png")).unwrap();
        demo(&paths, Locale::Fr, Panel::Squad, &dir.join("squad.png")).unwrap();
        demo(&paths, Locale::Fr, Panel::Quests, &dir.join("quests.png")).unwrap();
        for (key, open) in
            [("customs", "quest"), ("woods", "group"), ("woods", "small"), ("woods", "extract"), ("woods", "bring"), ("customs", "bring")]
        {
            icons(&paths, Locale::Fr, key, open, &dir.join(format!("icons-{key}-{open}.png"))).unwrap();
        }
    }

    #[test]
    fn the_window_opens_beside_the_game() {
        let game = Some(MAIN.0);
        let r = choose_place(None, game, &[MAIN, SIDE]);
        assert!(SIDE.1.contains(Point::new(r.left, r.top)) && r.bottom <= SIDE.1.bottom, "{r:?}");
        // The game is on the second screen: the main one is free.
        assert!(MAIN.1.contains(choose_place(None, Some(SIDE.0), &[MAIN, SIDE]).center()));
        // One screen: a corner of it.
        let r = choose_place(None, game, &[MAIN]);
        assert!(r.right < 3440 && r.left > 2600 && r.top > 0 && r.width() == r.height(), "{r:?}");
    }

    #[test]
    fn a_saved_place_is_kept_while_its_screen_is_there() {
        let saved = WindowPlace { x: 800, y: -1000, width: 900, height: 700 };
        assert_eq!(choose_place(Some(saved), Some(MAIN.0), &[MAIN, SIDE]), R::from_xywh(800, -1000, 900, 700));
        let r = choose_place(Some(saved), Some(MAIN.0), &[MAIN]);
        assert!(MAIN.0.contains(Point::new(r.left, r.top)), "screen unplugged: {r:?}");
        let small = WindowPlace { width: 300, ..saved };
        assert_eq!(choose_place(Some(small), Some(MAIN.0), &[MAIN, SIDE]).width(), MIN_WINDOW.0, "room for the buttons");
    }

    fn app() -> MapApp {
        let paths = AppPaths::under(&std::env::temp_dir().join("rublens-map-none"), true);
        MapApp::new(&Settings::default(), &paths, Locale::En, egui::Context::default())
    }

    fn loaded(key: &str) -> Loaded {
        let meta = meta::by_key(key).unwrap();
        let mesh = ts_map::Mesh { size: [1000.0, 1000.0], ..Default::default() };
        Loaded {
            key: key.into(),
            name: key.into(),
            meta,
            projection: meta.projection(mesh.size),
            area: [0.0, 0.0, 1000.0, 1000.0],
            picture: Ok(Picture::Drawing(mesh)),
            markers: Vec::new(),
            all_names: Default::default(),
            quests: Vec::new(),
            no_data: false,
            season_complete: false,
        }
    }

    #[test]
    fn another_map_is_not_centered_on_the_player() {
        let mut app = app();
        app.raid = Some(Raid { map: "bigmap".into(), ..Raid::default() });
        app.me = Some(Me { position: Vec3::new(100.0, 1.0, 50.0), heading: 0.0, at: SystemTime::now() });
        app.take_map(loaded("woods"));
        assert!(app.view.is_none(), "the whole map");
        app.take_map(loaded("customs"));
        assert!(app.view.is_some(), "on the player");
    }

    #[test]
    fn the_next_raid_starts_from_the_view_left() {
        let dir = std::env::temp_dir().join(format!("rublens-map-view-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let window = || {
            let mut app = app();
            app.views = Views::load(dir.join("map-views.json"));
            app.take_map(loaded("customs"));
            app
        };
        let mut first = window();
        frames(&mut first, [vec![]]);
        let whole = first.view.unwrap();
        first.view = Some(View::at([420.0, 310.0], whole.zoom * 2.0));
        frames(&mut first, [vec![]]);
        first.views.save(true);
        let mut next = window();
        frames(&mut next, [vec![]]);
        assert_eq!(next.view, first.view);
        // Whole again: it will fit the next window, whatever its size.
        next.view = Some(whole);
        frames(&mut next, [vec![]]);
        next.views.save(true);
        assert!(window().view.is_none());
        // The other maps are not concerned.
        next.take_map(loaded("woods"));
        assert!(next.view.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screenshot_moves_the_map_as_the_settings_say() {
        // Zoom the map goes to, and does it move to the player?
        let after = |follow: bool, zoom: bool| {
            let mut app = app();
            app.raid = Some(Raid { map: "bigmap".into(), ..Raid::default() });
            app.take_map(loaded("customs"));
            let area = map_area(app.map.as_ref().unwrap());
            let far = View::fit(area, Vec2::splat(200.0));
            app.view = Some(far);
            (app.settings.follow, app.settings.zoom) = (follow, zoom);
            let shot = ts_platform::screenshots::Shot { minute: String::new(), position: [100.0, 1.0, 50.0], heading: 0.0 };
            app.on_update(Update::Shot(shot, SystemTime::now()));
            let mut view = app.view.unwrap();
            while view.animate(0.1) {}
            (view.center != far.center, view.zoom > far.zoom * 1.01)
        };
        assert_eq!(after(true, true), (true, true));
        assert_eq!(after(true, false), (true, false));
        assert_eq!(after(false, true), (false, false));
    }

    #[test]
    fn screenshots_are_purged_once_when_the_raid_ends() {
        let mut purge = Purge::default();
        assert_eq!(purge.over(None), None);
        assert_eq!(purge.over(Some("10:00")), None, "a raid starts");
        assert_eq!(purge.over(Some("10:00")), None);
        assert_eq!(purge.over(None), Some(("10:00".into(), None)));
        assert_eq!(purge.over(None), None, "once");
        purge.over(Some("11:00"));
        assert_eq!(purge.over(Some("11:40")), Some(("11:00".into(), Some("11:40".into()))), "the next one keeps its own");
    }

    #[test]
    fn newer_data_leaves_the_map_as_it_was() {
        let mut app = app();
        app.take_map(loaded("customs"));
        app.center_on(Vec3::new(100.0, 1.0, 50.0));
        app.show_floor(Some(0));
        app.quest_chosen = Some("q".into());
        (app.request, app.wanted) = (2, "customs".into());
        let old = Loaded { name: "old".into(), ..loaded("customs") };
        app.on_ready(Ready::Map(Box::new(Ok(old)), 1));
        assert_eq!(app.map.as_ref().unwrap().name, "customs", "asked for before the last change");
        let new = Loaded { name: "new".into(), ..loaded("customs") };
        app.on_ready(Ready::Map(Box::new(Ok(new)), 2));
        assert_eq!(app.map.as_ref().unwrap().name, "new");
        assert!(app.view.is_some());
        assert_eq!((app.floor, app.quest_chosen.as_deref()), (Some(0), Some("q")));
    }

    /// Clicks at a place of the window, which does not have the keyboard.
    fn click(app: &mut MapApp, at: egui::Pos2) {
        let button =
            |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frames(app, [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]]);
    }

    fn quest(id: &str, places: Vec<usize>) -> ts_map::markers::Quest {
        ts_map::markers::Quest {
            id: id.into(),
            name: id.into(),
            state: ts_map::markers::QuestState::Open,
            search: id.into(),
            trader: String::new(),
            trader_name: String::new(),
            wiki_page: None,
            goals: vec![ts_map::markers::Goal { text: id.into(), optional: false, places, items: Vec::new(), keys: Vec::new() }],
            bring: Vec::new(),
        }
    }

    #[test]
    fn a_number_opens_its_list_then_a_quest_that_can_be_hidden() {
        let mut app = app();
        app.settings.marker_style = ts_config::MarkerStyle::Icons;
        let mut map = loaded("customs");
        let marker = |q: &str, x: f32| ts_map::Marker {
            layer: Layer::Quest,
            position: Vec3::new(x, 0.0, 0.0),
            shape: Default::default(),
            name: q.into(),
            detail: q.into(),
            rules: Vec::new(),
            quest: Some(q.into()),
            task: None,
            shared: false,
            defined: false,
            optional: false,
        };
        map.markers = vec![marker("a", 0.0), marker("b", 0.5)];
        map.quests = vec![quest("a", vec![0]), quest("b", vec![1])];
        app.take_map(map);
        // Quests are not in the layers of every version: turned on here.
        app.settings.layers = vec![Layer::Quest.id().to_owned()];
        frames(&mut app, [vec![]]);
        let place = |app: &MapApp, i: usize| {
            let map = app.map.as_ref().unwrap();
            app.view.unwrap().to_screen(app.canvas.screen.unwrap(), map.projection.to_map(map.markers[i].position))
        };
        let at = place(&app, 0);
        click(&mut app, at);
        assert_eq!((app.group.as_deref(), app.pinned), (Some(&[0, 1][..]), None));
        // Second line of the list.
        let screen = app.canvas.screen.unwrap();
        let list = details::card_rect(at, Vec2::new(310.0, 118.0), app.clear(screen));
        click(&mut app, list.min + Vec2::new(120.0, 30.0 + 40.0 + 15.0));
        assert_eq!((app.group.as_ref(), app.pinned, app.quest_shown()), (None, Some(1), Some("b")));
        app.answer(cards::Asked::Hide("b".into()));
        assert!(!app.quests_on.contains("b") && app.pinned.is_none());
        // Alone, it is a marker again. Its card stays while the cursor is on it.
        frames(&mut app, [vec![egui::Event::PointerMoved(at)], vec![]]);
        let (shown, card) = app.hover_card.expect("a card under the cursor");
        assert_eq!(shown, 0);
        frames(&mut app, [vec![egui::Event::PointerMoved(card.center())], vec![], vec![]]);
        assert_eq!(app.hover_card, Some((0, card)), "it does not move");
        frames(&mut app, [vec![egui::Event::PointerMoved(screen.left_top() + Vec2::splat(3.0))], vec![], vec![]]);
        assert!(app.hover_card.is_none());
    }

    /// The map with icons and these markers: layer, quest, place.
    fn with_icons(markers: &[(Layer, Option<&str>, f32)]) -> MapApp {
        let mut app = app();
        app.settings.marker_style = ts_config::MarkerStyle::Icons;
        app.settings.layers = [Layer::Quest, Layer::Lock].map(|l| l.id().to_owned()).to_vec();
        let mut map = loaded("customs");
        let marker = |(layer, q, x): &(Layer, Option<&str>, f32)| ts_map::Marker {
            layer: *layer,
            position: Vec3::new(*x, 0.0, 0.0),
            shape: Default::default(),
            name: "name".into(),
            detail: String::new(),
            rules: Vec::new(),
            quest: q.map(str::to_owned),
            task: None,
            shared: false,
            defined: false,
            optional: false,
        };
        map.markers = markers.iter().map(marker).collect();
        map.quests = markers.iter().enumerate().filter_map(|(i, (_, q, _))| Some(quest((*q)?, vec![i]))).collect();
        app.take_map(map);
        frames(&mut app, [vec![]]);
        app
    }

    fn place_of(app: &MapApp, i: usize) -> egui::Pos2 {
        let map = app.map.as_ref().unwrap();
        app.view.unwrap().to_screen(app.canvas.screen.unwrap(), map.projection.to_map(map.markers[i].position))
    }

    fn point_at(app: &mut MapApp, at: egui::Pos2) {
        frames(app, [vec![egui::Event::PointerMoved(at)], vec![]]);
    }

    #[test]
    fn an_extract_of_both_sides_has_one_marker_and_one_card() {
        for style in [ts_config::MarkerStyle::Icons, ts_config::MarkerStyle::Shapes] {
            let mut app = with_icons(&[(Layer::ExtractScav, None, 0.0), (Layer::ExtractPmc, None, 0.0), (Layer::Quest, Some("q"), 3.0)]);
            app.settings.marker_style = style;
            app.settings.layers = [Layer::ExtractPmc, Layer::ExtractScav, Layer::Quest].map(|l| l.id().to_owned()).to_vec();
            for m in &mut app.map.as_mut().unwrap().markers[..2] {
                m.shared = true;
            }
            let drawn = |app: &MapApp| {
                let map = app.map.as_ref().unwrap();
                map.markers
                    .iter()
                    .enumerate()
                    .filter(|(i, m)| app.layer_on(m.layer) && app.is_drawn(*i, m))
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            };
            assert_eq!(drawn(&app), [1, 2]);
            // Beside its card, another marker opens none over it.
            app.pick(Some(1));
            let quest = place_of(&app, 2);
            point_at(&mut app, quest);
            assert_eq!((app.pinned, app.hover_card), (Some(1), None));
            app.pick(None);
            point_at(&mut app, quest);
            assert!(app.hover_card.is_some());
            app.settings.layers.remove(0);
            assert_eq!(drawn(&app), [0, 2], "without the PMC ones, it is a Scav one");
        }
    }

    #[test]
    fn the_items_to_bring_are_those_of_the_ticked_quests() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("b"), 3.0)]);
        let need = |name: &str, count, places| ts_map::markers::Need {
            item: name.into(),
            name: name.into(),
            others: 0,
            count,
            key: false,
            places,
        };
        let map = app.map.as_mut().unwrap();
        map.quests = vec![quest("a", vec![0]), quest("b", vec![1]), quest("c", Vec::new())];
        map.quests[0].bring = vec![need("chain", 3, vec![0]), need("beacon", 1, Vec::new())];
        map.quests[1].bring = vec![need("water", 2, vec![1])];
        let of = |app: &MapApp| app.to_bring().map(|q| q.id.clone()).collect::<Vec<_>>();
        app.quests_on = ["a", "b", "c"].map(str::to_owned).into();
        assert_eq!((of(&app), app.bring_count()), (vec!["a".to_owned(), "b".into()], 3), "nothing for the last one");
        app.quests_on.remove("a");
        assert_eq!((of(&app), app.bring_count()), (vec!["b".to_owned()], 1));
        app.show_places("b", &[1]);
        assert_eq!((app.quest_chosen.as_deref(), app.pinned), (Some("b"), None), "its places are framed, no card opens");
        assert_eq!(app.quest_shown(), Some("b"));
        app.show_places("c", &[]);
        assert_eq!(app.quest_shown(), None, "without a place, the others are not faded");
    }

    #[test]
    fn a_card_can_be_reached_slowly() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0)]);
        let at = place_of(&app, 0);
        point_at(&mut app, at);
        let (_, card) = app.hover_card.expect("a card");
        let to = card.clamp(at) + (card.center() - card.clamp(at)) * 0.2;
        for step in 0..=60 {
            point_at(&mut app, at.lerp(to, step as f32 / 60.0));
            assert_eq!(app.hover_card, Some((0, card)), "step {step}");
        }
        // Straight to the bar of the window.
        point_at(&mut app, egui::pos2(300.0, 5.0));
        assert_eq!((app.hover_card, app.quest_shown()), (None, None));
    }

    /// Meters between two markers `pixels` apart on the screen.
    fn meters(pixels: f32) -> f32 {
        let app = with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("b"), 100.0)]);
        pixels * 100.0 / place_of(&app, 0).distance(place_of(&app, 1))
    }

    #[test]
    fn a_mate_of_the_same_raid_is_on_the_map() {
        let mut app = app();
        app.take_map(loaded("woods"));
        let raid = |id: &str| Some(ts_platform::game_logs::Raid { map: "Woods".into(), id: Some(id.into()), ..Default::default() });
        let now = ts_core::time::now_unix();
        let place = ts_group::Place {
            map: "woods".into(),
            raid: ts_group::RaidId { session: None, short: Some("5TRTHH".into()) },
            at: Some(([-347.13, 17.22, -396.03], 2.5)),
            taken: Some(now * 1000),
        };
        app.roster.apply(ts_group::Message::new("mate", "Mate", now * 1000, Some(place)), now);
        let drawn = |app: &MapApp| app.position_here(&app.roster.members()[0], app.map.as_ref().unwrap()).is_some();
        app.raid = raid("5TRTH8");
        assert!(app.on_raid_map() && drawn(&app), "the game gives each player their own identifier");
        app.raid = raid("5TN7L4");
        assert!(!drawn(&app), "the next raid, on the same map");

        let said = |app: &MapApp| app.where_is(&app.roster.members()[0], drawn(app));
        assert!(said(&app).ends_with(app.t("other_raid")), "{}", said(&app));
        app.raid = raid("5TRTH8");
        app.take_map(loaded("customs"));
        assert!(!drawn(&app) && !said(&app).ends_with(app.t("other_raid")), "same raid, another map on the screen");
        // They changed raid, and keep their positions until someone is there.
        let place = ts_group::Place {
            map: "woods".into(),
            raid: ts_group::RaidId { session: None, short: Some("5TN7LT".into()) },
            at: None,
            taken: None,
        };
        app.roster.apply(ts_group::Message::new("mate", "Mate", now * 1000 + 1, Some(place)), now);
        assert!(said(&app).ends_with(app.t("other_raid")), "{}", said(&app));
    }

    #[test]
    fn a_quest_counted_in_a_number_keeps_its_place() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("b"), meters(20.0))]);
        let (a, b) = (place_of(&app, 0), place_of(&app, 1));
        let number = a.lerp(b, 0.5);
        // Off the middle, on the side away from the first marker.
        click(&mut app, number + (b - a) * 0.4);
        assert_eq!((app.group.as_deref(), app.pinned), (Some(&[0, 1][..]), None), "the number is between the two");
        click(&mut app, egui::pos2(300.0, 5.0));
        app.group = None;
        app.quest_chosen = Some("b".into());
        frames(&mut app, [vec![]]);
        click(&mut app, b);
        assert_eq!((app.group.as_deref(), app.pinned), (None, Some(1)), "brought out at its own place");
        let map = app.map.as_ref().unwrap();
        assert_eq!(app.groups(map, Layer::Quest, app.view.unwrap().zoom), [[0, 1]], "the number does not change");
    }

    #[test]
    fn a_chosen_quest_leaves_its_number_in_sight() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("a"), 0.0)]);
        app.map.as_mut().unwrap().markers[1].detail = "other objective".into();
        app.quest_chosen = Some("a".into());
        frames(&mut app, [vec![]]);
        let at = place_of(&app, 0);
        click(&mut app, at);
        assert_eq!(app.group.as_deref(), Some(&[0, 1][..]), "two objectives at one place: their list opens");
        app.answer(cards::Asked::Show(0));
        let map = app.map.as_ref().unwrap();
        assert_eq!(app.apart(map, Layer::Quest, app.view.unwrap().zoom), [0], "the one picked in the list is drawn");
    }

    #[test]
    fn close_places_of_an_objective_are_drawn_once() {
        let mut app =
            with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("a"), 0.5), (Layer::Quest, Some("a"), meters(200.0))]);
        app.quests_on.clear();
        let of = |app: &MapApp| app.apart(app.map.as_ref().unwrap(), Layer::Quest, app.view.unwrap().zoom);
        assert!(of(&app).is_empty());
        app.quest_chosen = Some("a".into());
        assert_eq!(of(&app), [0, 2]);
        app.pinned = Some(1);
        assert_eq!(of(&app).last(), Some(&1), "the chosen one is always there, over the others");
    }

    #[test]
    fn a_list_goes_with_its_number() {
        let open = || {
            let mut app = with_icons(&[(Layer::Lock, None, 0.0), (Layer::Lock, None, 0.5)]);
            let at = place_of(&app, 0);
            click(&mut app, at);
            assert_eq!(app.group.as_deref(), Some(&[0, 1][..]));
            app
        };
        let mut app = open();
        app.settings.layers.clear();
        frames(&mut app, [vec![]]);
        assert_eq!(app.group, None, "layer off");
        let mut app = open();
        app.settings.marker_style = ts_config::MarkerStyle::Shapes;
        frames(&mut app, [vec![]]);
        assert_eq!(app.group, None, "other style");
        let app = open();
        let zoom = app.view.unwrap().zoom;
        assert!(app.group_stands(zoom) && !app.group_stands(zoom * 1000.0), "split by the zoom");
    }

    #[test]
    fn hiding_a_quest_leaves_the_card_of_another() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0), (Layer::Quest, Some("b"), 400.0)]);
        app.pick(Some(0));
        app.answer(cards::Asked::Hide("b".into()));
        assert_eq!((app.pinned, app.quest_shown()), (Some(0), Some("a")));
        app.answer(cards::Asked::Hide("a".into()));
        assert_eq!((app.pinned, app.quest_shown()), (None, None));
    }

    #[test]
    fn a_card_leaves_the_keyboard_to_the_field() {
        let mut app = with_icons(&[(Layer::Quest, Some("a"), 0.0)]);
        app.panel = Some(Panel::Quests);
        let found = (40..200).step_by(6).any(|y| {
            click(&mut app, egui::pos2(560.0, y as f32));
            app.typing
        });
        assert!(found, "the search field");
        let at = place_of(&app, 0);
        point_at(&mut app, at);
        assert!(app.hover_card.is_some());
        frames(&mut app, [vec![], vec![]]);
        assert!(app.typing);
    }

    #[test]
    fn a_missing_picture_is_asked_for_again_later() {
        let mut app = app();
        app.source.icons_url = "https://127.0.0.1:1".into();
        app.want_pictures(vec!["x".into()]);
        let first = app.pictures_asked["x"];
        app.want_pictures(vec!["x".into()]);
        assert_eq!(app.pictures_asked["x"], first);
        let Some(before) = Instant::now().checked_sub(PICTURE_RETRY) else { return };
        app.pictures_asked.insert("x".into(), before);
        app.want_pictures(vec!["x".into()]);
        assert!(app.pictures_asked["x"] > first);
    }

    /// Draws one image for each list of events.
    fn frames(app: &mut MapApp, images: impl IntoIterator<Item = Vec<egui::Event>>) {
        let ctx = app.ctx.clone();
        for events in images {
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(700.0, 500.0)));
            let input = egui::RawInput { screen_rect, focused: false, events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                app.draw(ui);
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn a_raid_the_logs_do_not_tell_is_said() {
        let mut app = app();
        let shot = || ts_platform::screenshots::Shot { minute: String::new(), position: [1.0, 1.0, 1.0], heading: 0.0 };
        app.on_update(Update::Shot(shot(), SystemTime::now()));
        assert!(app.raid_missed);
        app.on_update(Update::Raid(Some(Raid::default())));
        app.on_update(Update::Shot(shot(), SystemTime::now()));
        assert!(!app.raid_missed);
    }

    #[test]
    fn the_window_opens_on_the_map_shown_last() {
        let first = |shown: &str| first_map(&MapSettings { shown: shown.into(), ..Default::default() }).to_owned();
        assert_eq!(first("woods"), "woods");
        assert_eq!(first("night-factory"), "night-factory", "not its day map");
        assert_eq!(first(""), FIRST_MAP);
        assert_eq!(first("a map that is gone"), FIRST_MAP);
        // What is shown is what is kept.
        let mut app = app();
        app.show_map("woods");
        assert_eq!(first_map(&app.settings), "woods");
    }

    #[test]
    fn the_pin_keeps_the_map_on_top_or_not() {
        let mut app = app();
        app.take_map(loaded("customs"));
        let pin = egui::pos2(700.0 - 66.0, 16.0);
        assert!(app.settings.on_top);
        click(&mut app, pin);
        assert!(!app.settings.on_top);
        click(&mut app, pin);
        assert!(app.settings.on_top);
    }

    #[test]
    fn a_standard_window_leaves_its_buttons_to_windows() {
        let mut app = app();
        app.standard_now = true;
        app.settings.standard_window = true;
        app.take_map(loaded("customs"));
        // The pin is where the cross was.
        click(&mut app, egui::pos2(700.0 - 18.0, 16.0));
        assert!(!app.settings.on_top);
    }

    #[test]
    fn a_minimized_window_keeps_the_view() {
        let mut app = app();
        app.take_map(loaded("customs"));
        frames(&mut app, [vec![]]);
        let (view, screen) = (app.view, app.canvas.screen);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::ZERO)), ..Default::default() };
        let mut output = app.ctx.clone().run_ui(input, |ui| {
            app.draw(ui);
        });
        output.textures_delta.clear();
        assert_eq!((app.view, app.canvas.screen), (view, screen));
    }

    #[test]
    fn the_mouse_on_a_panel_leaves_the_map_alone() {
        use egui::Event;
        // Does the wheel, then a drag, change what the map shows?
        let moves = |panel: Option<Panel>, at: egui::Pos2| {
            let mut app = app();
            app.take_map(loaded("customs"));
            app.panel = panel;
            let wheel = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 3.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Default::default(),
            };
            let button =
                |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let to = at + Vec2::new(-40.0, 30.0);
            frames(&mut app, [vec![], vec![Event::PointerMoved(at)], vec![]]);
            let start = app.view.unwrap();
            frames(&mut app, [vec![wheel], vec![], vec![], vec![]]);
            let zoomed = app.view.unwrap();
            frames(&mut app, [vec![button(at, true)], vec![Event::PointerMoved(to)], vec![], vec![button(to, false)], vec![]]);
            (zoomed.zoom != start.zoom, app.view.unwrap().center != zoomed.center)
        };
        let (map, panel) = (egui::pos2(200.0, 250.0), egui::pos2(560.0, 75.0));
        assert_eq!(moves(None, panel), (true, true), "no panel there");
        for p in [Panel::Layers, Panel::Quests, Panel::Squad] {
            assert_eq!(moves(Some(p), map), (true, true));
            // Between the lines too, where nothing else takes the mouse.
            for y in (55..110).step_by(5) {
                assert_eq!(moves(Some(p), egui::pos2(panel.x, y as f32)), (false, false), "{y}");
            }
        }
    }

    #[test]
    fn a_click_on_a_field_asks_for_the_keyboard() {
        for (panel, heights) in [(Panel::Squad, 100..260), (Panel::Quests, 40..80)] {
            let mut app = app();
            app.take_map(loaded("customs"));
            app.panel = Some(panel);
            let fields = heights.step_by(6).filter(|y| {
                click(&mut app, egui::pos2(560.0, 20.0));
                assert!(!app.typing);
                app.panel = Some(panel);
                click(&mut app, egui::pos2(560.0, *y as f32));
                std::mem::take(&mut app.typing)
            });
            assert!(fields.count() > 0, "{panel:?}");
        }
    }

    #[test]
    fn a_ticked_quest_goes_on_the_map() {
        use ts_map::markers::{Quest, QuestState};
        let mut app = app();
        let mut map = loaded("customs");
        let quest = |id: &str, state| Quest { state, ..quest(id, Vec::new()) };
        let blocked = QuestState::Blocked { after: Vec::new(), level: Some(9), more: None };
        map.quests = vec![quest("open", QuestState::Open), quest("blocked", blocked), quest("done", QuestState::Done)];
        app.take_map(map);
        let on = |app: &MapApp| app.quests_on.iter().cloned().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" ");
        assert_eq!(on(&app), "open");
        app.show_quest("blocked", true);
        app.show_quest("done", true);
        app.show_quest("open", false);
        assert_eq!(on(&app), "blocked done");
        let kept = |app: &MapApp| app.settings.quests.values().map(|q| q.len()).sum::<usize>();
        assert_eq!(kept(&app), 2, "the one that is over is not kept");
        app.show_quest("blocked", false);
        app.show_quest("open", true);
        assert_eq!((on(&app).as_str(), kept(&app)), ("done open", 0), "back to what the tracker says");
    }

    #[test]
    fn a_change_of_mode_loads_the_map_again() {
        let dir = std::env::temp_dir().join(format!("rublens-map-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::under(&dir, true);
        let (store, _) = ConfigStore::open(&paths.config_file).unwrap();
        let english = ts_config::LanguageSetting::Fixed(Locale::En);
        store.update(|s| s.general.ui_language = english).unwrap();
        let mut app = MapApp::new(&store.get(), &paths, Locale::En, egui::Context::default());
        app.store = Some(store);
        // Unknown map: nothing is downloaded.
        app.wanted = "none".into();
        app.refresh_source();
        assert_eq!(app.request, 0, "nothing changed");
        app.store.as_ref().unwrap().update(|s| s.general.game_mode = ts_core::GameMode::Season).unwrap();
        app.refresh_source();
        assert_eq!((app.request, app.source.mode), (1, ts_core::GameMode::Season));
        let french = ts_config::LanguageSetting::Fixed(Locale::Fr);
        app.store.as_ref().unwrap().update(|s| s.general.ui_language = french).unwrap();
        app.refresh_source();
        assert_eq!((app.request, app.source.locale, app.t("quests")), (2, Locale::Fr, "Quêtes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_floor_is_loaded_once() {
        let mut app = app();
        app.take_map(loaded("customs"));
        let tiles = || TileImage { image: egui::ColorImage::filled([1, 1], egui::Color32::BLACK), area: [0.0; 4] };
        app.floors_loading = vec![0];
        app.on_ready(Ready::Floor("customs".into(), 0, Ok(tiles())));
        app.on_ready(Ready::Floor("customs".into(), 0, Ok(tiles())));
        assert_eq!((app.tiles.len(), app.floors_loading.len()), (1, 0));
    }

    #[test]
    fn a_clicked_marker_stays_open_with_its_quest() {
        let mut app = app();
        let mut map = loaded("customs");
        let marker = |quest: Option<&str>| ts_map::Marker {
            layer: if quest.is_some() { Layer::Quest } else { Layer::ExtractPmc },
            position: Vec3::new(1.0, 1.0, 1.0),
            shape: Default::default(),
            name: "ZB-1013".into(),
            detail: String::new(),
            rules: vec![ts_map::Rule::Key("K".into()), ts_map::Rule::Coop],
            quest: quest.map(str::to_owned),
            task: None,
            shared: false,
            defined: false,
            optional: false,
        };
        map.markers = vec![marker(None), marker(Some("q"))];
        assert_eq!(app.caption(&map.markers[0]), "ZB-1013 · key · co-op");
        app.take_map(map);
        app.pick(Some(1));
        assert_eq!((app.pinned, app.quest_shown()), (Some(1), Some("q")));
        app.pick(Some(0));
        assert_eq!((app.pinned, app.quest_shown()), (Some(0), None));
        app.pick(Some(0));
        assert_eq!(app.pinned, None, "a second click closes it");
        app.pick(Some(1));
        app.take_map(loaded("woods"));
        assert_eq!((app.pinned, app.quest_shown()), (None, None), "another map");
    }

    #[test]
    fn a_right_click_shows_a_place_and_takes_it_back() {
        let mut app = app();
        app.take_map(loaded("customs"));
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0));
        let view = View::fit(Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(1000.0)), screen.size());
        let click = egui::pos2(200.0, 300.0);
        app.toggle_place(view, screen, click);
        let mark = app.mark.clone().unwrap();
        let on_map = app.map.as_ref().unwrap().projection.to_map(Vec3::new(mark.at[0], 0.0, mark.at[1]));
        assert!(view.to_screen(screen, on_map).distance(click) < 0.5);
        app.toggle_place(view, screen, egui::pos2(400.0, 300.0));
        assert_ne!(app.mark.as_ref(), Some(&mark), "one place at a time");
        app.toggle_place(view, screen, egui::pos2(403.0, 300.0));
        assert!(app.mark.is_none());
    }

    #[test]
    fn the_path_of_the_raid_is_kept_in_order() {
        let mut app = app();
        let shot = |x: f32| ts_platform::screenshots::Shot { minute: String::new(), position: [x, 0.0, 0.0], heading: 0.0 };
        let at = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        app.on_update(Update::Path(vec![(shot(1.0), at(1)), (shot(2.0), at(2))]));
        app.on_update(Update::Shot(shot(2.0), at(2)));
        app.on_update(Update::Shot(shot(3.0), at(3)));
        assert_eq!(app.path.iter().map(|(p, _)| p.x).collect::<Vec<_>>(), [1.0, 2.0, 3.0]);
        app.on_update(Update::Raid(Some(Raid::default())));
        assert!(app.path.is_empty(), "another raid");
    }

    #[test]
    fn a_strange_map_name_does_not_stop_the_panel() {
        let mut app = app();
        app.code = InviteCode::random().ok();
        app.panel = Some(Panel::Squad);
        for (i, map) in ["-", "a--b", "x-", "customs"].into_iter().enumerate() {
            let place = ts_group::Place { map: map.into(), raid: ts_group::RaidId::default(), at: None, taken: None };
            let m = ts_group::Message::decode(&ts_group::Message::new(&format!("m{i}"), "x", 1, Some(place)).encode()).unwrap();
            app.on_update(Update::Squad(Event::Message(Box::new(m), ts_core::time::now_unix())));
        }
        assert_eq!(app.roster.members().len(), 4);
        let ctx = app.ctx.clone();
        crate::snapshot::Snapshot::new(ctx).render((600, 600), 1.0, GROUND, |ui| {
            app.draw(ui);
        });
        assert_eq!(app.map_name("streets-of-tarkov"), "Streets of Tarkov");
    }

    #[test]
    fn the_map_follows_the_raids() {
        let mut a = AutoOpen::default();
        assert_eq!(a.follow(None, true, false), None);
        assert_eq!(a.follow(Some("10:00"), true, false), Some(Change::Open));
        assert_eq!(a.follow(Some("10:00"), true, false), None, "closed by the player: stays closed");
        assert_eq!(a.follow(None, true, false), None, "nothing to close");
        assert_eq!(a.follow(Some("11:00"), true, false), Some(Change::Open));
        // The menu between two raids was missed.
        assert_eq!(a.follow(Some("12:00"), true, true), Some(Change::Show));
        assert_eq!(a.follow(Some("12:00"), true, true), None, "hidden by the player: stays hidden");
        assert_eq!(a.follow(None, true, true), Some(Change::Close));
    }

    #[test]
    fn a_map_opened_by_hand_is_left_alone() {
        let mut a = AutoOpen::default();
        assert_eq!(a.follow(Some("10:00"), true, true), Some(Change::Show), "it may be hidden");
        assert_eq!(a.follow(Some("10:00"), true, false), None, "closed by the player: stays closed");
        assert_eq!(a.follow(None, true, true), None);
        // Opened for the raid, closed, then opened again with the key.
        assert_eq!(a.follow(Some("10:30"), true, false), Some(Change::Open));
        a.opened_by_hand();
        assert_eq!(a.follow(None, true, true), None);
        assert_eq!(a.follow(Some("11:00"), false, false), None);
        assert_eq!(a.follow(Some("11:00"), true, false), Some(Change::Open), "turned on during the raid");
    }

    #[test]
    fn the_window_is_moved_and_resized_with_the_cursor() {
        let grab = |edges| Grab { cursor: Point::new(10, 10), window: R::new(0, 0, 600, 500), edges };
        assert_eq!(grabbed(&grab((false, false, false)), Point::new(15, 7), 1.0), R::new(5, -3, 605, 497));
        assert_eq!(grabbed(&grab((false, true, true)), Point::new(60, 40), 1.0), R::new(0, 0, 650, 530));
        assert_eq!(grabbed(&grab((true, false, false)), Point::new(900, 10), 1.0), R::new(180, 0, 600, 500), "smallest width");
    }
}
