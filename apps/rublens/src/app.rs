//! Main loop: shortcuts, scans (on demand and automatic), card or panel, tray
//! icon menu, settings.
//!
//! A single thread does all the work (a scan takes a few tens of ms). The
//! other threads (shortcuts, data, display) only talk to it through channels.
//! No shared lock, no global state.

use crate::cards::{self, Failure, PriceInput, ReadyInput, Wanted};
use crate::labels::{self, Labels};
use crate::map;
use crate::stash::{Engine, Job, Outcome, StashItem, StashReader, Task, compare_icons};
use crate::update::{self, UpdateWorker};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, never, select, tick};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use ts_capture::{GdiCapturer, ScreenCapturer, Stretch, Unstretch};
use ts_config::{AppPaths, ConfigStore, DisplayMode, Hotkey, LanguageSetting, Settings};
use ts_core::amount::undercut;
use ts_core::pricing::summarize;
use ts_core::progress::SeenTraders;
use ts_core::{AmmoAdvice, AmmoVerdict, Buyer, Catalog, GameMode, Item, Locale, Progress};
use ts_data::report::Report;
use ts_data::{CatalogStore, DataConfig, DataService, IconConfig, IconStore, TrackerConfig, TrackerService, TrackerState};
use ts_input::{HotkeyEvent, HotkeyListener};
use ts_ocr::WinOcr;
use ts_overlay::{Card, Overlay, OverlayEvent, PanelRequest, ShowRequest, Style, TrayEntry, TrayMenu, external};
use ts_platform::game::{find_game_window, refresh_game_window, ui_scale_for};
use ts_platform::game_logs::{GameWatcher, LogsFolder};
use ts_platform::game_settings::{LanguageWatcher, ResolutionWatcher};
use ts_platform::{GameWindow, Point, Rect};
use ts_scan::{
    AutoTiming, Confidence, Dwell, IconPolicy, IconSample, Identification, InspectLooks, Inventory, Located, MatchPolicy, OcrMismatch,
    Owned, QuestRead, Reading, ScanContext, ScanError, ScanKind, ScanTimings, Scanner, ScannerConfig, Step, Target, card_gone,
    cursor_locked, icon_candidates, identify, identify_lines, identify_short, resolve_with_icons, same_slot,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Scan(ScanKind),
    ToggleMode,
    ToggleAuto,
    ToggleAmmo,
    ToggleMap,
    ToggleStash(StashKind),
    CopyPrice,
    OpenWiki,
    Report,
}

/// What is shown on the items of the stash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StashKind {
    Prices,
    /// What to keep, what to sell.
    Sort,
    /// The map of each key.
    Keys,
}

/// Tray icon menu identifiers.
mod menu {
    pub const PVP: u32 = 1;
    pub const PVE: u32 = 2;
    pub const REFRESH: u32 = 3;
    pub const SETTINGS: u32 = 4;
    pub const LOGS: u32 = 5;
    pub const QUIT: u32 = 6;
    pub const AUTO: u32 = 7;
    pub const PANEL: u32 = 8;
    pub const MOVE_PANEL: u32 = 9;
    pub const CHECK_UPDATE: u32 = 10;
    pub const INSTALL_UPDATE: u32 = 11;
    pub const AMMO: u32 = 12;
    pub const SEASON: u32 = 13;
    pub const MAP: u32 = 14;
}

/// A scan request older than this (key repeated during a scan) is ignored.
const STALE_SCAN: Duration = Duration::from_millis(800);
const TICK: Duration = Duration::from_millis(250);
const GAME_REFRESH: Duration = Duration::from_secs(2);
const CONFIG_POLL: Duration = Duration::from_secs(2);
const TRAY_REFRESH: Duration = Duration::from_secs(60);
/// Time given to our other windows to close when the application exits.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
const READY_DURATION: Duration = Duration::from_secs(6);
const PREVIEW_DURATION: Duration = Duration::from_secs(5);
/// First check right after an update: its installer is still running, and its
/// file cannot be removed yet. Otherwise the first check is immediate.
const CHECK_AFTER_UPDATE: Duration = Duration::from_secs(20);
/// Automatic reads kept in memory (name fingerprint → item).
const AUTO_CACHE: usize = 512;
/// How often the title of an inspect window with a card is checked, to hide
/// the card once the window closes.
const INSPECT_CHECK: Duration = Duration::from_millis(500);

struct App {
    /// Reads the stash in the menus.
    memory: Option<StashMemory>,
    remembered: Remembered,
    /// Levels of the traders seen in the game, in the current mode.
    seen_traders: SeenTraders,
    paths: AppPaths,
    store: Arc<ConfigStore>,
    /// Settings in use: the saved ones, completed by the tracker.
    settings: Arc<Settings>,
    tracker: TrackerService,
    /// Progress of the player in the current mode, from the tracker.
    progress: Option<Progress>,
    detected_game_locale: Option<Locale>,
    language_watcher: LanguageWatcher,
    resolution_watcher: ResolutionWatcher,
    locale: Locale,
    labels: &'static Labels,
    data: DataService,
    catalogs: Arc<CatalogStore>,
    scanner: Scanner<WinOcr>,
    ocr_warning: Option<OcrMismatch>,
    /// Captures in pixels of the game, like every place read on screen: see
    /// [`ts_capture::Stretch`]. Only [`App::cursor`] and what goes to the overlay
    /// know the pixels of the screen.
    capturer: Unstretch<GdiCapturer>,
    /// Size of the game compared to its window: the screen tells.
    drawn: DrawnSize,
    policy: MatchPolicy,
    /// Reference icons, to settle doubtful icon-name reads.
    icons: Option<Arc<IconStore>>,
    overlay: Overlay,
    hotkeys: Hotkeys,
    auto: Option<AutoScan>,
    panel: PanelView,
    /// Prices on every item on screen, while they are shown.
    stash: Option<StashView>,
    /// Maps of the keys, once read, and what they were read from.
    key_maps: Option<(KeySource, Option<ts_map::KeyMaps>)>,
    key_answer: (crossbeam_channel::Sender<KeyAnswer>, Receiver<KeyAnswer>),
    /// Ammo chart opened by the application.
    ammo: Option<Child>,
    /// Report window, while it is open.
    report: Option<Child>,
    /// Raid map opened by the application.
    map: Option<Child>,
    map_auto: map::AutoOpen,
    map_purge: map::Purge,
    /// Asked to close, not gone yet.
    map_closing: bool,
    game: Option<GameWindow>,
    game_checked: Option<Instant>,
    /// Follows the PvP / PvE mode the player picks in the game.
    game_watcher: GameWatcher,
    game_logs: LogsFolder,
    config_mtime: Option<SystemTime>,
    config_checked: Instant,
    tray_refreshed: Instant,
    started: Instant,
    updates: UpdateWorker,
    update_checked: Option<Instant>,
    /// Newer published version.
    update_available: Option<ts_update::Manifest>,
    /// Version downloaded for the next start.
    update_staged: Option<String>,
    installing: bool,
    /// Installer of the update, while it runs. It asks us to quit when ready.
    installer: Option<Child>,
    just_updated: bool,
    quit: bool,
}

/// Running auto scan.
struct AutoScan {
    dwell: Dwell,
    ticker: Receiver<Instant>,
    /// Item whose card is shown under the cursor.
    shown: Option<Shown>,
    /// Reads already done: name fingerprint → item (`None`: unknown).
    cache: HashMap<u64, Option<Identification>>,
    /// Doubtful icon-name read: waiting for the tooltip or the reference
    /// icons, with the loading bar on the item.
    doubt: Option<Doubtful>,
    /// Looks for an inspect window after each click.
    inspect_looks: InspectLooks,
    /// Inspect window whose card is shown.
    inspect: Option<InspectShown>,
    /// Is a key that closes menus down, and when was one last pressed.
    menu_key_down: bool,
    menu_key: Option<Instant>,
}

/// Card shown next to an inspect window, until the window closes.
#[derive(Debug, Clone, Copy)]
struct InspectShown {
    title_bar: Rect,
    /// Title text: its fingerprint changes when the window closes.
    text: Rect,
    signature: u64,
    item: usize,
    checked: Instant,
}

/// An icon-name read too uncertain to show on its own.
struct Doubtful {
    signature: u64,
    /// The item: the doubt ends when the cursor leaves it.
    cell: Rect,
    ctx: ScanContext,
    /// What the icon name gave, if it could be read and matched.
    ident: Option<Identification>,
    candidates: Vec<usize>,
    sample: Option<IconSample>,
    /// Some reference icons are still downloading.
    icons_pending: bool,
    since: Instant,
}

/// Card shown for the hovered item. As long as it is the same item, the card
/// does not move, even if another read finds the item elsewhere (for example
/// the tooltip that appears after the icon name).
#[derive(Debug, Clone, Copy)]
struct Shown {
    /// Fingerprint of the last name read (0: on-demand scan).
    signature: u64,
    /// Area the cursor must not leave.
    area: Rect,
    item: usize,
    /// Card from an on-demand scan: the auto scan does not hide it.
    manual: bool,
    /// Since when the auto scan has found nothing.
    missing_since: Option<Instant>,
}

impl AutoScan {
    fn new(s: &Settings) -> Self {
        let a = &s.scan.auto;
        let timing = AutoTiming {
            rest: Duration::from_millis(a.rest_ms),
            retry: Duration::from_millis(a.retry_ms),
            search: Duration::from_millis(a.search_ms),
            confirm: Duration::from_millis(a.confirm_ms),
            hold: Duration::from_millis(a.hold_ms),
            ..AutoTiming::default()
        };
        AutoScan {
            dwell: Dwell::new(timing),
            ticker: tick(Duration::from_millis(a.poll_ms)),
            shown: None,
            cache: HashMap::new(),
            doubt: None,
            inspect_looks: InspectLooks::default(),
            inspect: None,
            menu_key_down: false,
            menu_key: None,
        }
    }

    /// The shown item is there, or has to be looked for again.
    /// Places were in other pixels: everything is read again.
    fn start_over(&mut self) {
        self.shown = None;
        self.inspect = None;
        self.doubt = None;
        self.dwell.away();
    }

    fn found_again(&mut self) {
        if let Some(shown) = self.shown.as_mut() {
            shown.missing_since = None;
        }
    }

    /// The shown item was not found by this read.
    fn missed(&mut self, now: Instant) {
        if let Some(shown) = self.shown.as_mut() {
            shown.missing_since.get_or_insert(now);
        }
    }
}

/// Fixed panel: current content and visibility.
#[derive(Default)]
struct PanelView {
    visible: bool,
    content: Option<Card>,
    /// Preview requested from the settings: visible even with the game in the
    /// background.
    preview_until: Option<Instant>,
}

/// Without any item for this long, the item prices are turned off.
const STASH_CLOSED: Duration = Duration::from_secs(1);

/// Address, game mode and language the maps of the keys were read with.
type KeySource = (String, GameMode, Locale);
type KeyAnswer = (KeySource, Option<ts_map::KeyMaps>);

/// The stash is written to disk at most this often.
const STASH_SAVE: Duration = Duration::from_secs(5);

/// What the stash of a game mode holds, from what was seen of it.
struct Remembered {
    mode: GameMode,
    inventory: Inventory,
    owned: HashMap<String, Owned>,
    /// Not on disk yet, since then.
    unsaved: Option<Instant>,
}

impl Remembered {
    fn file(cache: &Path, mode: GameMode) -> PathBuf {
        cache.join(format!("stash-{mode}.json").to_lowercase().replace(' ', "-"))
    }

    /// Turned off: nothing is kept.
    fn forget(cache: &Path) {
        for mode in GameMode::ALL {
            let _ = std::fs::remove_file(Self::file(cache, mode));
        }
    }

    /// Empty without the file, or when it is not readable.
    fn load(cache: &Path, mode: GameMode) -> Remembered {
        let inventory: Inventory =
            std::fs::read(Self::file(cache, mode)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Remembered { mode, owned: inventory.owned(), inventory, unsaved: None }
    }

    fn save(&mut self, cache: &Path) {
        if self.unsaved.take().is_none() {
            return;
        }
        let file = Self::file(cache, self.mode);
        let written = serde_json::to_vec(&self.inventory).map_err(std::io::Error::other).and_then(|b| {
            // Whole or not at all, even if the computer stops here.
            let new = file.with_extension("new");
            std::fs::write(&new, b)?;
            std::fs::rename(&new, &file)
        });
        if let Err(e) = written {
            tracing::warn!("stash not saved: {e}");
        }
    }
}

fn traders_file(cache: &Path, mode: GameMode) -> PathBuf {
    cache.join(format!("traders-{mode}.json").to_lowercase().replace(' ', "-"))
}

/// Levels of the traders the game showed last; empty when turned off.
pub fn seen_traders(s: &Settings, paths: &AppPaths) -> SeenTraders {
    if !s.progress.read_traders {
        return SeenTraders::new();
    }
    let file = std::fs::read(traders_file(&paths.cache_dir, s.general.game_mode)).ok();
    file.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The next look is for the traders rather than the stash: one in four, so that
/// the rows of the stash are still seen while scrolling, or at once to confirm
/// a first read.
fn traders_turn(turn: u8, look: &SeenTraders) -> bool {
    turn.is_multiple_of(4) || !look.is_empty()
}

/// Levels known after a look at the screen, which may miss some traders;
/// `None` when it says the same as before.
fn add_traders(known: &SeenTraders, look: &SeenTraders) -> Option<SeenTraders> {
    let mut all = known.clone();
    all.extend(look.iter().map(|(id, &level)| (id.clone(), level)));
    (all != *known).then_some(all)
}

/// Reader of the stash and of the traders, while the game is out of raid.
struct StashMemory {
    reader: StashReader,
    ticker: Receiver<Instant>,
    /// Looks asked for so far.
    turn: u8,
    /// Last levels read: they count once read twice in a row.
    look: SeenTraders,
}

/// Prices shown on the items (stash, containers).
struct StashView {
    kind: StashKind,
    reader: StashReader,
    ticker: Receiver<Instant>,
    /// Some prices were shown since the key was pressed.
    found: bool,
    /// No item on screen since then.
    empty_since: Option<Instant>,
    /// Last read, to draw the labels again without reading the screen.
    items: Vec<StashItem>,
    catalog: Arc<Catalog>,
}

pub fn run(paths: AppPaths, just_updated: bool) -> Result<()> {
    let (store, _) = ConfigStore::open(&paths.config_file).context("reading the configuration")?;
    let store = Arc::new(store);
    let progress = tracked_progress(&store.get(), &paths);
    let settings = Arc::new(store.get().with_progress(progress.as_ref()));

    if !settings.stash.remember {
        Remembered::forget(&paths.cache_dir);
    }
    let update_dir = paths.cache_dir.join("update");
    if !just_updated && updates_itself(&settings) && update::install_staged(&update_dir) {
        return Ok(());
    }

    let game_settings = ts_platform::game_settings::read();
    if game_settings.fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        tracing::warn!("the game is in exclusive fullscreen: the card cannot be shown on top of it; switch to borderless windowed");
    }
    let detected_game_locale = game_settings.language.or_else(ts_platform::system::user_locale);
    let locale = settings.general.game_language.resolve(detected_game_locale);
    let labels = labels::for_locale(settings.general.ui_language.resolve(ts_platform::system::user_locale()));

    let data = DataService::start(data_config(&settings, &paths, locale));
    let catalogs = data.store();
    let ocr = ts_scan::open_ocr(locale).context("no Windows OCR engine available")?;
    tracing::info!("game language: {locale}; OCR: {}", ocr.engine.language());
    if let Some(w) = &ocr.warning {
        tracing::warn!("{w}");
    }
    let (overlay, overlay_events) = Overlay::start(style(&settings), Some(TrayMenu::default())).context("creating the display")?;

    let icons = icon_store(&settings, &paths);
    let tracker = TrackerService::start(tracker_config(&settings), paths.cache_dir.clone());
    let mut app = App {
        hotkeys: Hotkeys::new(bindings(&settings)),
        auto: settings.scan.auto.enabled.then(|| AutoScan::new(&settings)),
        panel: PanelView::default(),
        stash: None,
        memory: None,
        remembered: Remembered::load(&paths.cache_dir, settings.general.game_mode),
        seen_traders: seen_traders(&settings, &paths),
        key_maps: None,
        key_answer: crossbeam_channel::unbounded(),
        ammo: None,
        report: None,
        map: None,
        map_auto: map::AutoOpen::default(),
        map_purge: map::Purge::default(),
        map_closing: false,
        config_mtime: mtime(&paths.config_file),
        paths,
        store,
        settings,
        tracker,
        progress,
        detected_game_locale,
        language_watcher: LanguageWatcher::new(),
        resolution_watcher: ResolutionWatcher::default(),
        locale,
        labels,
        data,
        catalogs,
        scanner: Scanner::new(ocr.engine, ScannerConfig::default()),
        ocr_warning: ocr.warning,
        capturer: Unstretch::new(GdiCapturer::new()),
        drawn: DrawnSize::default(),
        policy: MatchPolicy::default(),
        icons,
        overlay,
        game: None,
        game_checked: None,
        game_watcher: GameWatcher::new(),
        game_logs: LogsFolder::default(),
        config_checked: Instant::now(),
        tray_refreshed: Instant::now(),
        started: Instant::now(),
        updates: UpdateWorker::start(update_dir),
        update_checked: None,
        update_available: None,
        update_staged: None,
        installing: false,
        installer: None,
        just_updated,
        quit: false,
    };
    app.overlay.exclude_from_capture(app.settings.overlay.hide_from_captures);
    app.refresh_tray();
    app.show_ready();

    let config_updates = app.store.subscribe();
    let catalog_updates = app.catalogs.subscribe();
    let update_events = app.updates.events().clone();
    let tracker_events = app.tracker.events().clone();
    let ticker = tick(TICK);
    app.on_tick();
    loop {
        let hotkey_events = app.hotkeys.receiver();
        let key_answers = app.key_answer.1.clone();
        let stash_ticks = app.stash.as_ref().map_or_else(never, |v| v.ticker.clone());
        let stash_outcomes = app.stash.as_ref().map_or_else(never, |v| v.reader.outcomes().clone());
        let memory_ticks = app.memory.as_ref().map_or_else(never, |m| m.ticker.clone());
        let memory_outcomes = app.memory.as_ref().map_or_else(never, |m| m.reader.outcomes().clone());
        let auto_ticks = app.auto.as_ref().map_or_else(never, |a| a.ticker.clone());
        select! {
            recv(hotkey_events) -> ev => match ev {
                Ok(ev) => app.on_hotkey(ev),
                // Hotkey thread stopped: it is restarted on the next tick.
                Err(_) => app.hotkeys.reset(),
            },
            recv(auto_ticks) -> _ => app.on_auto_tick(),
            recv(key_answers) -> maps => if let Ok(maps) = maps { app.on_key_maps(maps) },
            recv(stash_ticks) -> _ => app.on_stash_tick(),
            recv(stash_outcomes) -> outcome => match outcome {
                Ok(outcome) => app.on_stash_read(outcome),
                Err(_) => app.hide_stash(),
            },
            recv(memory_ticks) -> _ => app.on_memory_tick(),
            recv(memory_outcomes) -> outcome => app.on_memory(outcome.unwrap_or_else(|e| Outcome::Failed(e.to_string()))),
            recv(overlay_events) -> ev => match ev {
                Ok(OverlayEvent::Menu(menu::QUIT)) | Err(_) => break,
                Ok(ev) => app.on_overlay(ev),
            },
            recv(config_updates) -> s => if let Ok(s) = s { app.use_settings(&s) },
            recv(catalog_updates) -> _ => app.on_catalog(),
            recv(tracker_events) -> ev => if let Ok((mode, state)) = ev { app.on_progress(mode, state) },
            recv(update_events) -> ev => if let Ok(ev) = ev { app.on_update(ev) },
            recv(ticker) -> _ => app.on_tick(),
        }
        if app.quit {
            break;
        }
    }
    tracing::info!("shutdown requested");
    app.remembered.save(&app.paths.cache_dir);
    app.close_map();
    if let Some(pid) = app.ammo_process() {
        ts_platform::system::close_windows_of(pid);
        ts_platform::system::wait_for_process(pid, CLOSE_TIMEOUT);
    }
    if let Some(pid) = app.report_process() {
        ts_platform::system::close_windows_of(pid);
        ts_platform::system::wait_for_process(pid, CLOSE_TIMEOUT);
    }
    crate::report_ui::discard_draft(&app.paths);
    // A map still opening has no window to close yet: asked again.
    let end = Instant::now() + CLOSE_TIMEOUT;
    while app.map_process().is_some() && Instant::now() < end {
        app.close_map();
        std::thread::sleep(Duration::from_millis(50));
    }
    crate::settings_ui::close_open(CLOSE_TIMEOUT);
    Ok(())
}

impl App {
    fn on_tick(&mut self) {
        let now = Instant::now();
        self.refresh_game(now, false);
        let in_game = self.game_foreground();
        self.hotkeys.set_active(in_game || !self.settings.scan.hotkeys_only_in_game);
        self.update_panel(now, in_game);
        self.follow_stash(in_game);
        if now.duration_since(self.config_checked) >= CONFIG_POLL {
            self.config_checked = now;
            self.poll_config_file();
        }
        if now.duration_since(self.tray_refreshed) >= TRAY_REFRESH {
            self.refresh_tray();
        }
        self.maybe_check_update(now);
        self.watch_installer();
    }

    /// Update check at startup, then periodic.
    fn maybe_check_update(&mut self, now: Instant) {
        let u = &self.settings.update;
        if !u.check || self.installing {
            return;
        }
        let due = match self.update_checked {
            None => !self.just_updated || now.duration_since(self.started) >= CHECK_AFTER_UPDATE,
            Some(t) => now.duration_since(t) >= Duration::from_secs(u.interval_hours * 3600),
        };
        if due {
            self.check_update(false);
        }
    }

    fn check_update(&mut self, manual: bool) {
        // A check may clear the download folder.
        if self.installing {
            return;
        }
        self.update_checked = Some(Instant::now());
        self.updates.send(update::Request::Check { url: self.settings.update.manifest_url.clone(), manual });
    }

    fn install_update(&mut self) {
        let Some(manifest) = self.update_available.clone() else { return };
        if self.installing {
            return;
        }
        self.installing = true;
        tracing::info!("installing version {}", manifest.version);
        let card = Card::message(format!("{} (v{})", self.labels.update_installing, manifest.version), None, ts_overlay::Tone::Normal);
        self.toast(card, Duration::from_secs(4));
        self.updates.send(update::Request::Download { url: self.settings.update.manifest_url.clone(), manifest });
        self.refresh_tray();
    }

    fn on_update(&mut self, ev: update::Event) {
        let l = self.labels;
        match ev {
            update::Event::Available { manifest, manual } => {
                let new = self.update_available.as_ref().is_none_or(|m| m.version != manifest.version);
                tracing::info!("update available: {} (installed: {})", manifest.version, update::CURRENT);
                let url = self.settings.update.manifest_url.clone();
                let auto = updates_itself(&self.settings) && !self.installing;
                if auto {
                    self.updates.send(update::Request::Stage { url, manifest: manifest.clone(), manual });
                }
                // In game, it is only shown in the menu: no card pops up
                // unrequested. An automatic download tells when it is ready.
                if manual || (new && !auto && !self.game_foreground()) {
                    let card = Card::message(
                        l.pair(l.update_available, &format!("v{}", manifest.version)),
                        Some(if auto { l.update_downloading } else { l.update_hint }.to_owned()),
                        ts_overlay::Tone::Normal,
                    );
                    self.toast(card, Duration::from_secs(8));
                }
                self.update_available = Some(manifest);
                self.refresh_tray();
            }
            update::Event::UpToDate { manual } => {
                tracing::info!("up to date ({})", update::CURRENT);
                if manual {
                    let card = Card::message(format!("{} (v{})", l.up_to_date, update::CURRENT), None, ts_overlay::Tone::Normal);
                    self.toast(card, Duration::from_secs(4));
                }
            }
            update::Event::CheckFailed { manual, error, not_found } => {
                if not_found {
                    tracing::info!("no release published ({error})");
                } else {
                    tracing::warn!("update check failed: {error}");
                }
                if manual {
                    let (title, footer) = if not_found { (l.no_release, None) } else { (l.update_failed, Some(error)) };
                    self.toast(Card::message(title, footer, ts_overlay::Tone::Error), Duration::from_secs(6));
                }
            }
            update::Event::Staged { version, manual } => {
                let new = self.update_staged.as_ref() != Some(&version);
                if new {
                    tracing::info!("version {version} downloaded: installed at the next start");
                }
                if !self.installing && (manual || (new && !self.game_foreground())) {
                    let card = Card::message(
                        l.pair(l.update_ready, &format!("v{version}")),
                        Some(l.update_ready_hint.to_owned()),
                        ts_overlay::Tone::Normal,
                    );
                    self.toast(card, Duration::from_secs(8));
                }
                self.update_staged = Some(version);
            }
            // The update is still in the menu.
            update::Event::StageFailed { manual, error } => {
                tracing::warn!("update not downloaded: {error}");
                if manual {
                    self.toast(Card::message(l.update_failed, Some(error), ts_overlay::Tone::Error), Duration::from_secs(6));
                }
            }
            update::Event::Downloaded { installer, version } => match ts_update::start_installer(&installer) {
                Ok(child) => {
                    tracing::info!("installer of version {version} started");
                    self.installer = Some(child);
                }
                Err(e) => self.update_failed(e.to_string()),
            },
            update::Event::DownloadFailed { error } => self.update_failed(error),
        }
    }

    /// The installer closes us before it copies the files: if it ends while we
    /// are still here, the update did not happen.
    fn watch_installer(&mut self) {
        let ended = self.installer.as_mut().and_then(|c| c.try_wait().transpose());
        if let Some(result) = ended {
            self.installer = None;
            let error = result.map_or_else(|e| e.to_string(), |status| format!("installer: {status}"));
            self.update_failed(error);
        }
    }

    fn update_failed(&mut self, error: String) {
        tracing::error!("update failed: {error}");
        self.installing = false;
        if let Some(page) = self.update_available.as_ref().map(|m| m.page.clone()).filter(|p| p.starts_with("https://")) {
            // Manual download from the release page.
            ts_platform::system::open_url(&page);
        }
        self.toast(Card::message(self.labels.update_failed, Some(error), ts_overlay::Tone::Error), Duration::from_secs(8));
        self.refresh_tray();
    }

    fn game_foreground(&self) -> bool {
        self.game.as_ref().is_some_and(|g| !g.minimized && ts_platform::game::is_foreground(g.hwnd))
    }

    fn refresh_game(&mut self, now: Instant, force: bool) {
        if !force && self.game_checked.is_some_and(|t| now.duration_since(t) < GAME_REFRESH) {
            return;
        }
        self.game_checked = Some(now);
        self.follow_game_mode();
        self.follow_game_language();
        let refreshed = self.game.as_ref().and_then(|g| refresh_game_window(g.hwnd));
        let game = refreshed.or_else(find_game_window);
        if game.is_some() != self.game.is_some() {
            match &game {
                Some(g) => {
                    tracing::info!("game detected: {}x{}, UI scale {:.3}", g.client_rect.width(), g.client_rect.height(), g.ui_scale())
                }
                None => tracing::info!("game closed"),
            }
        }
        self.game = game;
        self.follow_stretch();
        self.follow_raid();
    }

    /// Is the game drawn smaller than its window? Its window is then kept in
    /// pixels of the game.
    fn follow_stretch(&mut self) {
        let window = self.game.as_ref().filter(|g| !g.minimized).map(|g| g.client_rect);
        let size = ts_platform::game_settings::settings_dir().and_then(|dir| self.resolution_watcher.poll(&dir));
        let stretch = self.drawn.follow(window, size);
        if stretch != self.capturer.stretch {
            match stretch {
                Some(s) => {
                    tracing::info!("the game draws at {}x{}, shown {:.3} times larger", s.bounds().width(), s.bounds().height(), s.zoom())
                }
                None => tracing::info!("the game fills its window"),
            }
            self.capturer.stretch = stretch;
            // Places in other pixels: nothing shown is where it was.
            if let Some(auto) = self.auto.as_mut() {
                auto.start_over();
            }
            if let Some(view) = self.stash.as_mut() {
                view.items.clear();
                self.overlay.tags(Vec::new(), 1.0);
            }
            self.overlay.hide();
            self.overlay.progress_hide();
        }
        if let (Some(s), Some(game)) = (stretch, self.game.as_mut()) {
            game.client_rect = s.bounds();
        }
    }

    /// The cursor in pixels of the game, once its window and the size it draws
    /// at are up to date: to call before anything is read.
    fn pointer(&mut self, now: Instant, force: bool) -> Option<Point> {
        self.refresh_game(now, force);
        self.check_stretch(now);
        self.cursor()
    }

    /// Looks at the screen for the size the game draws at: its settings may say
    /// something else.
    fn check_stretch(&mut self, now: Instant) {
        let (Some(c), Some(window)) = (ts_platform::system::cursor_pos(), self.drawn.window) else { return };
        // Only a menu of the game tells, not what is over it.
        if !window.contains(c) || cursor_locked(window, c) || !self.game_foreground() || self.is_covered(c) {
            return;
        }
        if !self.drawn.is_time(now) {
            return;
        }
        let Some(region) = Rect::new(c.x - 150, c.y - 100, c.x + 150, c.y + 100).intersect(&window) else { return };
        let Ok(frame) = self.capturer.inner.capture(region) else { return };
        if let Some(seen) = Stretch::seen(window, self.drawn.said, &frame)
            && self.drawn.saw(seen, c)
        {
            self.refresh_game(now, true);
        }
    }

    /// Is one of our windows over the game there (pixels of the screen)?
    fn is_covered(&mut self, at: Point) -> bool {
        let windows = [self.ammo_process(), self.map_process(), self.report_process()];
        windows.iter().any(|w| w.is_some()) && windows.contains(&ts_platform::system::process_at(at))
    }

    fn stretch(&self) -> Option<Stretch> {
        self.capturer.stretch
    }

    /// The cursor, in pixels of the game.
    fn cursor(&self) -> Option<Point> {
        let cursor = ts_platform::system::cursor_pos()?;
        Some(self.stretch().map_or(cursor, |s| s.point_to_game(cursor)))
    }

    /// The screen under a cursor in pixels of the game, and its UI scale.
    fn monitor(&self, cursor: Point) -> Option<(Rect, f32)> {
        let stretch = self.stretch();
        let monitor = ts_platform::display::monitor_at(stretch.map_or(cursor, |s| s.point_to_screen(cursor)))?;
        let scale = ui_scale_for(monitor.rect.width(), monitor.rect.height());
        Some(stretch.map_or((monitor.rect, scale), |s| (s.rect_to_game(monitor.rect), scale / s.zoom())))
    }

    /// A request in pixels of the game, in those of the screen.
    fn on_screen(&self, req: ShowRequest) -> ShowRequest {
        match self.stretch() {
            Some(s) => to_screen(req, s),
            None => req,
        }
    }

    fn on_hotkey(&mut self, ev: HotkeyEvent<Action>) {
        match ev.action {
            Action::Scan(kind) => {
                if ev.at.elapsed() > STALE_SCAN {
                    tracing::debug!("scan ignored (request too old)");
                    return;
                }
                self.scan(kind);
            }
            Action::ToggleMode => self.set_mode(self.settings.general.game_mode.next()),
            Action::ToggleAuto => self.update_settings(|s| s.scan.auto.enabled = !s.scan.auto.enabled),
            Action::ToggleAmmo => self.toggle_ammo(),
            Action::ToggleMap => self.toggle_map(),
            Action::ToggleStash(kind) => self.toggle_stash(kind),
            Action::CopyPrice => self.copy_price(),
            Action::OpenWiki => self.open_wiki(),
            Action::Report => self.report(),
        }
    }

    fn on_overlay(&mut self, ev: OverlayEvent) {
        match ev {
            OverlayEvent::Menu(menu::PVP) => self.set_mode(GameMode::Regular),
            OverlayEvent::Menu(menu::PVE) => self.set_mode(GameMode::Pve),
            OverlayEvent::Menu(menu::SEASON) => self.set_mode(GameMode::Season),
            OverlayEvent::Menu(menu::REFRESH) => {
                self.data.refresh_now();
                self.tracker.refresh_now();
            }
            OverlayEvent::Menu(menu::SETTINGS) | OverlayEvent::TrayActivated => self.open_settings(),
            OverlayEvent::Menu(menu::AMMO) => self.toggle_ammo(),
            OverlayEvent::Menu(menu::MAP) => self.toggle_map(),
            OverlayEvent::Menu(menu::LOGS) => open_with("explorer.exe", &self.paths.logs_dir),
            OverlayEvent::Menu(menu::AUTO) => self.update_settings(|s| s.scan.auto.enabled = !s.scan.auto.enabled),
            OverlayEvent::Menu(menu::PANEL) => self.update_settings(|s| {
                s.overlay.display = match s.overlay.display {
                    DisplayMode::Card => DisplayMode::Panel,
                    DisplayMode::Panel => DisplayMode::Card,
                }
            }),
            OverlayEvent::Menu(menu::MOVE_PANEL) => self.update_settings(|s| s.overlay.panel.locked = !s.overlay.panel.locked),
            OverlayEvent::Menu(menu::CHECK_UPDATE) => self.check_update(true),
            OverlayEvent::Menu(menu::INSTALL_UPDATE) => self.install_update(),
            OverlayEvent::Menu(_) => {}
            OverlayEvent::PanelMoved { x, y } => self.update_settings(|s| {
                s.overlay.panel.x = x;
                s.overlay.panel.y = y;
            }),
            OverlayEvent::External(external::CONFIG_CHANGED) => {
                self.config_checked = Instant::now();
                self.poll_config_file();
            }
            OverlayEvent::External(external::PREVIEW) => self.show_preview(),
            OverlayEvent::External(external::CHECK_UPDATE) => self.check_update(true),
            OverlayEvent::External(external::REFRESH_PROGRESS) => self.tracker.refresh_now(),
            OverlayEvent::External(external::STEPS_CHANGED) => {
                self.follow_progress();
                self.tracker.steps_changed();
            }
            OverlayEvent::External(external::QUIT) => self.quit = true,
            OverlayEvent::External(_) => {}
        }
    }

    fn on_catalog(&mut self) {
        // Mode or language changed: the item indices may have changed.
        if let Some(a) = self.auto.as_mut() {
            a.cache.clear();
        }
        self.refresh_tray();
    }

    /// The tracker answered.
    fn on_progress(&mut self, mode: GameMode, state: TrackerState) {
        // The mode or the token may have changed since the read.
        let config = tracker_config(&self.settings);
        if mode == config.mode && state.is_from(config.token.as_deref()) {
            self.follow_progress();
        }
    }

    /// Takes what the tracker says and what was ticked on the map.
    fn follow_progress(&mut self) {
        let progress = tracked_progress(&self.settings, &self.paths);
        if progress != self.progress {
            self.use_progress(&self.store.get(), progress);
        }
    }

    /// The game reported a mode (main menu choice): the prices follow it.
    fn follow_game_mode(&mut self) {
        let Some(logs) = self.game_logs.get(&self.settings.general.game_dir) else { return };
        // The raids are followed too: read whatever the setting.
        let Some(mode) = self.game_watcher.poll(logs) else { return };
        if self.settings.general.follow_game_mode && mode != self.settings.general.game_mode {
            tracing::info!("game mode from the game logs: {mode:?}");
            self.set_mode(mode);
        }
    }

    fn set_mode(&mut self, mode: GameMode) {
        self.update_settings(|s| s.general.game_mode = mode);
    }

    fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        // The map and the settings window write the same file.
        self.poll_config_file();
        if let Err(e) = self.store.update(f) {
            tracing::warn!("setting not saved: {e}");
        }
    }

    /// Scan area and scale: the game window if the cursor is in it, otherwise
    /// the screen under the cursor (if shortcuts outside the game are allowed).
    fn scan_context(&self, cursor: Point) -> Result<ScanContext, Option<(Rect, f32)>> {
        let monitor = || self.monitor(cursor);
        match &self.game {
            Some(g) if !g.minimized && g.client_rect.contains(cursor) => {
                Ok(ScanContext { cursor, bounds: g.client_rect, ui_scale: g.ui_scale() })
            }
            Some(g) if !g.minimized && self.settings.scan.hotkeys_only_in_game => Err(monitor()),
            _ => monitor().map(|(bounds, ui_scale)| ScanContext { cursor, bounds, ui_scale }).ok_or(None),
        }
    }

    /// On-demand scan: capture → read → identification → card.
    fn scan(&mut self, kind: ScanKind) {
        let started = Instant::now();
        let Some(cursor) = self.pointer(started, true) else { return };
        // Read on click: never in raid (Shift+click fires while running
        // there), never outside the game, and with no failure message.
        let quiet = kind == ScanKind::Quick;
        if quiet && (!self.game_foreground() || self.game.as_ref().is_some_and(|g| cursor_locked(g.client_rect, cursor))) {
            return;
        }
        let ctx = match self.scan_context(cursor) {
            Ok(c) => c,
            Err(Some((bounds, scale))) if !quiet => return self.show_failure(&Failure::OutsideGame, cursor, bounds, scale),
            Err(_) => return,
        };

        let mut t = ScanTimings::default();
        self.scanner.know(&self.catalogs.catalog());
        let reading = match self.scanner.scan(&mut self.capturer, &ctx, kind, &mut t) {
            Ok(r) => r,
            Err(e) => {
                tracing::info!("scan {kind:?}: {e} ({} ms)", started.elapsed().as_millis());
                if !quiet {
                    let failure = match e {
                        ScanError::NothingFound => Failure::NothingFound,
                        ScanError::Unreadable | ScanError::Ocr(_) => Failure::Unreadable,
                        ScanError::OutOfBounds => Failure::OutsideGame,
                        ScanError::Capture(_) => Failure::Capture,
                    };
                    self.show_failure(&failure, cursor, ctx.bounds, ctx.ui_scale);
                }
                return;
            }
        };

        let catalog = self.catalogs.catalog();
        if catalog.is_empty() {
            return self.show_failure(&Failure::DataLoading, cursor, ctx.bounds, ctx.ui_scale);
        }
        let Some(ident) = self.identify(&reading) else {
            tracing::info!("scan {kind:?}: \"{}\" unknown", reading.text);
            return self.show_failure(&Failure::Unknown(reading.text), cursor, ctx.bounds, ctx.ui_scale);
        };
        let keep_inside = (reading.target == Target::Cell).then_some(reading.anchor);
        let name = self.present(&ident, reading.target, reading.anchor, keep_inside, &ctx, false);
        // The auto scan will not draw this item elsewhere.
        let area = self.hover_area(reading.target, reading.anchor, cursor, ctx.ui_scale, false);
        if let Some(a) = self.auto.as_mut() {
            a.shown = Some(Shown { signature: 0, area, item: ident.item_index, manual: true, missing_since: None });
        }
        tracing::info!(
            "scan {kind:?}: {:?} \"{}\" → {} ({:.0} %{}) | capture {:.0} ms ×{}, detection {:.1} ms, OCR {:.1} ms, total {} ms",
            reading.target,
            reading.text,
            name.unwrap_or_default(),
            ident.score * 100.0,
            ident.doubt.map(|d| format!(", doubt: {d:?}")).unwrap_or_default(),
            t.capture.as_secs_f64() * 1000.0,
            t.captures,
            t.detect.as_secs_f64() * 1000.0,
            t.ocr.as_secs_f64() * 1000.0,
            started.elapsed().as_millis()
        );
    }

    fn identify(&self, reading: &Reading) -> Option<Identification> {
        let catalog = self.catalogs.catalog();
        match reading.target {
            Target::Cell => identify_short(&catalog, &reading.text, reading.cells, &self.policy),
            Target::Tooltip | Target::Inspect => identify_lines(&catalog, &reading.lines, reading.clipped, &self.policy),
        }
    }

    /// Auto scan: tracks the cursor and reads when it stops.
    fn on_auto_tick(&mut self) {
        let Some(mut auto) = self.auto.take() else { return };
        self.auto_step(&mut auto);
        // The auto scan may have been turned off meanwhile (settings).
        if self.settings.scan.auto.enabled && self.auto.is_none() {
            self.auto = Some(auto);
        }
    }

    fn auto_step(&mut self, auto: &mut AutoScan) {
        let now = Instant::now();
        let before = self.stretch();
        let Some(cursor) = self.pointer(now, false) else { return };
        if self.stretch() != before {
            // `auto` is out of `self` for now: `follow_stretch` did not see it.
            auto.start_over();
            return;
        }
        // The ammo chart and the map are over the game: what they cover is not
        // read.
        let covered = self.is_covered(self.stretch().map_or(cursor, |s| s.point_to_screen(cursor)));
        let in_menu = self.game_foreground() && self.game.as_ref().is_some_and(|g| !cursor_locked(g.client_rect, cursor));
        let game = self.game.clone().filter(|g| in_menu && !covered && g.client_rect.contains(cursor));
        let card_mode = self.settings.overlay.display == DisplayMode::Card;
        let Some(game) = game else {
            auto.dwell.away();
            self.end_doubt(auto);
            let hovered = auto.shown.take().is_some();
            // Back in raid or out of the game, no inspect window is left. With
            // the cursor on another screen it may still be there.
            let inspected = !in_menu && auto.inspect.take().is_some();
            if (hovered || inspected) && card_mode {
                self.overlay.hide();
            }
            self.check_inspect(auto, now);
            return;
        };
        // A menu closed with the keyboard leaves the cursor where it was.
        let menu_key_down = ts_platform::system::menu_key_down();
        if menu_key_down && !auto.menu_key_down {
            auto.menu_key = Some(now);
            auto.found_again();
            auto.dwell.recheck(now);
        }
        auto.menu_key_down = menu_key_down;
        let ctx = ScanContext { cursor, bounds: game.client_rect, ui_scale: game.ui_scale() };
        let button_down = ts_platform::system::mouse_button_down();
        if auto.inspect_looks.observe(now, button_down) && self.settings.scan.auto.inspect {
            self.look_for_inspect(auto, &ctx, now);
        }
        self.check_inspect(auto, now);
        // Button held down (click, drag and drop): no read. The card stays: it
        // goes away by itself if the cursor leaves the item.
        if button_down {
            auto.dwell.away();
            self.end_doubt(auto);
            return;
        }
        // The cursor left the shown item: the card goes away (the display
        // handles that on its side).
        if auto.shown.is_some_and(|s| !kept_area(s.area, ctx.ui_scale).contains(cursor)) {
            auto.shown = None;
        }
        let search = auto.dwell.timing().search;
        if auto.doubt.as_ref().is_some_and(|d| !d.cell.contains(cursor) || now.duration_since(d.since) >= search) {
            self.end_doubt(auto);
        }
        self.settle_doubt_with_icons(auto, cursor);
        let step = auto.dwell.observe(now, cursor);
        if !auto.dwell.rests(now) {
            // Moving over the item: the next read tells whether it is there.
            auto.found_again();
        }
        // Nothing left under the still cursor: the card stays for a moment (a
        // tooltip may be appearing), then goes away.
        if auto.shown.is_some_and(|s| card_gone(now, s.missing_since, auto.menu_key, s.manual)) {
            auto.shown = None;
            if card_mode {
                self.overlay.hide();
            }
        }
        if step != Step::Probe {
            return;
        }

        let mut t = ScanTimings::default();
        let order = self.auto_order(auto.doubt.is_some());
        let found = match self.scanner.locate(&mut self.capturer, &ctx, &order, &mut t) {
            Ok(f) => f.filter(|f| f.text_rect.is_some()),
            Err(e) => {
                tracing::debug!("auto scan: {e}");
                None
            }
        };
        let Some(found) = found else {
            auto.dwell.probed(now, false);
            auto.missed(now);
            return;
        };
        let signature = found.signature();
        // What is there now is not the shown item until its name says so: the
        // next menu may have something that looks like a slot. The slot itself
        // or a tooltip is enough, unless a menu was just closed.
        let closing = auto.menu_key.is_some_and(|k| now.duration_since(k) < Duration::from_secs(1));
        if let Some(shown) = auto.shown.as_mut() {
            let there = found.target == Target::Tooltip || same_slot(shown.area, found.anchor);
            if shown.signature == signature || (there && !closing) {
                shown.missing_since = None;
            } else {
                auto.missed(now);
            }
        }
        if auto.doubt.as_ref().is_some_and(|d| d.signature == signature) {
            // Same doubtful name: keep looking for the tooltip.
            auto.dwell.probed(now, false);
            return;
        }
        auto.dwell.probed(now, true);
        if auto.shown.is_some_and(|s| s.signature == signature) {
            return; // already shown
        }
        let ident = match auto.cache.get(&signature) {
            Some(cached) => cached.clone(),
            None => {
                let ident = self.read_and_identify(&found, &mut t);
                if auto.cache.len() >= AUTO_CACHE {
                    auto.cache.clear();
                }
                auto.cache.insert(signature, ident.clone());
                ident
            }
        };
        // A doubtful icon name is settled by the icons or the tooltip; an
        // unreadable or unknown one by the tooltip. The tooltip has the last
        // word: see `auto_read`.
        let ident = match (auto_read(found.target, ident.as_ref(), &self.policy), ident) {
            (AutoRead::Show, Some(ident)) => ident,
            (AutoRead::Doubt, ident) => {
                let doubt = self.doubt_for(&found, signature, ctx, ident, now);
                match self.icon_decision(&doubt) {
                    (Some(settled), _) => settled,
                    (None, pending) => {
                        self.start_doubt(auto, Doubtful { icons_pending: pending, ..doubt });
                        // Probe again soon: the tooltip shows up in about half a second.
                        auto.dwell.probed(now, false);
                        return;
                    }
                }
            }
            _ => return,
        };
        // The card under the cursor came from a sure name: a tooltip that only
        // hesitates about that same item does not replace it.
        if auto.shown.is_some_and(|s| only_hesitates(&ident, s.item)) {
            return;
        }
        self.show_auto(auto, &ident, &found, signature, &ctx);
        tracing::debug!(
            "auto scan: {:?} → {:.0} % | capture {:.0} ms ×{}, OCR {:.1} ms",
            found.target,
            ident.score * 100.0,
            t.capture.as_secs_f64() * 1000.0,
            t.captures,
            t.ocr.as_secs_f64() * 1000.0
        );
    }

    /// What the automatic scan looks for, in order. While an icon name is
    /// doubtful, the tooltip comes first: the icon name would be found again.
    fn auto_order(&self, doubtful: bool) -> Vec<Target> {
        let a = &self.settings.scan.auto;
        let mut order = Vec::with_capacity(2);
        if a.tooltip && doubtful {
            order.push(Target::Tooltip);
        }
        if a.icon_name {
            order.push(Target::Cell);
        }
        if a.tooltip && !doubtful {
            order.push(Target::Tooltip);
        }
        order
    }

    /// Card for a sure automatic read, unless that item is already shown.
    fn show_auto(&mut self, auto: &mut AutoScan, ident: &Identification, found: &Located, signature: u64, ctx: &ScanContext) {
        // A tooltip that settles a doubtful icon: the item's frame is known.
        let cell = auto.doubt.as_ref().map(|d| d.cell).filter(|c| c.contains(ctx.cursor));
        self.end_doubt(auto);
        // Same item, found another way (tooltip after the icon name): the card
        // does not move.
        if let Some(shown) = auto.shown.as_mut().filter(|s| s.item == ident.item_index) {
            shown.signature = signature;
            shown.missing_since = None;
            return;
        }
        // The item of the open inspect window: its card stays there.
        if auto.inspect.is_some_and(|i| i.item == ident.item_index) {
            return;
        }
        auto.inspect = None;
        let area = cell.unwrap_or_else(|| self.hover_area(found.target, found.anchor, ctx.cursor, ctx.ui_scale, true));
        self.present(ident, found.target, found.anchor, Some(area), ctx, true);
        auto.shown = Some(Shown { signature, area, item: ident.item_index, manual: false, missing_since: None });
    }

    /// A click may have opened an inspect window: if one is there, its card
    /// shows next to it.
    fn look_for_inspect(&mut self, auto: &mut AutoScan, ctx: &ScanContext, now: Instant) {
        let mut t = ScanTimings::default();
        let found = match self.scanner.locate(&mut self.capturer, ctx, &[Target::Inspect], &mut t) {
            Ok(Some(found)) => found,
            Ok(None) => return,
            Err(e) => {
                tracing::debug!("inspect look: {e}");
                return;
            }
        };
        let Some(text) = found.text_rect else { return };
        let signature = found.signature();
        // Same window at the same place: its card is already there.
        if auto.inspect.is_some_and(|i| i.signature == signature && i.title_bar == found.anchor) {
            auto.inspect_looks.done();
            return;
        }
        let Some(ident) = self.read_and_identify(&found, &mut t).filter(|i| i.confidence == Confidence::High) else { return };
        auto.inspect_looks.done();
        self.end_doubt(auto);
        self.present(&ident, Target::Inspect, found.anchor, None, ctx, true);
        // The card under the cursor, if any, was replaced.
        auto.shown = None;
        auto.inspect = Some(InspectShown { title_bar: found.anchor, text, signature, item: ident.item_index, checked: now });
        tracing::debug!(
            "auto inspect: capture {:.0} ms ×{}, OCR {:.1} ms",
            t.capture.as_secs_f64() * 1000.0,
            t.captures,
            t.ocr.as_secs_f64() * 1000.0
        );
    }

    /// The inspect window with a card closed (cross, Escape): its card goes.
    fn check_inspect(&mut self, auto: &mut AutoScan, now: Instant) {
        let Some(shown) = auto.inspect.as_mut() else { return };
        if now.duration_since(shown.checked) < INSPECT_CHECK {
            return;
        }
        shown.checked = now;
        let still_open = self.capturer.capture(shown.text).is_ok_and(|f| ts_scan::text_signature(&f, shown.text) == shown.signature);
        if !still_open {
            auto.inspect = None;
            if self.settings.overlay.display == DisplayMode::Card {
                self.overlay.hide();
            }
        }
    }

    fn doubt_for(&self, found: &Located, signature: u64, ctx: ScanContext, ident: Option<Identification>, now: Instant) -> Doubtful {
        let catalog = self.catalogs.catalog();
        // Without a read name there are no candidates to compare.
        let enabled = self.icons.is_some() && ident.is_some();
        let candidates = match &ident {
            Some(ident) if enabled => icon_candidates(&catalog, ident, found.cells, &self.icon_policy()),
            _ => Vec::new(),
        };
        let sample = found.cells.filter(|_| enabled).and_then(|cells| IconSample::from_frame(&found.frame, found.anchor, cells));
        Doubtful { signature, cell: found.anchor, ctx, ident, candidates, sample, icons_pending: false, since: now }
    }

    /// Compares the captured icon with the candidates' reference icons:
    /// the settled item, and whether some icons are still downloading.
    fn icon_decision(&self, doubt: &Doubtful) -> (Option<Identification>, bool) {
        let (Some(store), Some(sample), Some(ident)) = (self.icons.as_ref(), doubt.sample.as_ref(), doubt.ident.as_ref()) else {
            return (None, false);
        };
        let catalog = self.catalogs.catalog();
        if ts_scan::only_the_number_tells(&catalog, ident) {
            return (None, false);
        }
        let (scores, pending) = compare_icons(store, &catalog, sample, &doubt.candidates);
        let settled = resolve_with_icons(ident, &scores, &self.icon_policy());
        if let Some(s) = &settled {
            let name = catalog.item(s.item_index).map(|it| it.display_name()).unwrap_or_default();
            tracing::info!("auto scan: icon → {name} ({} candidates)", scores.len());
        }
        (settled, pending)
    }

    fn icon_policy(&self) -> IconPolicy {
        let i = &self.settings.scan.icons;
        IconPolicy { min_similarity: i.min_similarity, min_margin: i.min_margin, ..IconPolicy::default() }
    }

    /// Reference icons arrived for a doubtful read: try again.
    fn settle_doubt_with_icons(&mut self, auto: &mut AutoScan, cursor: Point) {
        let Some(store) = self.icons.as_ref() else { return };
        let arrived = store.events().try_iter().count() > 0;
        if !arrived || !auto.doubt.as_ref().is_some_and(|d| d.icons_pending) {
            return;
        }
        let Some(mut doubt) = auto.doubt.take() else { return };
        let (settled, pending) = self.icon_decision(&doubt);
        doubt.icons_pending = pending;
        let Some(ident) = settled else {
            // Nothing left to wait for without the tooltip: no more bar.
            let waiting = pending || self.settings.scan.auto.tooltip;
            auto.doubt = Some(doubt);
            if !waiting {
                self.end_doubt(auto);
            }
            return;
        };
        let ctx = ScanContext { cursor, ..doubt.ctx };
        let area = doubt.cell;
        self.present(&ident, Target::Cell, doubt.cell, Some(area), &ctx, true);
        auto.shown = Some(Shown { signature: doubt.signature, area, item: ident.item_index, manual: false, missing_since: None });
        self.overlay.progress_hide();
    }

    fn start_doubt(&mut self, auto: &mut AutoScan, doubt: Doubtful) {
        let waiting = doubt.icons_pending || self.settings.scan.auto.tooltip;
        if self.settings.scan.auto.progress && waiting {
            let (cell, zoom) = self.stretch().map_or((doubt.cell, 1.0), |s| (s.rect_to_screen(doubt.cell), s.zoom()));
            self.overlay.progress(cell, doubt.ctx.ui_scale * zoom);
        }
        auto.doubt = Some(doubt);
    }

    fn end_doubt(&mut self, auto: &mut AutoScan) {
        if auto.doubt.take().is_some() {
            self.overlay.progress_hide();
        }
    }

    /// Area of the hovered item: its cell, or a disc around the cursor for a
    /// tooltip.
    fn hover_area(&self, target: Target, anchor: Rect, cursor: Point, ui_scale: f32, auto: bool) -> Rect {
        hover_area(&self.settings, target, anchor, cursor, ui_scale, auto)
    }

    fn read_and_identify(&mut self, found: &Located, t: &mut ScanTimings) -> Option<Identification> {
        self.scanner.know(&self.catalogs.catalog());
        let reading = self.scanner.read(found, t).ok()?;
        let ident = self.identify(&reading);
        tracing::info!(
            "auto scan: {:?} \"{}\" → {}",
            reading.target,
            reading.lines.join(" | "),
            ident
                .as_ref()
                .and_then(|i| self.catalogs.catalog().item(i.item_index).map(|it| it.display_name()))
                .unwrap_or_else(|| "unknown".into())
        );
        ident
    }

    /// Shows the prices of the identified item (card or panel) and returns its
    /// name.
    fn present(
        &mut self,
        ident: &Identification,
        target: Target,
        anchor: Rect,
        keep_inside: Option<Rect>,
        ctx: &ScanContext,
        auto: bool,
    ) -> Option<String> {
        let catalog = self.catalogs.catalog();
        let item = catalog.item(ident.item_index)?;
        let rules = self.settings.sell_rules();
        let buyer = buyer(&self.settings, &catalog, self.progress.as_ref(), &self.seen_traders);
        let summary = summarize(item, &catalog, &rules, buyer.as_ref());
        let card = cards::price_card(&PriceInput {
            item,
            summary: &summary,
            ident,
            catalog: &catalog,
            fields: self.settings.effective_fields(),
            rules: &rules,
            ammo: verdict(item, &catalog, buyer.as_ref()),
            ammo_sure: sure_verdict(ident, &catalog, buyer.as_ref(), &self.policy),
            ammo_card: &self.settings.overlay.ammo,
            wanted: &Wanted {
                have: self.remembered.owned.get(&item.id).copied(),
                ..wanted(&item.id, &catalog, &self.settings, self.progress.as_ref())
            },
            labels: self.labels,
            now: ts_core::time::now_unix(),
        });
        let name = item.display_name();
        match self.settings.overlay.display {
            DisplayMode::Card => {
                let o = &self.settings.overlay;
                let side = if target == Target::Inspect { o.inspect_side } else { o.tooltip_side };
                // In auto mode, the card stays while the cursor is on the item.
                let duration = if auto { Duration::from_secs(600) } else { Duration::from_millis(o.duration_ms) };
                let mut req = self.request(anchor, ctx.cursor, ctx.bounds, ctx.ui_scale, duration, side);
                if let Some(r) = keep_inside {
                    req.keep_inside = Some(kept_area(r, ctx.ui_scale));
                    req.hide_on_move = None;
                }
                // An automatic inspect card stays until the window closes.
                if auto && target == Target::Inspect {
                    req.hide_on_move = None;
                }
                self.overlay.show(card, self.on_screen(req));
            }
            DisplayMode::Panel => self.set_panel_content(card),
        }
        Some(name)
    }

    fn request(&self, anchor: Rect, cursor: Point, bounds: Rect, ui_scale: f32, duration: Duration, side: ts_config::Side) -> ShowRequest {
        let o = &self.settings.overlay;
        let hide = o.hide_on_move_px;
        ShowRequest {
            anchor,
            bounds,
            scale: ui_scale * o.scale,
            duration,
            hide_on_move: (hide > 0).then(|| (cursor, (hide as f32 * ui_scale).round() as u32)),
            keep_inside: None,
            side: to_side(side),
            gap: (o.gap_px as f32 * ui_scale).round() as i32,
        }
    }

    fn show_failure(&mut self, failure: &Failure, cursor: Point, bounds: Rect, ui_scale: f32) {
        let anchor = Rect::from_xywh(cursor.x - 4, cursor.y - 4, 8, 8);
        self.show_note(cards::failure_card(failure, self.labels), anchor, cursor, bounds, ui_scale);
    }

    /// Short message next to `anchor`.
    fn show_note(&mut self, card: Card, anchor: Rect, cursor: Point, bounds: Rect, ui_scale: f32) {
        let duration = Duration::from_millis(self.settings.overlay.error_duration_ms);
        if self.settings.overlay.display == DisplayMode::Panel && self.panel.visible {
            if let Some(req) = self.panel_request() {
                self.overlay.panel_flash(card, req, duration);
            }
            return;
        }
        let req = self.request(anchor, cursor, bounds, ui_scale, duration, self.settings.overlay.tooltip_side);
        self.overlay.show(card, self.on_screen(req));
    }

    /// Startup card (or first content of the panel).
    fn show_ready(&mut self) {
        self.refresh_game(Instant::now(), true);
        let card = self.ready_card();
        match self.settings.overlay.display {
            DisplayMode::Card => self.toast(card, READY_DURATION),
            DisplayMode::Panel => self.panel.content = Some(card),
        }
    }

    fn ready_card(&self) -> Card {
        let s = &self.settings.scan;
        let ocr_note = self.ocr_warning.as_ref().map(|w| self.labels.ocr_missing(&w.engine, w.game.native_name()));
        cards::ready_card(&ReadyInput {
            labels: self.labels,
            scan_key: self.labels.key(&s.hover.hotkey),
            quick_key: s.quick.enabled.then(|| self.labels.key(&s.quick.hotkey)),
            auto: s.auto.enabled,
            mode: self.settings.general.game_mode,
            game_language: self.locale,
            status: &self.catalogs.status(),
            warning: ocr_note.as_deref(),
            now: ts_core::time::now_unix(),
            version: update::CURRENT,
            just_updated: self.just_updated,
        })
    }

    /// Game area (or the screen under the cursor) and its UI scale.
    fn screen(&self) -> Option<(Rect, f32)> {
        match &self.game {
            Some(g) if !g.minimized => Some((g.client_rect, g.ui_scale())),
            _ => {
                let cursor = self.cursor().unwrap_or(Point::new(0, 0));
                self.monitor(cursor)
            }
        }
    }

    /// Short notification, at the bottom right of the game (or in the panel).
    fn toast(&mut self, card: Card, duration: Duration) {
        if self.settings.overlay.display == DisplayMode::Panel && self.panel.visible {
            if let Some(req) = self.panel_request() {
                self.overlay.panel_flash(card, req, duration);
            }
            return;
        }
        let Some((bounds, ui_scale)) = self.screen() else { return };
        let scale = ui_scale * self.settings.overlay.scale;
        let margin = (24.0 * scale) as i32;
        let anchor = Rect::new(bounds.right - margin - 1, bounds.bottom - margin, bounds.right - margin, bounds.bottom - margin + 1);
        self.overlay.show(
            card,
            self.on_screen(ShowRequest {
                anchor,
                bounds,
                scale,
                duration,
                hide_on_move: None,
                keep_inside: None,
                side: ts_overlay::Side::Above,
                gap: 0,
            }),
        );
    }

    /// Preview requested from the settings window.
    fn show_preview(&mut self) {
        let card =
            cards::sample_card(self.settings.effective_fields(), &self.settings.sell_rules(), self.labels, self.settings.general.game_mode);
        let Some((bounds, ui_scale)) = self.screen() else { return };
        match self.settings.overlay.display {
            DisplayMode::Card => {
                // Dummy 2×1 item at the center of the game screen.
                let c = bounds.center();
                let (w, h) = ((126.0 * ui_scale) as u32, (63.0 * ui_scale) as u32);
                let anchor = Rect::from_xywh(c.x - w as i32 / 2, c.y - h as i32 / 2, w, h);
                let req = self.request(anchor, c, bounds, ui_scale, PREVIEW_DURATION, self.settings.overlay.tooltip_side);
                self.overlay.show(card, self.on_screen(ShowRequest { hide_on_move: None, ..req }));
            }
            DisplayMode::Panel => {
                self.panel.preview_until = Some(Instant::now() + PREVIEW_DURATION);
                if let Some(req) = self.panel_request() {
                    let card = self.with_panel_hint(card);
                    self.overlay.panel_flash(card, req, PREVIEW_DURATION);
                    self.panel.visible = true;
                }
            }
        }
    }

    fn panel_request(&self) -> Option<PanelRequest> {
        let (bounds, ui_scale) = self.screen()?;
        let o = &self.settings.overlay;
        let (bounds, zoom) = self.stretch().map_or((bounds, 1.0), |s| (s.rect_to_screen(bounds), s.zoom()));
        Some(PanelRequest { bounds, scale: ui_scale * zoom * o.scale, x: o.panel.x, y: o.panel.y, locked: o.panel.locked })
    }

    /// When unlocked, the panel recalls how to move and lock it.
    fn with_panel_hint(&self, mut card: Card) -> Card {
        if !self.settings.overlay.panel.locked {
            let hint = self.labels.panel_hint;
            card.footer = Some(match card.footer.take() {
                Some(f) => format!("{f}\n{hint}"),
                None => hint.to_owned(),
            });
        }
        card
    }

    fn set_panel_content(&mut self, card: Card) {
        self.panel.content = Some(card);
        if self.panel.visible {
            self.show_panel();
        }
    }

    fn show_panel(&mut self) {
        let Some(req) = self.panel_request() else { return };
        let card = self.panel.content.clone().unwrap_or_else(|| self.ready_card());
        self.overlay.panel(self.with_panel_hint(card), req);
        self.panel.visible = true;
    }

    /// The panel is visible only on top of the game in the foreground (or when
    /// unlocked, to place it, or during a preview).
    fn update_panel(&mut self, now: Instant, in_game: bool) {
        let preview = self.panel.preview_until.is_some_and(|t| now < t);
        if !preview {
            self.panel.preview_until = None;
        }
        let game_open = self.game.as_ref().is_some_and(|g| !g.minimized);
        let want = self.settings.overlay.display == DisplayMode::Panel
            && (preview || (game_open && (in_game || !self.settings.overlay.panel.locked)));
        if want && !self.panel.visible {
            self.show_panel();
        } else if !want && self.panel.visible {
            self.overlay.panel_hide();
            self.panel.visible = false;
        }
    }

    /// Puts a price just below the one under the cursor on the clipboard. Nothing
    /// is sent to the game: the player pastes it. Silent when there is no price
    /// there, since the same keys copy text elsewhere in the game.
    fn copy_price(&mut self) {
        let started = Instant::now();
        let Some(cursor) = self.pointer(started, true) else { return };
        let Some(game) = self.game.as_ref().filter(|g| !g.minimized && ts_platform::game::is_foreground(g.hwnd)) else { return };
        let (bounds, ui_scale) = (game.client_rect, game.ui_scale());
        if !bounds.contains(cursor) || cursor_locked(bounds, cursor) {
            return;
        }
        let reach = |v: f32| (v * ui_scale) as i32;
        let area = Rect::new(cursor.x - reach(150.0), cursor.y - reach(30.0), cursor.x + reach(150.0), cursor.y + reach(30.0));
        let frame = match area.intersect(&bounds).map(|r| self.capturer.capture(r)) {
            Some(Ok(f)) => f,
            Some(Err(e)) => return tracing::warn!("price copy: {e}"),
            None => return,
        };
        let Some((read, anchor)) = ts_vision::read_amount(&frame, cursor, ui_scale) else {
            return tracing::info!("price copy: no price under the cursor");
        };
        let copied = undercut(read, self.settings.price_copy.step);
        if let Err(e) = ts_platform::clipboard::set_text(&copied.to_string()) {
            return tracing::warn!("price copy: {e}");
        }
        tracing::info!("price copy: {read} → {copied} ({} ms)", started.elapsed().as_millis());
        self.show_note(cards::copied_card(read, copied, self.labels), anchor, cursor, bounds, ui_scale);
    }

    /// Opens the wiki page of the item under the cursor in the browser.
    fn open_wiki(&mut self) {
        let Some(cursor) = self.pointer(Instant::now(), true) else { return };
        // In raid, without a menu, there is no item to point at.
        if self.game.as_ref().is_some_and(|g| self.game_foreground() && cursor_locked(g.client_rect, cursor)) {
            return;
        }
        let ctx = match self.scan_context(cursor) {
            Ok(c) => c,
            Err(Some((bounds, scale))) => return self.show_failure(&Failure::OutsideGame, cursor, bounds, scale),
            Err(None) => return,
        };
        match self.pointed_item(&ctx) {
            Ok(index) => {
                let catalog = self.catalogs.catalog();
                let Some(item) = catalog.item(index) else { return };
                let url = ts_core::wiki::url(item);
                tracing::info!("wiki: {} → {url}", item.display_name());
                ts_platform::system::open_url(&url);
            }
            Err(failure) => match self.pointed_quest(&ctx) {
                Some(url) => open_quest_page(url, self.wiki_language()),
                None => self.show_failure(&failure, cursor, ctx.bounds, ctx.ui_scale),
            },
        }
    }

    /// The item under the cursor is read wrong: opens a window with the picture
    /// around it and what was read, to send them.
    fn report(&mut self) {
        // One at a time: the player may be writing.
        if self.report_process().is_some() {
            return;
        }
        let Some(cursor) = self.pointer(Instant::now(), true) else { return };
        if self.game.as_ref().is_some_and(|g| self.game_foreground() && cursor_locked(g.client_rect, cursor)) {
            return;
        }
        let ctx = match self.scan_context(cursor) {
            Ok(c) => c,
            Err(Some((bounds, scale))) => return self.show_failure(&Failure::OutsideGame, cursor, bounds, scale),
            Err(None) => return,
        };
        match self.draft_report(&ctx) {
            Ok(child) => {
                ts_platform::system::allow_foreground(child.id());
                self.report = Some(child);
            }
            Err(e) => {
                tracing::warn!("report: {e:#}");
                crate::report_ui::discard_draft(&self.paths);
                self.show_failure(&Failure::Capture, cursor, ctx.bounds, ctx.ui_scale);
            }
        }
    }

    fn draft_report(&mut self, ctx: &ScanContext) -> Result<Child> {
        let started = Instant::now();
        // As it is on the screen, before anything is undone: that is what may
        // be read wrong.
        let on_screen = |r: Rect| self.stretch().map_or(r, |s| s.rect_to_screen(r));
        let window = on_screen(ctx.bounds);
        let cursor = self.stretch().map_or(ctx.cursor, |s| s.point_to_screen(ctx.cursor));
        let zoom = self.stretch().map_or(1.0, |s| s.zoom());
        let around = report_area(cursor, ctx.ui_scale * zoom, window).context("cursor outside the game")?;
        let frame = self.capturer.inner.capture(around)?;
        let (area, png) = small_png(&frame, cursor)?;
        let interface = self.settings.general.ui_language.resolve(ts_platform::system::user_locale());
        let report = Report {
            version: env!("CARGO_PKG_VERSION").into(),
            game_language: self.locale.code().into(),
            interface_language: interface.code().into(),
            game_mode: self.settings.general.game_mode.api_path().into(),
            screen: [window.width(), window.height()],
            game: [ctx.bounds.width(), ctx.bounds.height()],
            cursor: [cursor.x - area.left, cursor.y - area.top],
            reading: self.reading_report(ctx),
            comment: String::new(),
        };
        crate::report_ui::leave_draft(&self.paths, &report, &png)?;
        tracing::info!("report: {}x{}, {} KB, {} ms", area.width(), area.height(), png.len() / 1024, started.elapsed().as_millis());
        Ok(std::process::Command::new(std::env::current_exe()?).arg("--report").spawn()?)
    }

    /// What is read under the cursor, and what becomes of it.
    fn reading_report(&mut self, ctx: &ScanContext) -> String {
        let catalog = self.catalogs.catalog();
        self.scanner.know(&catalog);
        let name = |i: usize| catalog.item(i).map_or_else(|| "?".to_owned(), |it| it.display_name());
        let mut lines = Vec::new();
        match self.scanner.scan(&mut self.capturer, ctx, ScanKind::Hover, &mut ScanTimings::default()) {
            Ok(reading) => {
                lines.push(format!("read: {:?} {:?}, cells {:?}", reading.target, reading.text, reading.cells));
                lines.push(match self.identify(&reading) {
                    Some(id) => format!("matched: {} ({:.0} %), doubt {:?}", name(id.item_index), id.score * 100.0, id.doubt),
                    None => "matched: nothing".into(),
                });
            }
            Err(e) => lines.push(format!("read: {e}")),
        }
        if let Some(shown) = self.auto.as_ref().and_then(|a| a.shown.as_ref()) {
            lines.push(format!("card: {}", name(shown.item)));
        }
        lines.join("\n")
    }

    fn wiki_language(&self) -> Locale {
        let interface = self.settings.general.ui_language.resolve(ts_platform::system::user_locale());
        self.settings.wiki.quest_locale(interface)
    }

    /// Wiki address of the quest under the cursor.
    fn pointed_quest(&mut self, ctx: &ScanContext) -> Option<String> {
        let started = Instant::now();
        let frame = self.capturer.capture(ctx.bounds).map_err(|e| tracing::warn!("wiki: {e}")).ok()?;
        let catalog = self.catalogs.catalog();
        let quests = catalog.needs().quests();
        let read = self.scanner.quest(&frame, ctx, quests).map_err(|e| tracing::warn!("wiki: {e}")).ok()??;
        let (name, url) = match &read {
            QuestRead::Known(i) => (quests[*i].display_name(), ts_core::wiki::quest_url(&quests[*i])?),
            QuestRead::Unknown(name) => {
                // Read on screen, in the language of the game: searched on the
                // wiki of that language if the player reads it.
                let game = self.settings.general.game_language.resolve(ts_platform::system::detect_game_locale());
                let language = if game == self.wiki_language() { game } else { Locale::En };
                (format!("{name:?} (not in the data)"), ts_core::wiki::search_url(name, language.code())?)
            }
        };
        tracing::info!("wiki: quest {name} → {url} ({} ms)", started.elapsed().as_millis());
        Some(url)
    }

    /// Item under the cursor, when there is no doubt: the one of the card on
    /// screen, else a new read.
    fn pointed_item(&mut self, ctx: &ScanContext) -> Result<usize, Failure> {
        let shown = self.auto.as_ref().and_then(|a| a.shown).filter(|s| s.area.contains(ctx.cursor));
        if let Some(shown) = shown {
            return Ok(shown.item);
        }
        if self.catalogs.catalog().is_empty() {
            return Err(Failure::DataLoading);
        }
        let mut t = ScanTimings::default();
        let found = match self.scanner.locate(&mut self.capturer, ctx, ScanKind::Hover.order(), &mut t) {
            Ok(Some(found)) if found.text_rect.is_some() => found,
            Ok(_) | Err(ScanError::NothingFound) => return Err(Failure::NothingFound),
            Err(e) => {
                tracing::warn!("wiki: {e}");
                return Err(Failure::Capture);
            }
        };
        let ident = self.read_and_identify(&found, &mut t);
        match auto_read(found.target, ident.as_ref(), &self.policy) {
            AutoRead::Show => ident.map(|i| i.item_index).ok_or(Failure::Doubtful),
            AutoRead::Doubt => {
                let doubt = self.doubt_for(&found, found.signature(), *ctx, ident, Instant::now());
                self.icon_decision(&doubt).0.map(|i| i.item_index).ok_or(Failure::Doubtful)
            }
            AutoRead::Ignore => Err(Failure::Doubtful),
        }
    }

    /// Shows or hides the prices on the items.
    fn toggle_stash(&mut self, kind: StashKind) {
        // Another view takes the place of the one shown.
        let shown = self.stash.as_ref().map(|v| v.kind);
        self.hide_stash();
        if shown == Some(kind) {
            return;
        }
        let l = self.labels;
        // Without that level the flea fee is unknown, and so is the best sale.
        if kind == StashKind::Keys {
            self.read_key_maps();
        } else if !self.settings.advice_available() {
            let card = Card::message(l.stash_needs_level, Some(l.stash_needs_level_hint.to_owned()), ts_overlay::Tone::Error);
            return self.toast(card, Duration::from_secs(5));
        }
        match StashReader::start(self.locale) {
            Ok(reader) => {
                let ticker = tick(Duration::from_millis(self.settings.stash.refresh_ms));
                self.stash = Some(StashView {
                    kind,
                    reader,
                    ticker,
                    found: false,
                    empty_since: None,
                    items: Vec::new(),
                    catalog: self.catalogs.catalog(),
                });
                self.on_stash_tick();
            }
            Err(e) => tracing::warn!("item prices unavailable: {e}"),
        }
    }

    /// Reads which map each key is for, on a thread of its own: the file is
    /// large, and only this table is kept.
    fn read_key_maps(&mut self) {
        let locale = self.settings.general.ui_language.resolve(ts_platform::system::user_locale());
        let source = (self.settings.data.base_url.clone(), self.settings.general.game_mode, locale);
        if self.key_maps.as_ref().is_some_and(|(of, maps)| *of == source && maps.is_some()) {
            return;
        }
        self.key_maps = Some((source.clone(), None));
        let cache = self.paths.cache_dir.clone();
        let timeout = Duration::from_secs(self.settings.data.request_timeout_secs);
        let done = self.key_answer.0.clone();
        let spawned = std::thread::Builder::new().name("ts-keys".into()).spawn(move || {
            let maps = crate::map::key_maps(&source.0, cache, timeout, source.1, source.2);
            let maps = maps.inspect_err(|e| tracing::warn!("maps of the keys: {e:#}")).ok();
            let _ = done.send((source, maps));
        });
        if let Err(e) = spawned {
            tracing::warn!("maps of the keys: {e}");
        }
    }

    fn on_key_maps(&mut self, (source, maps): KeyAnswer) {
        if self.key_maps.as_ref().is_none_or(|(of, _)| *of != source) {
            return;
        }
        let missing = maps.is_none();
        self.key_maps = Some((source, maps));
        if !missing {
            self.draw_stash();
        } else if self.stash.as_ref().is_some_and(|v| v.kind == StashKind::Keys) {
            self.hide_stash();
            self.toast(Card::message(self.labels.keys_unavailable, None, ts_overlay::Tone::Error), Duration::from_secs(3));
        }
    }

    fn hide_stash(&mut self) {
        if self.stash.take().is_some() {
            self.overlay.tags(Vec::new(), 1.0);
        }
    }

    /// Reads the stash in the menus, not in a raid.
    fn follow_stash(&mut self, in_game: bool) {
        let wanted = self.settings.stash.remember || self.settings.progress.read_traders;
        if !wanted || self.game.is_none() || self.game_watcher.raid().is_some() {
            self.memory = None;
        } else if in_game && self.memory.is_none() {
            match StashReader::start(self.locale) {
                Ok(reader) => {
                    let ticker = tick(Duration::from_millis(self.settings.stash.remember_ms));
                    self.memory = Some(StashMemory { reader, ticker, turn: 0, look: SeenTraders::new() });
                }
                Err(e) => tracing::warn!("stash not remembered: {e}"),
            }
        }
        if self.remembered.unsaved.is_some_and(|t| t.elapsed() > STASH_SAVE) {
            self.remembered.save(&self.paths.cache_dir);
        }
    }

    fn on_memory_tick(&mut self) {
        let Some(mut job) = self.stash_job() else { return };
        // The items are those of the new mode once its data is loaded.
        if job.catalog.mode() != self.remembered.mode {
            return;
        }
        // Prices of another mode, picked by hand: this stash is not theirs.
        if self.game_watcher.mode().is_some_and(|m| m != self.remembered.mode) {
            return;
        }
        let Some(memory) = &mut self.memory else { return };
        let (stash, traders) = (self.settings.stash.remember, self.settings.progress.read_traders);
        if traders && (!stash || traders_turn(memory.turn, &memory.look)) {
            job.task = Task::Traders;
            job.bounds = ts_vision::traders_area(job.bounds, job.ui_scale);
        } else {
            job.task = Task::Remember;
            job.bounds = ts_vision::stash_area(job.bounds, job.ui_scale);
        }
        if memory.reader.ask(job) {
            memory.turn = memory.turn.wrapping_add(1);
        }
    }

    fn on_memory(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stash(look) => {
                let before = self.remembered.inventory.len();
                if self.remembered.inventory.merge(&look) {
                    self.remembered.owned = self.remembered.inventory.owned();
                    self.remembered.unsaved.get_or_insert_with(Instant::now);
                    tracing::debug!("stash: {} items known, {before} before", self.remembered.inventory.len());
                    self.draw_stash();
                }
            }
            Outcome::Traders(look) => {
                let Some(memory) = &mut self.memory else { return };
                // The screen may still be opening.
                if memory.look == look {
                    if !look.is_empty() {
                        self.keep_traders(&look);
                    }
                } else {
                    memory.look = look;
                }
            }
            Outcome::Failed(e) => {
                tracing::warn!("stash not remembered: {e}");
                self.memory = None;
            }
            Outcome::Items { .. } | Outcome::Unchanged => {}
        }
    }

    /// The game showed the levels of the traders.
    fn keep_traders(&mut self, look: &SeenTraders) {
        let mode = self.remembered.mode;
        if let Some(all) = add_traders(&self.seen_traders, look) {
            tracing::info!("levels of {} traders read in the game", look.len());
            let file = traders_file(&self.paths.cache_dir, mode);
            let written = serde_json::to_vec(&all).map_err(std::io::Error::other).and_then(|b| {
                let new = file.with_extension("new");
                std::fs::write(&new, b)?;
                std::fs::rename(&new, &file)
            });
            if let Err(e) = written {
                tracing::warn!("levels of the traders not saved: {e}");
                return;
            }
            self.seen_traders = all;
        }
        // A level set by hand and forgotten would hide the real one. Without the
        // logs, the mode is only a guess: nothing set by hand is removed.
        if self.game_watcher.mode() != Some(mode) {
            return;
        }
        let catalog = self.catalogs.catalog();
        let by_hand = &self.settings.progress.mode(mode).traders;
        let old: Vec<String> = look
            .keys()
            .filter_map(|id| catalog.trader_by_id(id))
            .map(|t| t.normalized_name.clone())
            .filter(|name| by_hand.contains_key(name))
            .collect();
        if !old.is_empty() {
            self.update_settings(|s| s.progress.mode_mut(mode).traders.retain(|name, _| !old.contains(name)));
        }
    }

    /// Job for the whole game window; `None` when its interface is not there.
    fn stash_job(&mut self) -> Option<Job> {
        let cursor = self.pointer(Instant::now(), false)?;
        let game = self.game.as_ref().filter(|g| !g.minimized && ts_platform::game::is_foreground(g.hwnd))?;
        if cursor_locked(game.client_rect, cursor) {
            return None;
        }
        Some(Job {
            task: Task::Labels,
            bounds: game.client_rect,
            ui_scale: game.ui_scale(),
            stretch: self.stretch(),
            cursor,
            catalog: self.catalogs.catalog(),
            icons: self.icons.clone(),
            policy: self.policy,
            icon_policy: self.icon_policy(),
        })
    }

    /// Asks for a new read. The prices go away with the game or its inventory.
    fn on_stash_tick(&mut self) {
        let Some(job) = self.stash_job() else { return self.hide_stash() };
        if let Some(view) = &self.stash {
            view.reader.ask(job);
        }
    }

    fn on_stash_read(&mut self, outcome: Outcome) {
        let Some(view) = self.stash.as_mut() else { return };
        let (items, catalog) = match outcome {
            Outcome::Unchanged | Outcome::Stash(_) | Outcome::Traders(_) => return,
            // Places of another size of the game: the next read is right.
            Outcome::Items { stretch, .. } if stretch != self.capturer.stretch => return,
            Outcome::Items { items, catalog, .. } => (items, catalog),
            Outcome::Failed(e) => {
                tracing::warn!("item prices: {e}");
                return self.hide_stash();
            }
        };
        (view.items, view.catalog) = (items, catalog);
        if view.items.is_empty() {
            if !view.found {
                self.hide_stash();
                self.toast(Card::message(self.labels.stash_empty, None, ts_overlay::Tone::Error), Duration::from_secs(3));
            } else if view.empty_since.get_or_insert_with(Instant::now).elapsed() > STASH_CLOSED {
                // The inventory was closed.
                self.hide_stash();
            } else {
                // Maybe a single image caught between two screens.
                self.overlay.tags(Vec::new(), 1.0);
            }
            return;
        }
        view.empty_since = None;
        if !view.found {
            view.found = true;
            tracing::info!("item prices: {} items", view.items.len());
        }
        self.draw_stash();
    }

    /// Draws the labels of the last read.
    fn draw_stash(&self) {
        let Some(view) = self.stash.as_ref().filter(|v| !v.items.is_empty()) else { return };
        let buyer = buyer(&self.settings, &view.catalog, self.progress.as_ref(), &self.seen_traders);
        let (s, progress) = (&self.settings, self.progress.as_ref());
        let tags = match view.kind {
            StashKind::Prices => stash_tags(&view.items, &view.catalog, s, buyer.as_ref(), progress, self.labels),
            StashKind::Sort => sort_tags(&view.items, &view.catalog, s, buyer.as_ref(), progress, &self.remembered.owned, self.labels),
            StashKind::Keys => {
                let Some((_, Some(maps))) = &self.key_maps else { return };
                key_tags(&view.items, &view.catalog, s, progress, maps)
            }
        };
        let mut scale = self.game.as_ref().map_or(1.0, |g| g.ui_scale()) * self.settings.stash.size;
        let mut tags = tags;
        if let Some(s) = self.stretch() {
            scale *= s.zoom();
            tags.iter_mut().for_each(|t| t.cell = s.rect_to_screen(t.cell));
        }
        self.overlay.tags(tags, scale);
    }

    /// Process of the ammo chart, while it is open.
    fn ammo_process(&mut self) -> Option<u32> {
        let child = self.ammo.as_mut()?;
        if matches!(child.try_wait(), Ok(None)) {
            return Some(child.id());
        }
        self.ammo = None;
        None
    }

    fn report_process(&mut self) -> Option<u32> {
        let child = self.report.as_mut()?;
        if matches!(child.try_wait(), Ok(None)) {
            return Some(child.id());
        }
        self.report = None;
        None
    }

    /// Process of the raid map, while it is open or hidden.
    fn map_process(&mut self) -> Option<u32> {
        let child = self.map.as_mut()?;
        if matches!(child.try_wait(), Ok(None)) {
            return Some(child.id());
        }
        self.map = None;
        self.map_closing = false;
        None
    }

    /// Opens the map when a raid loads, closes it when the raid ends.
    fn follow_raid(&mut self) {
        // A game that closes leaves its raid in the log until it starts again.
        self.map_purge.follow(self.game_watcher.raid().map(|r| r.since.as_str()), &self.settings);
        // A game closed in a raid leaves its log as it was.
        let raid = self.game_watcher.raid().filter(|_| self.game.is_some()).map(|r| r.since.clone());
        let open = self.map_process().is_some();
        match self.map_auto.follow(raid.as_deref(), self.settings.map.auto_open, open) {
            Some(map::Change::Open) => self.open_map(),
            Some(map::Change::Show) => {
                if let Some(window) = self.map_process().and_then(map::window_of) {
                    window.show();
                }
            }
            Some(map::Change::Close) => self.close_map(),
            None if self.map_closing => self.close_map(),
            None => {}
        }
    }

    fn open_map(&mut self) {
        match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--map").spawn()) {
            Ok(child) => self.map = Some(child),
            Err(e) => tracing::warn!("map unavailable: {e}"),
        }
    }

    /// Hidden rather than closed: the squad still sees the player.
    fn toggle_map(&mut self) {
        match self.map_process() {
            // No window yet (key pressed twice): it is left to open.
            Some(pid) => {
                if let Some(window) = map::window_of(pid) {
                    self.toggle_window(window);
                }
            }
            None => match map::other_window(&self.paths) {
                Some(window) => self.toggle_window(window),
                None => {
                    self.map_auto.opened_by_hand();
                    self.open_map();
                }
            },
        }
    }

    fn toggle_window(&self, map: ts_platform::system::QuietWindow) {
        if map.toggle()
            && self.settings.map.alt_tab
            && let Some(game) = &self.game
        {
            map.next_after(game.hwnd);
        }
    }

    /// Asks the map to close. Asked again until it is gone: it may have no
    /// window yet.
    fn close_map(&mut self) {
        let Some(pid) = self.map_process() else { return };
        self.map_closing = true;
        if let Some(window) = map::window_of(pid) {
            window.close();
        }
    }

    fn toggle_ammo(&mut self) {
        if let Some(pid) = self.ammo_process() {
            // No window yet (key pressed twice): it is left to open.
            ts_platform::system::close_windows_of(pid);
            return;
        }
        match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--ammo").spawn()) {
            Ok(child) => {
                ts_platform::system::allow_foreground(child.id());
                self.ammo = Some(child);
            }
            Err(e) => tracing::warn!("ammo chart unavailable: {e}"),
        }
    }

    fn open_settings(&self) {
        let spawned = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--settings").spawn());
        if let Err(e) = spawned {
            tracing::warn!("settings window unavailable ({e}): opening the file");
            open_with("notepad.exe", &self.paths.config_file);
        }
    }

    /// Applies the saved settings, completed by the tracker.
    fn use_settings(&mut self, saved: &Settings) {
        if saved.general.game_dir != self.settings.general.game_dir {
            self.game_logs.forget();
        }
        let (new, old) = (tracker_config(saved), tracker_config(&self.settings));
        // Another character: its last known progress, until the next read.
        let other = (new.mode, &new.token) != (old.mode, &old.token);
        let progress = if other { tracked_progress(saved, &self.paths) } else { self.progress.clone() };
        self.tracker.set(new);
        self.use_progress(saved, progress);
    }

    fn use_progress(&mut self, saved: &Settings, progress: Option<Progress>) {
        let progress_changed = progress != self.progress;
        self.progress = progress;
        self.apply(Arc::new(saved.with_progress(self.progress.as_ref())), progress_changed);
    }

    /// The language of the game was changed while Rublens runs.
    fn follow_game_language(&mut self) {
        let Some(dir) = ts_platform::game_settings::settings_dir() else { return };
        let Some(language) = self.language_watcher.poll(&dir) else { return };
        self.detected_game_locale = Some(language);
        // A language chosen by hand and forgotten makes most names unreadable
        // once the game changes: what the game says wins.
        if self.settings.general.game_language.contradicts(language) {
            tracing::info!("the game is in {language}: its language is followed again");
            self.update_settings(|s| s.general.game_language = LanguageSetting::Auto);
        }
        if language == self.locale {
            return;
        }
        self.data.set_target(self.settings.general.game_mode, language);
        self.read_in(language);
        if let Some(kind) = self.stash.as_ref().map(|v| v.kind) {
            self.hide_stash();
            self.toggle_stash(kind);
        }
    }

    /// Reads the texts of the game in `locale` from now on.
    fn read_in(&mut self, locale: Locale) {
        if locale == self.locale {
            return;
        }
        match ts_scan::open_ocr(locale) {
            Ok(ocr) => {
                tracing::info!("game language: {locale}; OCR: {}", ocr.engine.language());
                self.scanner = Scanner::new(ocr.engine, ScannerConfig::default());
                self.ocr_warning = ocr.warning;
            }
            Err(e) => tracing::warn!("OCR unchanged: {e}"),
        }
        self.locale = locale;
        // Started again on the next tick, in this language.
        self.memory = None;
    }

    /// Applies new settings without restarting.
    fn apply(&mut self, new: Arc<Settings>, progress_changed: bool) {
        let old = std::mem::replace(&mut self.settings, new.clone());
        if *old == *new && !progress_changed {
            return;
        }
        let locale = new.general.game_language.resolve(self.detected_game_locale);
        let mode_changed = new.general.game_mode != old.general.game_mode;
        let locale_changed = locale != self.locale;
        if mode_changed || locale_changed {
            self.data.set_target(new.general.game_mode, locale);
        }
        self.read_in(locale);
        if mode_changed {
            self.remembered.save(&self.paths.cache_dir);
            self.remembered = Remembered::load(&self.paths.cache_dir, new.general.game_mode);
        }
        self.seen_traders = seen_traders(&new, &self.paths);
        if mode_changed || new.stash != old.stash || new.progress.read_traders != old.progress.read_traders {
            // Started again on the next tick, without the look in progress.
            self.memory = None;
        }
        if old.stash.remember && !new.stash.remember {
            Remembered::forget(&self.paths.cache_dir);
            self.remembered = Remembered::load(&self.paths.cache_dir, new.general.game_mode);
        }
        if new.general.ui_language != old.general.ui_language {
            self.labels = labels::for_locale(new.general.ui_language.resolve(ts_platform::system::user_locale()));
        }
        if new.data.refresh_interval_secs != old.data.refresh_interval_secs {
            self.data.set_refresh_interval(Duration::from_secs(new.data.refresh_interval_secs));
        }
        if new.data.base_url != old.data.base_url || new.data.request_timeout_secs != old.data.request_timeout_secs {
            tracing::info!("data source changed: applied at the next start");
        }
        self.hotkeys.rebind(bindings(&new));

        if new.scan.icons.enabled != old.scan.icons.enabled || new.data.icons_url != old.data.icons_url {
            self.icons = icon_store(&new, &self.paths);
        }

        // Prices on the items: started again with the new settings.
        let sale = |s: &Settings| (s.stash, s.fees, s.sell, s.general.ui_language, s.general.game_mode);
        let again = locale_changed || sale(&new) != sale(&old) || new.scan.icons != old.scan.icons;
        if let Some(kind) = self.stash.as_ref().map(|v| v.kind).filter(|_| again) {
            self.hide_stash();
            self.toggle_stash(kind);
        } else {
            // The marks may have changed.
            self.draw_stash();
        }

        // Auto scan.
        let auto_changed = new.scan.auto != old.scan.auto;
        if auto_changed {
            if let Some(mut a) = self.auto.take() {
                self.end_doubt(&mut a);
                if a.shown.is_some() && new.overlay.display == DisplayMode::Card {
                    self.overlay.hide();
                }
            }
            self.auto = new.scan.auto.enabled.then(|| AutoScan::new(&new));
        }

        // Appearance and display.
        if new.overlay.hide_from_captures != old.overlay.hide_from_captures {
            self.overlay.exclude_from_capture(new.overlay.hide_from_captures);
        }
        if style(&new) != style(&old) {
            self.overlay.set_style(style(&new));
        }
        if new.overlay.display != old.overlay.display {
            match new.overlay.display {
                DisplayMode::Card => {
                    self.overlay.panel_hide();
                    self.panel.visible = false;
                }
                DisplayMode::Panel => self.overlay.hide(),
            }
        } else if self.panel.visible && (new.overlay != old.overlay || new.general.ui_language != old.general.ui_language) {
            self.show_panel();
        }
        self.refresh_tray();

        if mode_changed {
            tracing::info!("mode: {}", new.general.game_mode);
            let card = Card::message(
                self.labels.pair(self.labels.mode, self.labels.game_mode(new.general.game_mode)),
                None,
                ts_overlay::Tone::Normal,
            );
            self.toast(card, Duration::from_millis(1500));
        }
        if new.scan.auto.enabled != old.scan.auto.enabled {
            tracing::info!("auto scan: {}", self.labels.on_off(new.scan.auto.enabled));
            let card = Card::message(
                self.labels.pair(self.labels.auto_scan, self.labels.on_off(new.scan.auto.enabled)),
                None,
                ts_overlay::Tone::Normal,
            );
            self.toast(card, Duration::from_millis(1500));
        }
    }

    /// Reloads `config.toml` if it changed (by hand or from the settings).
    fn poll_config_file(&mut self) {
        let m = mtime(&self.paths.config_file);
        if m.is_some() && m != self.config_mtime {
            self.config_mtime = m;
            match self.store.reload() {
                Ok(_) => tracing::info!("configuration reloaded"),
                Err(e) => tracing::warn!("configuration reload failed: {e}"),
            }
        }
    }

    fn refresh_tray(&mut self) {
        self.tray_refreshed = Instant::now();
        let l = self.labels;
        let s = &self.settings;
        let mode = s.general.game_mode;
        let status = self.catalogs.status();
        let tooltip = format!("Rublens · {} · {}", l.game_mode(mode), cards::data_line(l, &status, ts_core::time::now_unix()));
        let item = |id: u32, label: &str, checked: bool| TrayEntry::Item { id, label: label.to_owned(), checked, enabled: true };
        let panel = s.overlay.display == DisplayMode::Panel;
        let mut entries = Vec::new();
        if let Some(m) = &self.update_available {
            entries.push(TrayEntry::Item {
                id: menu::INSTALL_UPDATE,
                label: format!("{} v{}", l.menu_install_update, m.version),
                checked: false,
                enabled: !self.installing,
            });
            entries.push(TrayEntry::Separator);
        }
        entries.extend([
            item(menu::PVP, l.game_mode(GameMode::Regular), mode == GameMode::Regular),
            item(menu::PVE, l.game_mode(GameMode::Pve), mode == GameMode::Pve),
            item(menu::SEASON, l.game_mode(GameMode::Season), mode == GameMode::Season),
            TrayEntry::Separator,
            item(menu::AUTO, l.menu_auto, s.scan.auto.enabled),
            item(menu::PANEL, l.menu_panel, panel),
            TrayEntry::Item {
                id: menu::MOVE_PANEL,
                label: l.menu_move_panel.to_owned(),
                checked: panel && !s.overlay.panel.locked,
                enabled: panel,
            },
            TrayEntry::Separator,
            item(menu::AMMO, l.menu_ammo, false),
            item(menu::MAP, l.menu_map, false),
            item(menu::SETTINGS, l.menu_settings, false),
            item(menu::REFRESH, l.menu_refresh, false),
            item(menu::CHECK_UPDATE, l.menu_check_update, false),
            item(menu::LOGS, l.menu_logs, false),
            TrayEntry::Separator,
            item(menu::QUIT, l.menu_quit, false),
        ]);
        let tooltip = match &self.update_available {
            Some(m) => format!("{tooltip} · {} v{}", l.update_available, m.version),
            None => tooltip,
        };
        self.overlay.set_tray(TrayMenu { tooltip, entries });
    }
}

/// Are updates downloaded, then installed at the next start, without a click?
fn updates_itself(s: &Settings) -> bool {
    s.update.check && s.update.auto_install && update::is_installed_copy()
}

/// Shortcuts, registered only when useful (game in the foreground by default)
/// so that F4 is not taken away from other applications.
struct Hotkeys {
    bindings: Vec<(Action, Hotkey)>,
    listener: Option<HotkeyListener<Action>>,
}

impl Hotkeys {
    fn new(bindings: Vec<(Action, Hotkey)>) -> Self {
        Hotkeys { bindings, listener: None }
    }

    fn set_active(&mut self, active: bool) {
        match (active, self.listener.is_some()) {
            (true, false) => {
                // The game and the other applications keep their Ctrl+C.
                let (shared, own) = self.bindings.iter().cloned().partition(|(a, _)| *a == Action::CopyPrice);
                match HotkeyListener::start(own, shared) {
                    Ok((listener, _)) => self.listener = Some(listener),
                    Err(e) => tracing::warn!("shortcuts unavailable: {e}"),
                }
            }
            (false, true) => {
                if let Some(l) = self.listener.take() {
                    l.stop();
                }
            }
            _ => {}
        }
    }

    fn rebind(&mut self, bindings: Vec<(Action, Hotkey)>) {
        if bindings != self.bindings {
            let active = self.listener.is_some();
            self.set_active(false);
            self.bindings = bindings;
            self.set_active(active);
        }
    }

    fn reset(&mut self) {
        self.listener = None;
    }

    fn receiver(&self) -> Receiver<HotkeyEvent<Action>> {
        self.listener.as_ref().map(|l| l.events().clone()).unwrap_or_else(never)
    }
}

fn bindings(s: &Settings) -> Vec<(Action, Hotkey)> {
    let scan = &s.scan;
    let mut b = Vec::new();
    if scan.hover.enabled {
        b.push((Action::Scan(ScanKind::Hover), scan.hover.hotkey));
    }
    if scan.quick.enabled {
        b.push((Action::Scan(ScanKind::Quick), scan.quick.hotkey));
    }
    if scan.inspect.enabled {
        b.push((Action::Scan(ScanKind::Inspect), scan.inspect.hotkey));
    }
    // scan.icon: phase 2 (icon recognition), not bound yet.
    if let Some(h) = scan.toggle_game_mode {
        b.push((Action::ToggleMode, h));
    }
    if let Some(h) = scan.auto.toggle {
        b.push((Action::ToggleAuto, h));
    }
    if let Some(h) = s.ammo.toggle {
        b.push((Action::ToggleAmmo, h));
    }
    if let Some(h) = s.map.toggle {
        b.push((Action::ToggleMap, h));
    }
    let stash = [(StashKind::Prices, s.stash.toggle), (StashKind::Sort, s.stash.sort), (StashKind::Keys, s.stash.keys)];
    b.extend(stash.into_iter().filter_map(|(kind, h)| Some((Action::ToggleStash(kind), h?))));
    if let Some(h) = s.price_copy.hotkey {
        b.push((Action::CopyPrice, h));
    }
    if let Some(h) = s.wiki.hotkey {
        b.push((Action::OpenWiki, h));
    }
    if let Some(h) = s.report.hotkey {
        b.push((Action::Report, h));
    }
    b
}

/// Part of the screen that goes with a report: the item under the cursor and
/// its tooltip, never the whole screen.
fn report_area(cursor: Point, ui_scale: f32, window: Rect) -> Option<Rect> {
    ts_scan::RelRect::new(-420, -240, 1080, 480).around(cursor, ui_scale).intersect(&window)
}

/// The picture as a PNG the service takes: cut around the cursor when it is too
/// heavy.
fn small_png(frame: &ts_capture::Frame, cursor: Point) -> Result<(Rect, Vec<u8>)> {
    let mut area = frame.rect();
    loop {
        if area.width().max(area.height()) <= ts_data::report::MAX_SIDE {
            let png = frame.crop(area).context("empty picture")?.to_png()?;
            if png.len() <= ts_data::report::MAX_PICTURE {
                return Ok((area, png));
            }
        }
        let closer = |edge: i32, at: i32| at + (edge - at) * 3 / 4;
        area =
            Rect::new(closer(area.left, cursor.x), closer(area.top, cursor.y), closer(area.right, cursor.x), closer(area.bottom, cursor.y));
    }
}

/// What the automatic scan does with a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoRead {
    /// Sure, or as good as it gets: the card shows.
    Show,
    /// An icon name that is doubtful, unreadable or unknown: settle it with
    /// the icons or wait for the tooltip, with the loading bar.
    Doubt,
    /// Nothing to show.
    Ignore,
}

fn auto_read(target: Target, ident: Option<&Identification>, policy: &MatchPolicy) -> AutoRead {
    match ident {
        Some(i) if i.confidence == Confidence::High => AutoRead::Show,
        // Nothing better than the tooltip will come: an item with a near twin
        // shows, marked as uncertain with the other names.
        Some(i) if target == Target::Tooltip && i.score >= policy.confident_score => AutoRead::Show,
        _ if target == Target::Cell => AutoRead::Doubt,
        _ => AutoRead::Ignore,
    }
}

/// Is `ident` a doubtful read that has `shown` among its other candidates?
fn only_hesitates(ident: &Identification, shown: usize) -> bool {
    ident.confidence == Confidence::Low && ident.alternatives.iter().any(|m| m.item_index == shown)
}

/// Size the game draws at: the one of its settings until the screen has shown it.
#[derive(Debug, Default)]
struct DrawnSize {
    /// Window of the game on the screen, and the size in its settings.
    window: Option<Rect>,
    said: Option<(u32, u32)>,
    stretch: Option<Stretch>,
    /// Seen on the screen for this window.
    known: bool,
    /// A look that says otherwise, and where the cursor was.
    other: Option<(Option<Stretch>, Point)>,
    looked: Option<Instant>,
}

impl DrawnSize {
    fn follow(&mut self, window: Option<Rect>, said: Option<(u32, u32)>) -> Option<Stretch> {
        // Minimized or closed: nothing changes until it is back.
        if window.is_some() && (window, said) != (self.window, self.said) {
            let stretch = window.zip(said).and_then(|(window, size)| Stretch::new(window, size));
            *self = DrawnSize { window, said, stretch, ..DrawnSize::default() };
        }
        self.stretch.filter(|_| window.is_some())
    }

    /// Is it time for a look? Often until the size is known, then now and then,
    /// since it can change without a trace.
    fn is_time(&mut self, now: Instant) -> bool {
        let wait = if self.known && self.other.is_none() { Duration::from_secs(10) } else { Duration::from_millis(300) };
        let due = self.looked.is_none_or(|t| now.duration_since(t) >= wait);
        if due {
            self.looked = Some(now);
        }
        due
    }

    /// What a look at the screen around `at` shows; `true` when the size changes.
    /// The first look is right. Later, two of them must agree, at two places:
    /// another program may be over the game.
    fn saw(&mut self, seen: Option<Stretch>, at: Point) -> bool {
        if seen == self.stretch {
            (self.known, self.other) = (true, None);
            return false;
        }
        let elsewhere = |from: Point| (from.x - at.x).abs() > 500 || (from.y - at.y).abs() > 350;
        match self.other {
            _ if !self.known => {}
            Some((other, from)) if other == seen => {
                if !elsewhere(from) {
                    return false;
                }
            }
            _ => {
                self.other = Some((seen, at));
                return false;
            }
        }
        (self.stretch, self.known, self.other) = (seen, true, None);
        true
    }
}

/// A request in pixels of the game, in those of the screen.
fn to_screen(req: ShowRequest, s: Stretch) -> ShowRequest {
    let long = |v: f32| (v * s.zoom()).round();
    ShowRequest {
        anchor: s.rect_to_screen(req.anchor),
        bounds: s.rect_to_screen(req.bounds),
        scale: req.scale * s.zoom(),
        hide_on_move: req.hide_on_move.map(|(from, distance)| (s.point_to_screen(from), long(distance as f32) as u32)),
        keep_inside: req.keep_inside.map(|r| s.rect_to_screen(r)),
        gap: long(req.gap as f32) as i32,
        ..req
    }
}

/// Area the cursor must stay in for the card of the item it points at: the
/// item's frame, or a square around the cursor when only a tooltip was read.
/// The automatic card must go as soon as the cursor reaches the next item, so
/// its square is tight; a requested card may stay longer.
fn hover_area(s: &Settings, target: Target, anchor: Rect, cursor: Point, ui_scale: f32, auto: bool) -> Rect {
    match target {
        Target::Cell => anchor,
        Target::Tooltip | Target::Inspect => {
            let px = if auto { s.scan.auto.leave_px } else { s.overlay.hide_on_move_px.max(40) };
            let r = (px as f32 * ui_scale) as i32;
            Rect::new(cursor.x - r, cursor.y - r, cursor.x + r, cursor.y + r)
        }
    }
}

/// `area` with the margin the display leaves around it before it hides the card.
fn kept_area(area: Rect, ui_scale: f32) -> Rect {
    inflate(area, (4.0 * ui_scale) as i32)
}

/// Reference icons, when icon comparison is on.
fn icon_store(s: &Settings, paths: &AppPaths) -> Option<Arc<IconStore>> {
    s.scan.icons.enabled.then(|| {
        let config = IconConfig {
            base_url: s.data.icons_url.clone(),
            dir: paths.cache_dir.join("icons"),
            user_agent: ts_data::default_user_agent(),
            timeout: Duration::from_secs(s.data.request_timeout_secs),
        };
        Arc::new(IconStore::start(&config, |bytes| ts_platform::image::decode(bytes).ok()))
    })
}

fn tracker_config(s: &Settings) -> TrackerConfig {
    let mode = s.general.game_mode;
    let token = |m| s.progress.mode(m).token.token_for(m).map(str::to_owned);
    TrackerConfig {
        mode,
        token: token(mode),
        others: GameMode::ALL.into_iter().filter(|&m| m != mode).filter_map(|m| Some((m, token(m)?))).collect(),
        base_url: s.progress.tracker_url.clone(),
        interval: Duration::from_secs(s.progress.refresh_interval_secs),
        timeout: Duration::from_secs(s.data.request_timeout_secs),
        send: s.progress.send_objectives,
    }
}

/// Last progress read from the tracker in the current mode, with what was
/// ticked on the map since.
pub fn tracked_progress(s: &Settings, paths: &AppPaths) -> Option<Progress> {
    let mode = s.general.game_mode;
    let steps = ts_data::steps::unsettled(&paths.cache_dir, mode);
    let mut progress = TrackerState::load(&paths.cache_dir, mode, s.progress.mode(mode).token.token_for(mode)).progress;
    if let Some(p) = &mut progress {
        p.objectives.correct(&steps);
    }
    progress
}

/// File of what the stash of a mode holds.
pub fn stash_file(paths: &AppPaths, mode: GameMode) -> PathBuf {
    Remembered::file(&paths.cache_dir, mode)
}

/// How many of each item the stash holds, as far as it was seen.
pub fn stash_owned(paths: &AppPaths, mode: GameMode) -> HashMap<String, Owned> {
    Remembered::load(&paths.cache_dir, mode).owned
}

/// What the player can buy, for the verdict on the rounds.
pub fn buyer(s: &Settings, catalog: &Catalog, progress: Option<&Progress>, seen: &SeenTraders) -> Option<Buyer> {
    Buyer::new(catalog, progress, seen, s.progress.mode(s.general.game_mode).manual())
}

pub fn verdict<'a>(item: &'a Item, catalog: &'a Catalog, buyer: Option<&Buyer>) -> Option<AmmoAdvice<'a>> {
    ts_core::ammo::judge(item, catalog, buyer?)
}

/// Does the verdict on a round hold in spite of a doubtful read? Yes when the
/// round is sure, or when a good read hesitates between rounds that all get the
/// same verdict ("LPS" or "PS", neither on sale).
fn sure_verdict(ident: &Identification, catalog: &Catalog, buyer: Option<&Buyer>, policy: &MatchPolicy) -> bool {
    if ident.sure_round(catalog) {
        return true;
    }
    let of = |index: usize| catalog.item(index).and_then(|i| verdict(i, catalog, buyer)).map(|a| a.verdict);
    let first = of(ident.item_index);
    first.is_some()
        && ident.score >= policy.confident_score
        && !ident.alternatives.is_empty()
        && ident.alternatives.iter().all(|m| of(m.item_index) == first)
}

/// What an item is still needed for, as the settings ask.
pub fn wanted(item: &str, catalog: &Catalog, s: &Settings, progress: Option<&Progress>) -> Wanted {
    let manual = &s.progress.mode(s.general.game_mode).quests;
    Wanted {
        hideout: catalog.needs().for_hideout(item, s.character().needs.hideout, progress),
        quests: catalog.needs().for_quests(item, s.character().needs.quests, progress, manual),
        fir: s.needs.found_in_raid,
        known: {
            let follows = |mode| progress.is_some() && mode == ts_core::NeedMode::Tracker;
            (follows(s.character().needs.hideout), follows(s.character().needs.quests))
        },
        lines: usize::from(s.needs.lines),
        band: s.needs.band,
        have: None,
    }
}

fn data_config(s: &Settings, paths: &AppPaths, locale: Locale) -> DataConfig {
    DataConfig {
        mode: s.general.game_mode,
        locale,
        base_url: s.data.base_url.clone(),
        refresh_interval: Duration::from_secs(s.data.refresh_interval_secs),
        request_timeout: Duration::from_secs(s.data.request_timeout_secs),
        cache_dir: paths.cache_dir.clone(),
        user_agent: ts_data::default_user_agent(),
    }
}

pub fn style(s: &Settings) -> Style {
    let o = &s.overlay;
    Style {
        font_family: o.font_family.clone(),
        background_opacity: o.opacity,
        density: match o.density {
            ts_config::Density::Comfortable => ts_overlay::Density::Comfortable,
            ts_config::Density::Compact => ts_overlay::Density::Compact,
        },
        ..Style::default()
    }
}

pub fn to_side(s: ts_config::Side) -> ts_overlay::Side {
    match s {
        ts_config::Side::Above => ts_overlay::Side::Above,
        ts_config::Side::Below => ts_overlay::Side::Below,
        ts_config::Side::Left => ts_overlay::Side::Left,
        ts_config::Side::Right => ts_overlay::Side::Right,
        ts_config::Side::Beside => ts_overlay::Side::Beside,
    }
}

fn inflate(r: Rect, by: i32) -> Rect {
    Rect::new(r.left - by, r.top - by, r.right + by, r.bottom + by)
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn open_with(program: &str, path: &Path) {
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        tracing::warn!("cannot open {}: {e}", path.display());
    }
}

/// Diagnostic without display: configuration, game, data, OCR.
pub fn check(paths: &AppPaths) -> Result<()> {
    let (store, warnings) = ConfigStore::open(&paths.config_file).context("reading the configuration")?;
    let settings = store.get();
    println!("Configuration: {}", paths.config_file.display());
    for w in &warnings {
        println!("  ⚠ {w}");
    }
    let gs = ts_platform::game_settings::read();
    println!("Game: language {:?}, display {:?}, resolution {:?}", gs.language.map(|l| l.code()), gs.fullscreen_mode, gs.resolution);
    match find_game_window() {
        Some(g) => println!("  window: {}x{}, UI scale {:.3}", g.client_rect.width(), g.client_rect.height(), g.ui_scale()),
        None => println!("  window: game not running"),
    }
    let locale = settings.general.game_language.resolve(gs.language.or_else(ts_platform::system::user_locale));
    println!("Selected language: {locale}; mode: {}", settings.general.game_mode);
    println!("Windows OCR installed for: {:?}", WinOcr::available_languages());
    let ocr = ts_scan::open_ocr(locale).context("no Windows OCR engine available")?;
    println!("  selected engine: {}", ocr.engine.language());
    if let Some(w) = &ocr.warning {
        println!("  ⚠ {w}");
    }
    let data = DataService::start(data_config(&settings, paths, locale));
    let status = data.store().status();
    println!("Local data: {} items ({:?})", status.items, status.origin);
    let s = &settings.scan;
    let opt = |h: Option<Hotkey>| h.map_or_else(|| "none".into(), |h| h.to_string());
    println!(
        "Shortcuts: scan {}; quick read {}; inspect {}; game mode {}; auto scan {}; ammo chart {}; raid map {}; item prices {}; price copy {}; wiki {}; report {}; only in game: {}",
        s.hover.hotkey,
        if s.quick.enabled { s.quick.hotkey.to_string() } else { "disabled".into() },
        s.inspect.hotkey,
        opt(s.toggle_game_mode),
        opt(s.auto.toggle),
        opt(settings.ammo.toggle),
        opt(settings.map.toggle),
        opt(settings.stash.toggle),
        opt(settings.price_copy.hotkey),
        opt(settings.wiki.hotkey),
        opt(settings.report.hotkey),
        s.hotkeys_only_in_game
    );
    println!("Auto scan: {}; display: {:?}", if s.auto.enabled { "enabled" } else { "disabled" }, settings.overlay.display);
    Ok(())
}

/// Labels of the items read on screen.
fn stash_tags(
    items: &[StashItem],
    catalog: &Catalog,
    s: &Settings,
    buyer: Option<&Buyer>,
    progress: Option<&Progress>,
    labels: &Labels,
) -> Vec<ts_overlay::Tag> {
    let rules = s.sell_rules();
    let icons = |i: usize| catalog.item(i).map(|it| wanted(&it.id, catalog, s, progress).icons()).unwrap_or_default();
    let price = |i: usize| catalog.item(i).map(|it| summarize(it, catalog, &rules, buyer));
    let ammo = &s.overlay.ammo;
    let marked = s.overlay.fields.ammo_keep && ammo.labels;
    let judged = |i: usize| -> Option<AmmoVerdict> { Some(verdict(catalog.item(i)?, catalog, buyer)?.verdict) };
    items
        .iter()
        .filter_map(|i| {
            // Marked only if all the items it may be get the same verdict.
            let mark = judged(i.item).filter(|v| i.twins.iter().all(|&t| judged(t) == Some(*v)));
            let mark = mark.filter(|&v| marked && cards::band(ammo, v).show).and_then(cards::mark);
            let twins: Vec<_> = i.twins.iter().filter_map(|&t| price(t)).collect();
            // Same caution as for the marks: only what all its twins share.
            let mut needed = if s.needs.labels { icons(i.item) } else { Vec::new() };
            needed.retain(|n| i.twins.iter().all(|&t| icons(t).contains(n)));
            Some(cards::price_tag(i.cell, &price(i.item)?, &twins, mark, needed, labels))
        })
        .collect()
}

/// "What to sell" view: a frame on every item, and the price of what goes.
fn sort_tags(
    items: &[StashItem],
    catalog: &Catalog,
    s: &Settings,
    buyer: Option<&Buyer>,
    progress: Option<&Progress>,
    owned: &HashMap<String, Owned>,
    labels: &Labels,
) -> Vec<ts_overlay::Tag> {
    let sorted = |i: usize| {
        let item = catalog.item(i)?;
        let w = Wanted { have: owned.get(&item.id).copied(), ..wanted(&item.id, catalog, s, progress) };
        let round = verdict(item, catalog, buyer).map(|v| v.verdict);
        Some((cards::sort(item, &w, round, s.stash.sell_mods), w.progress()))
    };
    let prices = stash_tags(items, catalog, s, buyer, progress, labels);
    // The labels leave out the items without data: matched by their place.
    let price = |cell| prices.iter().find(|t: &&ts_overlay::Tag| t.cell == cell).cloned();
    items
        .iter()
        .filter_map(|i| {
            let (outline, left) = sorted(i.item)?;
            // It may be another item: nothing is said unless they agree.
            let sure = i.twins.iter().all(|&t| sorted(t).is_some_and(|(o, _)| o == outline));
            sure.then(|| Some(cards::sort_tag(price(i.cell)?, outline, left)))?
        })
        .collect()
}

/// Keys view: the map of each key, those of the map shown last standing out.
fn key_tags(
    items: &[StashItem],
    catalog: &Catalog,
    s: &Settings,
    progress: Option<&Progress>,
    maps: &ts_map::KeyMaps,
) -> Vec<ts_overlay::Tag> {
    let next = ts_map::meta::by_key(&s.map.shown).map(|m| m.key.as_str());
    items
        .iter()
        .filter_map(|i| {
            let item = catalog.item(i.item).filter(|it| it.flags.contains(ts_core::ItemFlags::KEYS))?;
            // Two keys with the same short name: which one is not known.
            let of = if i.twins.is_empty() { maps.maps(&item.id) } else { &[] };
            let names: Vec<&str> = of.iter().map(|m| maps.name(m)).collect();
            let here = next.map(|n| of.iter().any(|m| m == n));
            let quest = i.twins.is_empty() && !wanted(&item.id, catalog, s, progress).quests.is_empty();
            Some(cards::key_tag(i.cell, &names, here, quest))
        })
        .collect()
}

/// A capture already taken.
struct Still(ts_capture::Frame);
impl ts_capture::ScreenCapturer for Still {
    fn name(&self) -> &'static str {
        "image"
    }
    fn capture(&mut self, region: Rect) -> Result<ts_capture::Frame, ts_capture::CaptureError> {
        self.0.crop(region).ok_or(ts_capture::CaptureError::OutsideScreen(region))
    }
}

/// Off-screen preview of the prices on a full-screen capture of the game, with
/// the local data.
pub fn stash_preview(paths: &AppPaths, png: &Path, out: &Path, drawn_at: Option<(u32, u32)>) -> Result<()> {
    let settings = documentation_settings(paths)?;
    let labels = labels::for_locale(Locale::En);
    let catalog = fresh_catalog(&settings, paths, Locale::En);
    let (frame, _) = game_image(png, drawn_at)?;
    let ui_scale = ui_scale_for(frame.width, frame.height);
    let job = Job {
        task: Task::Labels,
        bounds: frame.rect(),
        ui_scale,
        stretch: None,
        cursor: Point::new(-1000, -1000),
        catalog,
        icons: icon_store(&settings, paths),
        policy: MatchPolicy::default(),
        icon_policy: IconPolicy::default(),
    };
    let mut engine = Engine::new(Still(frame.clone()), ts_scan::open_ocr(Locale::En)?.engine);
    let started = Instant::now();
    let mut items = Vec::new();
    loop {
        let read = Instant::now();
        if let Outcome::Items { items: found, .. } = engine.run(&job) {
            items = found;
        }
        println!(
            "{} items, {} uncertain, {} ms",
            items.len(),
            items.iter().filter(|i| !i.twins.is_empty()).count(),
            read.elapsed().as_millis()
        );
        if !engine.pending() || started.elapsed() > Duration::from_secs(20) {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // What it costs while the prices stay on screen.
    for (what, wait) in [("look", 0), ("full read, names known", 1600)] {
        std::thread::sleep(Duration::from_millis(wait));
        let read = Instant::now();
        engine.run(&job);
        println!("{what}: {} ms", read.elapsed().as_millis());
    }
    for i in &items {
        println!(
            "  {:?}{}",
            job.catalog.item(i.item).map(|it| it.display_name()).unwrap_or_default(),
            if !i.twins.is_empty() { " ?" } else { "" }
        );
    }
    // The three views: OUT.png, OUT-sort.png, OUT-keys.png.
    let buyer = buyer(&settings, &job.catalog, None, &seen_traders(&settings, paths));
    let timeout = Duration::from_secs(settings.data.request_timeout_secs);
    let maps = crate::map::key_maps(&settings.data.base_url, paths.cache_dir.clone(), timeout, settings.general.game_mode, Locale::En)?;
    let mut chosen = settings.clone();
    chosen.map.shown = "customs".into();
    let views = [
        ("", stash_tags(&items, &job.catalog, &settings, buyer.as_ref(), None, labels)),
        ("-sort", sort_tags(&items, &job.catalog, &settings, buyer.as_ref(), None, &HashMap::new(), labels)),
        ("-keys", key_tags(&items, &job.catalog, &chosen, None, &maps)),
    ];
    let name = out.file_stem().unwrap_or_default().to_string_lossy();
    for (view, tags) in views {
        let mut image = frame.clone();
        if let Some(area) = ts_overlay::tags_area(&tags) {
            let (w, h, bgra) = ts_overlay::render_tags(&tags, &style(&settings), ui_scale * settings.stash.size)?;
            draw_over(&mut image, Point::new(area.left, area.top), (w, h), &bgra);
        }
        image.save_png(&out.with_file_name(format!("{name}{view}.png")))?;
    }
    Ok(())
}

/// The image the game drew on a full-screen capture, at the size `drawn_at` if
/// it was stretched to the screen.
fn game_image(file: &Path, drawn_at: Option<(u32, u32)>) -> Result<(ts_capture::Frame, Option<Stretch>)> {
    let screen = ts_capture::Frame::load_png(file, Point::new(0, 0))?;
    let Some(stretch) = drawn_at.and_then(|size| Stretch::new(screen.rect(), size)) else { return Ok((screen, None)) };
    let started = Instant::now();
    let frame = stretch.restore(&screen);
    println!("restored in {} ms", started.elapsed().as_millis());
    Ok((frame, Some(stretch)))
}

/// Reads the levels of the traders on a full-screen capture.
pub fn traders_preview(paths: &AppPaths, language: &str, file: &Path, drawn_at: Option<(u32, u32)>) -> Result<()> {
    let locale: Locale = language.parse().map_err(|_| anyhow::anyhow!("unknown language: {language}"))?;
    let catalog = fresh_catalog(&documentation_settings(paths)?, paths, locale);
    let (frame, _) = game_image(file, drawn_at)?;
    let ui_scale = ui_scale_for(frame.width, frame.height);
    let job = Job {
        task: Task::Traders,
        bounds: ts_vision::traders_area(frame.rect(), ui_scale),
        ui_scale,
        stretch: None,
        cursor: Point::new(-1000, -1000),
        catalog: Arc::clone(&catalog),
        icons: None,
        policy: MatchPolicy::default(),
        icon_policy: IconPolicy::default(),
    };
    let mut engine = Engine::new(Still(frame), ts_scan::open_ocr(locale)?.engine);
    let started = Instant::now();
    let Outcome::Traders(levels) = engine.run(&job) else { anyhow::bail!("capture not read") };
    anyhow::ensure!(!levels.is_empty(), "no trader on this capture");
    println!("{} traders in {} ms", levels.len(), started.elapsed().as_millis());
    for (id, level) in &levels {
        println!("{}: {level}", catalog.trader_by_id(id).map_or(id.as_str(), |t| t.display_name()));
    }
    Ok(())
}

/// Remembers the stash from full-screen captures, as when scrolling.
pub fn inventory_preview(paths: &AppPaths, language: &str, folder: &Path) -> Result<()> {
    let locale: Locale = language.parse().map_err(|_| anyhow::anyhow!("unknown language: {language}"))?;
    let settings = documentation_settings(paths)?;
    let catalog = fresh_catalog(&settings, paths, locale);
    anyhow::ensure!(catalog.locale() == locale, "no item names in {language}");
    let icons = icon_store(&settings, paths);
    let mut files: Vec<PathBuf> =
        std::fs::read_dir(folder)?.filter_map(|f| Some(f.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    files.sort();
    let mut inventory = Inventory::default();
    for file in files {
        let frame = ts_capture::Frame::load_png(&file, Point::new(0, 0))?;
        let ui_scale = ui_scale_for(frame.width, frame.height);
        let job = Job {
            task: Task::Remember,
            bounds: ts_vision::stash_area(frame.rect(), ui_scale),
            ui_scale,
            stretch: None,
            cursor: Point::new(-1000, -1000),
            catalog: Arc::clone(&catalog),
            icons: icons.clone(),
            policy: MatchPolicy::default(),
            icon_policy: IconPolicy::default(),
        };
        let mut engine = Engine::new(Still(frame), ts_scan::open_ocr(locale)?.engine);
        let started = Instant::now();
        loop {
            let read = Instant::now();
            if let Outcome::Stash(look) = engine.run(&job) {
                let read_ms = read.elapsed().as_millis();
                inventory.merge(&look);
                let known = look.items.iter().filter(|(_, s)| s.item.is_some()).count();
                println!(
                    "{}: {known}/{} items read, {} empty cells, {read_ms} ms; {} in all",
                    file.display(),
                    look.items.len(),
                    look.empty.len(),
                    inventory.len()
                );
                for ((row, col), s) in look.items.iter().filter(|(_, s)| s.item.is_none()) {
                    println!("   not read: row {row}, column {col}, {}x{}", s.cells.0, s.cells.1);
                }
            }
            if !engine.pending() || started.elapsed() > Duration::from_secs(8) {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    let mut owned: Vec<_> = inventory.owned().into_iter().collect();
    owned.sort_by_key(|(id, _)| catalog.item_by_id(id).map(|i| i.display_name()));
    for (id, o) in owned {
        println!("{:>4} ({:>3} FIR)  {}", o.total, o.found_in_raid, catalog.item_by_id(&id).map(|i| i.display_name()).unwrap_or_default());
    }
    Ok(())
}

/// Draws a premultiplied BGRA image over a frame. What goes past the frame is
/// left out.
fn draw_over(frame: &mut ts_capture::Frame, at: Point, (w, h): (u32, u32), bgra: &[u8]) {
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (at.x + x as i32, at.y + y as i32);
            if fx < 0 || fy < 0 || fx >= frame.width as i32 || fy >= frame.height as i32 {
                continue;
            }
            let from = ((y * w + x) * 4) as usize;
            let to = ((fy as u32 * frame.width + fx as u32) * 4) as usize;
            let alpha = u32::from(bgra[from + 3]);
            for c in 0..3 {
                let below = u32::from(frame.bgra[to + c]);
                frame.bgra[to + c] = (u32::from(bgra[from + c]) + below * (255 - alpha) / 255).min(255) as u8;
            }
        }
    }
}

/// Off-screen preview of the card shown for a cursor position on a full-screen
/// capture of the game: the price copy on a price, else the item pointed at or
/// the inspect window. The read, the card and its place are those of the game.
pub fn scene_preview(paths: &AppPaths, png: &Path, cursor: Point, out: &Path, drawn_at: Option<(u32, u32)>) -> Result<()> {
    let settings = documentation_settings(paths)?;
    let labels = labels::for_locale(Locale::En);
    let (mut frame, stretch) = game_image(png, drawn_at)?;
    let cursor = stretch.map_or(cursor, |s| s.point_to_game(cursor));
    let ui_scale = ui_scale_for(frame.width, frame.height);
    let bounds = frame.rect();
    let (card, anchor, side) = if let Some((read, anchor)) = ts_vision::read_amount(&frame, cursor, ui_scale) {
        let copied = undercut(read, settings.price_copy.step);
        println!("{read} → {copied}");
        (cards::copied_card(read, copied, labels), anchor, settings.overlay.tooltip_side)
    } else {
        let catalog = fresh_catalog(&settings, paths, Locale::En);
        let mut scanner = Scanner::new(ts_scan::open_ocr(Locale::En)?.engine, ScannerConfig::default());
        scanner.know(&catalog);
        let ctx = ScanContext { cursor, bounds, ui_scale };
        let policy = MatchPolicy::default();
        let (reading, ident) = [Target::Tooltip, Target::Cell, Target::Inspect]
            .into_iter()
            .find_map(|target| {
                let reading = scanner.read_frame(&frame, &ctx, target, &mut ScanTimings::default()).ok()?;
                let ident = match target {
                    Target::Cell => identify_short(&catalog, &reading.text, reading.cells, &policy),
                    _ => identify_lines(&catalog, &reading.lines, reading.clipped, &policy),
                }?;
                Some((reading, ident))
            })
            .context("nothing to read under the cursor")?;
        let card = item_card(&ident, &catalog, &settings, labels)?;
        println!("{:?} \"{}\" → {}", reading.target, reading.text, card.title);
        let o = &settings.overlay;
        (card, reading.anchor, if reading.target == Target::Inspect { o.inspect_side } else { o.tooltip_side })
    };
    let (w, h, bgra) = ts_overlay::render_preview(&card, &style(&settings), ui_scale * settings.overlay.scale)?;
    let gap = (settings.overlay.gap_px as f32 * ui_scale).round() as i32;
    let at = ts_overlay::place((w, h), anchor, bounds, gap, to_side(side));
    draw_over(&mut frame, at, (w, h), &bgra);
    println!("card at {},{} ({w}x{h})", at.x, at.y);
    frame.save_png(out)?;
    Ok(())
}

/// Off-screen preview of an item's card, with the local data.
pub fn preview(paths: &AppPaths, query: &str, out: &Path) -> Result<()> {
    let (store, _) = ConfigStore::open(&paths.config_file).context("reading the configuration")?;
    let progress = tracked_progress(&store.get(), paths);
    let settings = store.get().with_progress(progress.as_ref());
    let gs = ts_platform::game_settings::read();
    let locale = settings.general.game_language.resolve(gs.language.or_else(ts_platform::system::user_locale));
    let labels = labels::for_locale(settings.general.ui_language.resolve(ts_platform::system::user_locale()));
    let data = DataService::start(data_config(&settings, paths, locale));
    let catalog = data.store().catalog();
    let ident = identify(&catalog, query, false, &MatchPolicy::default()).with_context(|| format!("no item looks like \"{query}\""))?;
    let item = catalog.item(ident.item_index).context("item not found")?;
    let rules = settings.sell_rules();
    let buyer = buyer(&settings, &catalog, progress.as_ref(), &seen_traders(&settings, paths));
    let summary = summarize(item, &catalog, &rules, buyer.as_ref());
    let card = cards::price_card(&PriceInput {
        item,
        summary: &summary,
        ident: &ident,
        catalog: &catalog,
        fields: settings.effective_fields(),
        rules: &rules,
        ammo: verdict(item, &catalog, buyer.as_ref()),
        ammo_sure: sure_verdict(&ident, &catalog, buyer.as_ref(), &MatchPolicy::default()),
        ammo_card: &settings.overlay.ammo,
        wanted: &wanted(&item.id, &catalog, &settings, progress.as_ref()),
        labels,
        now: ts_core::time::now_unix(),
    });
    let scale = gs.resolution.map_or(1.0, |(w, h)| ui_scale_for(w, h)) * settings.overlay.scale;
    let (w, h, bgra) = ts_overlay::render_preview(&card, &style(&settings), scale)?;
    // Composited on a dark background close to the game's inventory.
    let px = ts_overlay::flatten(&bgra, [28, 28, 28]);
    ts_capture::Frame { width: w, height: h, origin: Point::new(0, 0), bgra: px }.save_png(out)?;
    println!("{} → {} ({w}x{h})", item.display_name(), out.display());
    Ok(())
}

/// Settings of the documentation images: the defaults for what the cards say,
/// whatever this computer's configuration, with the advice row shown.
fn documentation_settings(paths: &AppPaths) -> Result<Settings> {
    let (store, _) = ConfigStore::open(&paths.config_file).context("reading the configuration")?;
    let mut settings = (*store.get()).clone();
    settings.general.game_mode = GameMode::Regular;
    settings.sell = ts_config::SellSettings::default();
    settings.overlay = ts_config::OverlaySettings::default();
    settings.price_copy = ts_config::PriceCopySettings::default();
    // Neither the token nor the levels of this computer's player.
    settings.progress = ts_config::ProgressSettings::default();
    settings.fees.intel_center_level = Some(0);
    Ok(settings)
}

/// Fresh prices for the documentation: waits for the next download (the cache
/// comes first), or uses the cache after 20 s.
fn fresh_catalog(settings: &Settings, paths: &AppPaths, locale: Locale) -> Arc<Catalog> {
    let data = DataService::start(data_config(settings, paths, locale));
    let updates = data.store().subscribe();
    data.refresh_now();
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Ok(c) = updates.recv_deadline(deadline) {
        if c.origin() == ts_core::DataOrigin::Network && c.fetched_at() + 120 > ts_core::time::now_unix() {
            break;
        }
    }
    data.store().catalog()
}

/// Price card of an identified item.
fn item_card(ident: &Identification, catalog: &Catalog, settings: &Settings, labels: &Labels) -> Result<Card> {
    let item = catalog.item(ident.item_index).context("item not found")?;
    let rules = settings.sell_rules();
    let buyer = buyer(settings, catalog, None, &SeenTraders::new());
    Ok(cards::price_card(&PriceInput {
        item,
        summary: &summarize(item, catalog, &rules, buyer.as_ref()),
        ident,
        catalog,
        fields: settings.effective_fields(),
        rules: &rules,
        ammo: verdict(item, catalog, buyer.as_ref()),
        ammo_sure: sure_verdict(ident, catalog, buyer.as_ref(), &MatchPolicy::default()),
        ammo_card: &settings.overlay.ammo,
        wanted: &wanted(&item.id, catalog, settings, None),
        labels,
        now: ts_core::time::now_unix(),
    }))
}

/// Documentation images: cards of real items (local prices, English texts,
/// transparent background) at the scale of a 1440p screen.
pub fn readme_cards(paths: &AppPaths, dir: &Path, items: &[(&str, &str)]) -> Result<()> {
    let settings = documentation_settings(paths)?;
    let catalog = fresh_catalog(&settings, paths, Locale::En);
    for (query, file) in items {
        let ident = identify(&catalog, query, false, &MatchPolicy::default()).with_context(|| format!("\"{query}\" not found"))?;
        let card = item_card(&ident, &catalog, &settings, labels::for_locale(Locale::En))?;
        save_card(&card, &style(&settings), &dir.join(file))?;
        println!("{} → {file}", card.title);
    }
    Ok(())
}

/// Card as a PNG with transparency (non-premultiplied alpha).
pub fn save_card(card: &Card, style: &Style, path: &Path) -> Result<()> {
    let (w, h, bgra) = ts_overlay::render_preview(card, style, 4.0 / 3.0)?;
    let px = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = u32::from(p[3]);
            let un = |c: u8| (u32::from(c) * 255).checked_div(a).map_or(0, |v| v.min(255) as u8);
            [un(p[0]), un(p[1]), un(p[2]), p[3]]
        })
        .collect();
    ts_capture::Frame { width: w, height: h, origin: Point::new(0, 0), bgra: px }.save_png(path)?;
    Ok(())
}

/// Opens the page of a quest in `language`, or in English when it is not
/// translated. The question to the wiki takes a moment: asked on a thread.
pub fn open_quest_page(url: String, language: Locale) {
    let work = move || {
        let page = ts_data::wiki::in_language(&url, language.code(), &ts_data::default_user_agent());
        tracing::info!("wiki: {page}");
        ts_platform::system::open_url(&page);
    };
    if let Err(e) = std::thread::Builder::new().name("wiki".into()).spawn(work) {
        tracing::warn!("wiki: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_has_the_last_word_on_the_size_of_the_game() {
        let screen = Rect::from_xywh(0, 0, 3840, 2160);
        let (window, small) = (Some(screen), Stretch::new(screen, (2560, 1440)));
        let (here, there) = (Point::new(900, 900), Point::new(2500, 900));
        let said = Some((3840, 2160));
        let mut drawn = DrawnSize::default();
        // The settings of the game say that it fills the screen.
        assert_eq!(drawn.follow(window, said), None);
        assert!(drawn.saw(small, here), "the first look is right");
        assert_eq!(drawn.follow(window, said), small);
        // Another program over the game, under a cursor that rests.
        for _ in 0..5 {
            assert!(!drawn.saw(None, here));
        }
        assert!(!drawn.saw(small, there));
        assert_eq!(drawn.follow(window, said), small);
        // The size did change: seen at two places.
        assert!(!drawn.saw(None, here) && drawn.saw(None, there));
        assert_eq!(drawn.follow(window, said), None);
        assert_eq!(drawn.follow(None, said), None, "minimized");
        // Another size picked in the game: the settings are right until seen.
        assert_eq!(drawn.follow(window, Some((1920, 1080))), Stretch::new(screen, (1920, 1080)));
        // Out of date, and the game fills the screen.
        assert!(drawn.saw(None, here));
        // Looked at often until it is known, then now and then.
        drawn.follow(window, said);
        let now = Instant::now();
        assert!(drawn.is_time(now) && drawn.is_time(now + Duration::from_secs(1)));
        drawn.saw(None, here);
        assert!(!drawn.is_time(now + Duration::from_secs(5)));
        assert!(drawn.is_time(now + Duration::from_secs(12)));
    }

    #[test]
    fn a_report_shows_the_item_and_fits_the_service() {
        let window = Rect::from_xywh(0, 0, 3840, 2160);
        let cursor = Point::new(3700, 1000);
        let area = report_area(cursor, 2.0, window).unwrap();
        assert!(area.contains(cursor) && area.right == 3840 && area.width() < 2000 && area.height() == 960);
        assert!(report_area(Point::new(5000, 5000), 1.0, window).is_none());
        // Noise: the heaviest picture there is.
        let mut seed = 1_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        let bgra = (0..area.width() * area.height() * 4).map(|_| noise()).collect();
        let frame = ts_capture::Frame { width: area.width(), height: area.height(), origin: Point::new(area.left, area.top), bgra };
        let (kept, png) = small_png(&frame, cursor).unwrap();
        assert!(png.len() <= ts_data::report::MAX_PICTURE && kept.contains(cursor) && kept.width() < area.width());
        // An 8K screen: light, but wider than the service takes.
        let wide = ts_capture::Frame { width: 4320, height: 40, origin: Point::new(0, 0), bgra: vec![0; 4320 * 40 * 4] };
        assert!(small_png(&wide, Point::new(1700, 20)).unwrap().0.width() <= ts_data::report::MAX_SIDE);
    }

    #[test]
    fn a_card_is_placed_in_pixels_of_the_screen() {
        // Drawn at 1440p on a 4K screen, right of another one.
        let s = Stretch::new(Rect::from_xywh(1920, 0, 3840, 2160), (2560, 1440)).unwrap();
        let req = ShowRequest {
            anchor: Rect::from_xywh(1920 + 100, 200, 84, 84),
            bounds: s.bounds(),
            scale: ui_scale_for(2560, 1440),
            duration: Duration::from_secs(1),
            hide_on_move: Some((Point::new(1920 + 100, 200), 40)),
            keep_inside: Some(Rect::from_xywh(1920 + 100, 200, 84, 84)),
            side: ts_overlay::Side::Right,
            gap: 8,
        };
        let shown = to_screen(req, s);
        assert_eq!(shown.anchor, Rect::from_xywh(1920 + 150, 300, 126, 126));
        assert_eq!(shown.keep_inside, Some(shown.anchor));
        assert_eq!(shown.bounds, Rect::from_xywh(1920, 0, 3840, 2160));
        assert!((shown.scale - 2.0).abs() < 1e-3);
        assert_eq!((shown.hide_on_move.unwrap().1, shown.gap), (60, 12));
    }

    #[test]
    fn the_stash_is_read_more_often_than_the_traders() {
        let none = SeenTraders::new();
        assert_eq!((0..8).filter(|&t| traders_turn(t, &none)).count(), 2);
        // A first read is confirmed at once.
        let read = SeenTraders::from([("prapor".to_owned(), 2)]);
        assert!((0..8).all(|t| traders_turn(t, &read)));
    }

    #[test]
    fn a_look_at_the_traders_adds_to_what_is_known() {
        let levels = |l: &[(&str, u8)]| -> SeenTraders { l.iter().map(|&(id, level)| (id.to_owned(), level)).collect() };
        let known = levels(&[("prapor", 2), ("skier", 1)]);
        assert_eq!(add_traders(&known, &levels(&[("prapor", 2)])), None);
        // Skier was not readable; after a wipe, a level goes down.
        assert_eq!(add_traders(&known, &levels(&[("prapor", 1), ("ref", 1)])), Some(levels(&[("prapor", 1), ("ref", 1), ("skier", 1)])));
    }

    #[test]
    fn an_unreadable_icon_name_waits_for_the_tooltip() {
        let p = MatchPolicy::default();
        // A hovered cell's name the OCR could not read (light highlight).
        assert_eq!(auto_read(Target::Cell, None, &p), AutoRead::Doubt);
        let low = Identification { item_index: 0, score: 0.6, confidence: Confidence::Low, doubt: None, alternatives: vec![] };
        assert_eq!(auto_read(Target::Cell, Some(&low), &p), AutoRead::Doubt);
        assert_eq!(auto_read(Target::Tooltip, Some(&low), &p), AutoRead::Ignore);
        assert_eq!(auto_read(Target::Tooltip, None, &p), AutoRead::Ignore);
        let sure = Identification { confidence: Confidence::High, ..low };
        assert_eq!(auto_read(Target::Cell, Some(&sure), &p), AutoRead::Show);
    }

    #[test]
    fn a_label_is_marked_only_if_all_its_twins_agree() {
        // Real rounds, from the embedded data.
        let nowhere = std::env::temp_dir().join(format!("ts-marks-none-{}", std::process::id()));
        let source = ts_data::HttpSource::new("https://localhost", Duration::from_secs(1), "test");
        let catalog = ts_data::Loader::new(Arc::new(source), ts_data::DiskCache::new(nowhere))
            .load_local(GameMode::Regular, Locale::En)
            .expect("snapshot");
        let index = |name: &str| catalog.items().iter().position(|i| i.normalized_name == name).unwrap();
        let mut s = Settings::default();
        s.progress.pvp.traders.insert("prapor".into(), 2);
        let buyer = buyer(&s, &catalog, None, &SeenTraders::new());
        let mark_with = |s: &Settings, name: &str, twins: &[&str], buyer: Option<&Buyer>| {
            let item = StashItem { cell: Rect::new(0, 0, 63, 63), item: index(name), twins: twins.iter().map(|t| index(t)).collect() };
            stash_tags(&[item], &catalog, s, buyer, None, labels::for_locale(Locale::En))[0].mark
        };
        let mark = |name: &str, twins: &[&str], buyer: Option<&Buyer>| mark_with(&s, name, twins, buyer);
        let (bs, pack, soft) = ("545x39mm-bs-gs", "545x39mm-bs-gs-ammo-pack-30-pcs", "545x39mm-hp");
        assert_eq!(mark(bs, &[], buyer.as_ref()), Some(ts_overlay::Mark::Rare));
        assert_eq!(mark(bs, &[pack], buyer.as_ref()), Some(ts_overlay::Mark::Rare));
        assert_eq!(mark(bs, &[pack, soft], buyer.as_ref()), None);
        assert_eq!(mark("545x39mm-ps-gs", &[], buyer.as_ref()), Some(ts_overlay::Mark::BestOnSale));
        assert_eq!(mark(bs, &[], None), None);
        // Off for the labels only, or with its band.
        let mut off = s.clone();
        off.overlay.ammo.labels = false;
        assert_eq!(mark_with(&off, bs, &[], buyer.as_ref()), None);
        off.overlay.ammo.labels = true;
        off.overlay.ammo.rare.show = false;
        assert_eq!(mark_with(&off, bs, &[], buyer.as_ref()), None);
        assert_eq!(mark_with(&off, "545x39mm-ps-gs", &[], buyer.as_ref()), Some(ts_overlay::Mark::BestOnSale));
    }

    #[test]
    fn a_needed_item_says_so_until_the_tracker_knows_better() {
        let nowhere = std::env::temp_dir().join(format!("ts-needs-none-{}", std::process::id()));
        let source: Arc<dyn ts_data::RemoteSource> =
            Arc::new(ts_data::HttpSource::new("https://localhost", Duration::from_secs(1), "test"));
        let labels = labels::for_locale(Locale::En);
        for mode in GameMode::ALL {
            // The embedded data of every mode has the quests and the hideout.
            let catalog = ts_data::Loader::new(source.clone(), ts_data::DiskCache::new(nowhere.clone()))
                .load_local(mode, Locale::En)
                .expect("snapshot");
            let needs = catalog.needs();
            assert!(needs.quests().len() > 300 && needs.hideout().len() > 50, "{mode:?}");
            assert!(needs.quests().iter().all(|q| !q.name.is_empty() && q.wiki_page.is_some()));
            let index = catalog.items().iter().position(|i| i.normalized_name == "spark-plug").unwrap();
            let id = &catalog.item(index).unwrap().id;
            let mut s = Settings::default();
            s.general.game_mode = mode;
            let all = wanted(id, &catalog, &s, None);
            assert_eq!(all.icons(), [ts_overlay::Icon::Hideout, ts_overlay::Icon::Quest], "{mode:?}");
            let cell = StashItem { cell: Rect::new(0, 0, 84, 84), item: index, twins: vec![] };
            let icons = |s: &Settings, p: Option<&Progress>, item: &StashItem| {
                stash_tags(std::slice::from_ref(item), &catalog, s, None, p, labels)[0].icons.clone()
            };
            assert_eq!(icons(&s, None, &cell).len(), 2);
            // Every level built: only the quests are left.
            let built = Progress { modules: needs.hideout().iter().map(|l| l.id.clone()).collect(), ..Progress::default() };
            assert_eq!(icons(&s, Some(&built), &cell), [ts_overlay::Icon::Quest]);
            // It may be an item nobody needs: nothing is claimed.
            let useless = (0..catalog.items().len()).find(|&i| wanted(&catalog.item(i).unwrap().id, &catalog, &s, None).icons().is_empty());
            assert!(icons(&s, None, &StashItem { twins: vec![useless.unwrap()], ..cell.clone() }).is_empty());
            s.needs.labels = false;
            assert!(icons(&s, None, &cell).is_empty());
        }
    }

    #[test]
    fn a_pack_read_without_its_count_keeps_its_band() {
        // Every real pack, from the embedded data.
        let nowhere = std::env::temp_dir().join(format!("ts-packs-none-{}", std::process::id()));
        let source = ts_data::HttpSource::new("https://localhost", Duration::from_secs(1), "test");
        let catalog = ts_data::Loader::new(Arc::new(source), ts_data::DiskCache::new(nowhere))
            .load_local(GameMode::Regular, Locale::En)
            .expect("snapshot");
        let mut s = Settings::default();
        s.progress.pvp.traders.insert("prapor".into(), 2);
        let (mut packs, mut unsure) = (0, 0);
        for item in catalog.items().iter().filter(|i| i.pack_of.is_some()) {
            let Some((name, count)) = item.name.rsplit_once('(') else { continue };
            packs += 1;
            // The count read as letters, as in a real log: "(IDC pcs)" for "(100 pcs)".
            for zero in ["C", "D", "O"] {
                let letters = format!("{name}({}", count.replace('1', "I").replace('0', zero));
                let ident = identify(&catalog, &letters, false, &MatchPolicy::default()).unwrap();
                assert_eq!(catalog.item(ident.item_index).unwrap().name, item.name, "{letters}");
                assert!(ident.sure_round(&catalog), "{letters}");
            }
            let ident = identify(&catalog, &format!("{name}pcs)"), false, &MatchPolicy::default()).unwrap();
            if !ident.sure_round(&catalog) {
                unsure += 1;
                continue;
            }
            let read = catalog.item(ident.item_index).unwrap();
            assert_eq!(read.pack_of, item.pack_of, "{name}");
            let card = item_card(&ident, &catalog, &s, labels::for_locale(Locale::En)).unwrap();
            let whole = identify(&catalog, &item.name, false, &MatchPolicy::default()).unwrap();
            assert_eq!(card.banner, item_card(&whole, &catalog, &s, labels::for_locale(Locale::En)).unwrap().banner, "{name}");
        }
        assert!(packs > 100 && unsure == 0, "{packs} packs, {unsure} unsure");
        // Whole reads of a real log.
        let read = |text: &str| identify(&catalog, text, false, &MatchPolicy::default()).unwrap();
        for count in ["IDC", "IOC"] {
            let rrlp = read(&format!("5.56x45mm MK 255 Mod a (RRLP) ammo pack ({count} pcs)"));
            assert_eq!(catalog.item(rrlp.item_index).unwrap().name, "5.56x45mm MK 255 Mod 0 (RRLP) ammo pack (100 pcs)");
            assert_eq!(rrlp.confidence, ts_scan::Confidence::High);
        }
        assert!(read("5.56x45mm M855AI ammo pack (123 pcs)").sure_round(&catalog));
    }

    #[test]
    fn a_doubt_between_rounds_of_one_verdict_keeps_the_band() {
        let nowhere = std::env::temp_dir().join(format!("ts-rounds-none-{}", std::process::id()));
        let source = ts_data::HttpSource::new("https://localhost", Duration::from_secs(1), "test");
        let catalog = ts_data::Loader::new(Arc::new(source), ts_data::DiskCache::new(nowhere))
            .load_local(GameMode::Regular, Locale::En)
            .expect("snapshot");
        let ident = identify(&catalog, "7.62x54mm R cps gzh", false, &MatchPolicy::default()).unwrap();
        assert_eq!(catalog.item(ident.item_index).unwrap().name, "7.62x54mm R LPS gzh");
        assert_eq!(ident.confidence, Confidence::Low);
        let card = |prapor: u8, quests: bool| {
            let mut s = Settings::default();
            s.progress.pvp.traders.insert("prapor".into(), prapor);
            if quests {
                let all = catalog.items().iter().filter_map(|i| i.ammo.as_ref()).flat_map(|a| &a.offers).filter_map(|o| o.quest.clone());
                s.progress.pvp.quests.extend(all.map(|q| (q, true)));
            }
            item_card(&ident, &catalog, &s, labels::for_locale(Locale::En)).unwrap()
        };
        // Neither is on sale at this level: both are worth keeping.
        assert_eq!(card(2, false).banner.map(|(m, _)| m), Some(ts_overlay::Mark::Rare));
        // PS on sale, LPS not: the verdict depends on the round.
        assert_eq!(card(4, true).banner, None);
    }

    #[test]
    fn a_doubtful_tooltip_keeps_the_card_of_its_near_twin() {
        let twin = ts_core::Match { item_index: 7, field: ts_core::matcher::NameField::Name, score: 0.9 };
        let doubtful = Identification { item_index: 3, score: 0.92, confidence: Confidence::Low, doubt: None, alternatives: vec![twin] };
        assert!(only_hesitates(&doubtful, 7));
        // Another item, or a sure read: the card changes.
        assert!(!only_hesitates(&doubtful, 5));
        assert!(!only_hesitates(&Identification { confidence: Confidence::High, ..doubtful }, 7));
    }

    #[test]
    fn a_tooltip_with_a_near_twin_still_shows() {
        // The tooltip is the last thing to come: hiding what it says would
        // leave the loading bar run out with no card.
        let p = MatchPolicy::default();
        let twin = Identification { item_index: 0, score: 0.98, confidence: Confidence::Low, doubt: None, alternatives: vec![] };
        assert_eq!(auto_read(Target::Tooltip, Some(&twin), &p), AutoRead::Show);
        assert_eq!(auto_read(Target::Cell, Some(&twin), &p), AutoRead::Doubt);
    }

    #[test]
    fn a_tooltip_card_goes_when_the_cursor_reaches_the_next_slot() {
        // 1440p (UI scale 1.33): cursor on the key case slot, then on the
        // headset slot right above it, 125 px higher.
        let s = Settings::default();
        let tooltip = Rect::from_xywh(212, 330, 110, 30);
        let on_key_case = Point::new(205, 370);
        let on_headset = Point::new(205, 245);
        let area = hover_area(&s, Target::Tooltip, tooltip, on_key_case, 1.333, true);
        assert!(area.contains(Point::new(215, 380)), "small moves on the same item keep the card");
        assert!(!area.contains(on_headset), "the card must not stay over the next item");
        // A requested card keeps its wider area.
        assert!(hover_area(&s, Target::Tooltip, tooltip, on_key_case, 1.333, false).contains(on_headset));
    }
}
