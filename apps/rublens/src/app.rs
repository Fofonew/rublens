//! Boucle principale : raccourcis, scans (à la demande et automatiques),
//! carte ou panneau, menu de l'icône, réglages.
//!
//! Un seul thread fait tout le travail (un scan prend quelques dizaines de
//! ms) ; les autres (raccourcis, données, affichage) ne font que lui parler
//! par des canaux. Aucun verrou partagé, aucun état global.

use crate::cards::{self, Failure, PriceInput, ReadyInput};
use crate::labels::{self, Labels};
use crate::update::{self, UpdateWorker};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, never, select, tick};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use ts_capture::GdiCapturer;
use ts_config::{AppPaths, ConfigStore, DisplayMode, Hotkey, Settings};
use ts_core::pricing::summarize;
use ts_core::{GameMode, Locale};
use ts_data::{CatalogStore, DataConfig, DataService};
use ts_input::{HotkeyEvent, HotkeyListener};
use ts_ocr::WinOcr;
use ts_overlay::{Card, Overlay, OverlayEvent, PanelRequest, ShowRequest, Style, TrayEntry, TrayMenu, external};
use ts_platform::game::{find_game_window, refresh_game_window, ui_scale_for};
use ts_platform::{GameWindow, Point, Rect};
use ts_scan::{
    AutoTiming, Confidence, Dwell, Identification, Located, MatchPolicy, Reading, ScanContext, ScanError, ScanKind, ScanTimings, Scanner,
    ScannerConfig, Step, Target, cursor_locked, identify, identify_short,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Scan(ScanKind),
    ToggleMode,
    ToggleAuto,
}

/// Identifiants du menu de l'icône.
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
}

/// Une demande de scan plus ancienne (touche répétée pendant un scan) est
/// ignorée.
const STALE_SCAN: Duration = Duration::from_millis(800);
const TICK: Duration = Duration::from_millis(250);
const GAME_REFRESH: Duration = Duration::from_secs(2);
const CONFIG_POLL: Duration = Duration::from_secs(2);
const TRAY_REFRESH: Duration = Duration::from_secs(60);
const READY_DURATION: Duration = Duration::from_secs(6);
const PREVIEW_DURATION: Duration = Duration::from_secs(5);
/// Première recherche de mise à jour, une fois le démarrage passé.
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(20);
/// Lectures automatiques gardées en mémoire (empreinte du nom → objet).
const AUTO_CACHE: usize = 512;
/// Le scan automatique ne trouve plus l'objet (infobulle qui recouvre son
/// nom pendant qu'elle apparaît…) : la carte reste au moins ce temps.
const MISS_GRACE: Duration = Duration::from_millis(1200);

struct App {
    paths: AppPaths,
    store: Arc<ConfigStore>,
    settings: Arc<Settings>,
    detected_game_locale: Option<Locale>,
    locale: Locale,
    labels: &'static Labels,
    data: DataService,
    catalogs: Arc<CatalogStore>,
    scanner: Scanner<WinOcr>,
    ocr_warning: Option<String>,
    capturer: GdiCapturer,
    policy: MatchPolicy,
    overlay: Overlay,
    hotkeys: Hotkeys,
    auto: Option<AutoScan>,
    panel: PanelView,
    game: Option<GameWindow>,
    game_checked: Option<Instant>,
    config_mtime: Option<SystemTime>,
    config_checked: Instant,
    tray_refreshed: Instant,
    started: Instant,
    updates: UpdateWorker,
    update_checked: Option<Instant>,
    /// Version plus récente publiée.
    update_available: Option<ts_update::Manifest>,
    installing: bool,
    just_updated: bool,
    quit: bool,
}

/// Scan automatique en cours.
struct AutoScan {
    dwell: Dwell,
    ticker: Receiver<Instant>,
    /// Objet dont la carte est affichée sous le curseur.
    shown: Option<Shown>,
    /// Lectures déjà faites : empreinte du nom → objet (`None` : inconnu).
    cache: HashMap<u64, Option<Identification>>,
}

/// Carte affichée pour l'objet survolé. Tant que c'est le même objet, elle
/// ne bouge pas, même si une autre lecture le retrouve ailleurs (l'infobulle
/// qui apparaît après le nom de l'icône, par exemple).
#[derive(Debug, Clone, Copy)]
struct Shown {
    /// Empreinte du dernier nom lu (0 : scan à la demande).
    signature: u64,
    /// Zone que le curseur ne doit pas quitter.
    area: Rect,
    item: usize,
    /// Carte d'un scan à la demande : le scan automatique ne la masque pas.
    manual: bool,
    /// Depuis quand le scan automatique ne retrouve plus rien.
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
        AutoScan { dwell: Dwell::new(timing), ticker: tick(Duration::from_millis(a.poll_ms)), shown: None, cache: HashMap::new() }
    }
}

/// Panneau fixe : contenu courant et visibilité.
#[derive(Default)]
struct PanelView {
    visible: bool,
    content: Option<Card>,
    /// Aperçu demandé depuis les réglages : visible même jeu en arrière-plan.
    preview_until: Option<Instant>,
}

pub fn run(paths: AppPaths, just_updated: bool) -> Result<()> {
    if let Ok(exe) = std::env::current_exe() {
        ts_update::remove_leftovers(&exe);
    }
    let (store, _) = ConfigStore::open(&paths.config_file).context("lecture de la configuration")?;
    let store = Arc::new(store);
    let settings = store.get();

    let game_settings = ts_platform::game_settings::read();
    if game_settings.fullscreen_mode.is_some_and(|m| !m.overlay_compatible()) {
        tracing::warn!(
            "le jeu est en plein écran exclusif : la carte ne peut pas s'afficher par-dessus ; passez en « Fenêtré sans bordure »"
        );
    }
    let detected_game_locale = game_settings.language.or_else(ts_platform::system::user_locale);
    let locale = settings.general.game_language.resolve(detected_game_locale);
    let labels = labels::for_locale(settings.general.ui_language.resolve(ts_platform::system::user_locale()));

    let data = DataService::start(data_config(&settings, &paths, locale));
    let catalogs = data.store();
    let ocr = ts_scan::open_ocr(locale).context("aucun moteur OCR Windows disponible")?;
    tracing::info!("langue du jeu : {locale} ; OCR : {}", ocr.engine.language());
    if let Some(w) = &ocr.warning {
        tracing::warn!("{w}");
    }
    let (overlay, overlay_events) = Overlay::start(style(&settings), Some(TrayMenu::default())).context("création de l'affichage")?;

    let mut app = App {
        hotkeys: Hotkeys::new(bindings(&settings)),
        auto: settings.scan.auto.enabled.then(|| AutoScan::new(&settings)),
        panel: PanelView::default(),
        config_mtime: mtime(&paths.config_file),
        paths,
        store,
        settings,
        detected_game_locale,
        locale,
        labels,
        data,
        catalogs,
        scanner: Scanner::new(ocr.engine, ScannerConfig::default()),
        ocr_warning: ocr.warning,
        capturer: GdiCapturer::new(),
        policy: MatchPolicy::default(),
        overlay,
        game: None,
        game_checked: None,
        config_checked: Instant::now(),
        tray_refreshed: Instant::now(),
        started: Instant::now(),
        updates: UpdateWorker::start(),
        update_checked: None,
        update_available: None,
        installing: false,
        just_updated,
        quit: false,
    };
    app.refresh_tray();
    app.show_ready();

    let config_updates = app.store.subscribe();
    let catalog_updates = app.catalogs.subscribe();
    let update_events = app.updates.events().clone();
    let ticker = tick(TICK);
    app.on_tick();
    loop {
        let hotkey_events = app.hotkeys.receiver();
        let auto_ticks = app.auto.as_ref().map_or_else(never, |a| a.ticker.clone());
        select! {
            recv(hotkey_events) -> ev => match ev {
                Ok(ev) => app.on_hotkey(ev),
                // Thread des raccourcis arrêté : il sera relancé au prochain tick.
                Err(_) => app.hotkeys.reset(),
            },
            recv(auto_ticks) -> _ => app.on_auto_tick(),
            recv(overlay_events) -> ev => match ev {
                Ok(OverlayEvent::Menu(menu::QUIT)) | Err(_) => break,
                Ok(ev) => app.on_overlay(ev),
            },
            recv(config_updates) -> s => if let Ok(s) = s { app.apply(s) },
            recv(catalog_updates) -> _ => app.on_catalog(),
            recv(update_events) -> ev => if let Ok(ev) = ev { app.on_update(ev) },
            recv(ticker) -> _ => app.on_tick(),
        }
        if app.quit {
            break;
        }
    }
    tracing::info!("arrêt demandé");
    Ok(())
}

impl App {
    fn on_tick(&mut self) {
        let now = Instant::now();
        self.refresh_game(now, false);
        let in_game = self.game_foreground();
        self.hotkeys.set_active(in_game || !self.settings.scan.hotkeys_only_in_game);
        self.update_panel(now, in_game);
        if now.duration_since(self.config_checked) >= CONFIG_POLL {
            self.config_checked = now;
            self.poll_config_file();
        }
        if now.duration_since(self.tray_refreshed) >= TRAY_REFRESH {
            self.refresh_tray();
        }
        self.maybe_check_update(now);
    }

    /// Recherche régulière des mises à jour (jamais installées sans demande).
    fn maybe_check_update(&mut self, now: Instant) {
        let u = &self.settings.update;
        if !u.check || self.installing {
            return;
        }
        let due = match self.update_checked {
            None => now.duration_since(self.started) >= FIRST_UPDATE_CHECK,
            Some(t) => now.duration_since(t) >= Duration::from_secs(u.interval_hours * 3600),
        };
        if due {
            self.check_update(false);
        }
    }

    fn check_update(&mut self, manual: bool) {
        self.update_checked = Some(Instant::now());
        self.updates.send(update::Request::Check { url: self.settings.update.manifest_url.clone(), manual });
    }

    fn install_update(&mut self) {
        let Some(manifest) = self.update_available.clone() else { return };
        if self.installing {
            return;
        }
        self.installing = true;
        tracing::info!("installation de la version {}", manifest.version);
        let card = Card::message(format!("{} (v{})", self.labels.update_installing, manifest.version), None, ts_overlay::Tone::Normal);
        self.toast(card, Duration::from_secs(4));
        self.updates.send(update::Request::Install { url: self.settings.update.manifest_url.clone(), manifest });
        self.refresh_tray();
    }

    fn on_update(&mut self, ev: update::Event) {
        let l = self.labels;
        match ev {
            update::Event::Available { manifest, manual } => {
                let new = self.update_available.as_ref().is_none_or(|m| m.version != manifest.version);
                tracing::info!("mise à jour disponible : {} (installée : {})", manifest.version, update::CURRENT);
                // En jeu, on ne fait que l'indiquer dans le menu : pas de carte
                // qui surgit sans avoir été demandée.
                if manual || (new && !self.game_foreground()) {
                    let card = Card::message(
                        format!("{} : v{}", l.update_available, manifest.version),
                        Some(l.update_hint.to_owned()),
                        ts_overlay::Tone::Normal,
                    );
                    self.toast(card, Duration::from_secs(8));
                }
                self.update_available = Some(manifest);
                self.refresh_tray();
            }
            update::Event::UpToDate { manual } => {
                tracing::info!("à jour ({})", update::CURRENT);
                if manual {
                    let card = Card::message(format!("{} (v{})", l.up_to_date, update::CURRENT), None, ts_overlay::Tone::Normal);
                    self.toast(card, Duration::from_secs(4));
                }
            }
            update::Event::CheckFailed { manual, error, not_found } => {
                if not_found {
                    tracing::info!("aucune release publiée ({error})");
                } else {
                    tracing::warn!("recherche de mise à jour impossible : {error}");
                }
                if manual {
                    let (title, footer) = if not_found { (l.no_release, None) } else { (l.update_failed, Some(error)) };
                    self.toast(Card::message(title, footer, ts_overlay::Tone::Error), Duration::from_secs(6));
                }
            }
            update::Event::Installed { exe, version } => {
                tracing::info!("version {version} installée : redémarrage");
                let pid = std::process::id().to_string();
                match std::process::Command::new(&exe).args(["--after-update", &pid]).spawn() {
                    Ok(_) => self.quit = true,
                    Err(e) => {
                        tracing::error!("relance impossible : {e}");
                        self.installing = false;
                        let card = Card::message(l.update_failed, Some(e.to_string()), ts_overlay::Tone::Error);
                        self.toast(card, Duration::from_secs(8));
                    }
                }
            }
            update::Event::InstallFailed { error } => {
                tracing::error!("mise à jour impossible : {error}");
                self.installing = false;
                if let Some(page) = self.update_available.as_ref().map(|m| m.page.clone()).filter(|p| p.starts_with("https://")) {
                    // Téléchargement manuel depuis la page de la release.
                    open_with("explorer.exe", Path::new(&page));
                }
                self.toast(Card::message(l.update_failed, Some(error), ts_overlay::Tone::Error), Duration::from_secs(8));
                self.refresh_tray();
            }
        }
    }

    fn game_foreground(&self) -> bool {
        self.game.as_ref().is_some_and(|g| !g.minimized && ts_platform::game::is_foreground(g.hwnd))
    }

    fn refresh_game(&mut self, now: Instant, force: bool) {
        if !force && self.game_checked.is_some_and(|t| now.duration_since(t) < GAME_REFRESH) {
            return;
        }
        self.game_checked = Some(now);
        let refreshed = self.game.as_ref().and_then(|g| refresh_game_window(g.hwnd));
        let game = refreshed.or_else(find_game_window);
        if game.is_some() != self.game.is_some() {
            match &game {
                Some(g) => {
                    tracing::info!("jeu détecté : {}x{}, échelle d'UI {:.3}", g.client_rect.width(), g.client_rect.height(), g.ui_scale())
                }
                None => tracing::info!("jeu fermé"),
            }
        }
        self.game = game;
    }

    fn on_hotkey(&mut self, ev: HotkeyEvent<Action>) {
        match ev.action {
            Action::Scan(kind) => {
                if ev.at.elapsed() > STALE_SCAN {
                    tracing::debug!("scan ignoré (demande trop ancienne)");
                    return;
                }
                self.scan(kind);
            }
            Action::ToggleMode => self.set_mode(self.settings.general.game_mode.toggled()),
            Action::ToggleAuto => self.update_settings(|s| s.scan.auto.enabled = !s.scan.auto.enabled),
        }
    }

    fn on_overlay(&mut self, ev: OverlayEvent) {
        match ev {
            OverlayEvent::Menu(menu::PVP) => self.set_mode(GameMode::Regular),
            OverlayEvent::Menu(menu::PVE) => self.set_mode(GameMode::Pve),
            OverlayEvent::Menu(menu::REFRESH) => self.data.refresh_now(),
            OverlayEvent::Menu(menu::SETTINGS) | OverlayEvent::TrayActivated => self.open_settings(),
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
            OverlayEvent::External(_) => {}
        }
    }

    fn on_catalog(&mut self) {
        // Mode ou langue changés : les indices d'objets ont pu changer.
        if let Some(a) = self.auto.as_mut() {
            a.cache.clear();
        }
        self.refresh_tray();
    }

    fn set_mode(&mut self, mode: GameMode) {
        self.update_settings(|s| s.general.game_mode = mode);
    }

    fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        if let Err(e) = self.store.update(f) {
            tracing::warn!("réglage non enregistré : {e}");
        }
    }

    /// Zone de scan et échelle : la fenêtre du jeu si le curseur y est, sinon
    /// l'écran sous le curseur (si les raccourcis hors jeu sont permis).
    fn scan_context(&self, cursor: Point) -> Result<ScanContext, Option<(Rect, f32)>> {
        let monitor = || ts_platform::display::monitor_at(cursor).map(|m| (m.rect, ui_scale_for(m.rect.width(), m.rect.height())));
        match &self.game {
            Some(g) if !g.minimized && g.client_rect.contains(cursor) => {
                Ok(ScanContext { cursor, bounds: g.client_rect, ui_scale: g.ui_scale() })
            }
            Some(g) if !g.minimized && self.settings.scan.hotkeys_only_in_game => Err(monitor()),
            _ => monitor().map(|(bounds, ui_scale)| ScanContext { cursor, bounds, ui_scale }).ok_or(None),
        }
    }

    /// Scan à la demande : capture → lecture → identification → carte.
    fn scan(&mut self, kind: ScanKind) {
        let started = Instant::now();
        let Some(cursor) = ts_platform::system::cursor_pos() else { return };
        self.refresh_game(started, true);
        // Lecture au clic : jamais en raid (Shift+clic y sert à tirer en
        // courant), jamais hors du jeu, et sans message d'échec.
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
        let reading = match self.scanner.scan(&mut self.capturer, &ctx, kind, &mut t) {
            Ok(r) => r,
            Err(e) => {
                tracing::info!("scan {kind:?} : {e} ({} ms)", started.elapsed().as_millis());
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
            tracing::info!("scan {kind:?} : « {} » inconnu", reading.text);
            return self.show_failure(&Failure::Unknown(reading.text), cursor, ctx.bounds, ctx.ui_scale);
        };
        let keep_inside = (reading.target == Target::Cell).then_some(reading.anchor);
        let name = self.present(&ident, reading.target, reading.anchor, keep_inside, &ctx, false);
        // Le scan automatique ne redessinera pas cet objet ailleurs.
        let area = self.hover_area(reading.target, reading.anchor, cursor, ctx.ui_scale);
        if let Some(a) = self.auto.as_mut() {
            a.shown = Some(Shown { signature: 0, area, item: ident.item_index, manual: true, missing_since: None });
        }
        tracing::info!(
            "scan {kind:?} : {:?} « {} » → {} ({:.0} %{}) | capture {:.0} ms ×{}, détection {:.1} ms, OCR {:.1} ms, total {} ms",
            reading.target,
            reading.text,
            name.unwrap_or_default(),
            ident.score * 100.0,
            ident.doubt.map(|d| format!(", doute : {d:?}")).unwrap_or_default(),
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
            Target::Tooltip | Target::Inspect => identify(&catalog, &reading.text, reading.clipped, &self.policy),
        }
    }

    /// Scan automatique : relevé du curseur, lecture quand il s'arrête.
    fn on_auto_tick(&mut self) {
        let Some(mut auto) = self.auto.take() else { return };
        self.auto_step(&mut auto);
        // Le scan automatique a pu être coupé entre-temps (réglages).
        if self.settings.scan.auto.enabled && self.auto.is_none() {
            self.auto = Some(auto);
        }
    }

    fn auto_step(&mut self, auto: &mut AutoScan) {
        let now = Instant::now();
        let Some(cursor) = ts_platform::system::cursor_pos() else { return };
        self.refresh_game(now, false);
        let game = self.game.clone().filter(|g| {
            !g.minimized
                && ts_platform::game::is_foreground(g.hwnd)
                && g.client_rect.contains(cursor)
                && !cursor_locked(g.client_rect, cursor)
        });
        let card_mode = self.settings.overlay.display == DisplayMode::Card;
        let Some(game) = game else {
            auto.dwell.away();
            if auto.shown.take().is_some() && card_mode {
                self.overlay.hide();
            }
            return;
        };
        // Bouton enfoncé (clic, glisser-déposer) : pas de lecture. La carte
        // reste : elle disparaît d'elle-même si le curseur quitte l'objet.
        if ts_platform::system::mouse_button_down() {
            auto.dwell.away();
            return;
        }
        // Le curseur a quitté l'objet affiché : la carte disparaît (l'affichage
        // le fait de son côté).
        if auto.shown.is_some_and(|s| !s.area.contains(cursor)) {
            auto.shown = None;
        }
        if auto.dwell.observe(now, cursor) != Step::Probe {
            return;
        }

        let ctx = ScanContext { cursor, bounds: game.client_rect, ui_scale: game.ui_scale() };
        let mut t = ScanTimings::default();
        let found = match self.scanner.locate(&mut self.capturer, &ctx, ScanKind::Quick.order(), &mut t) {
            Ok(f) => f.filter(|f| f.text_rect.is_some()),
            Err(e) => {
                tracing::debug!("scan auto : {e}");
                None
            }
        };
        let Some(found) = found else {
            auto.dwell.probed(now, false);
            // Plus rien sous le curseur immobile : la carte reste un moment
            // (infobulle en train d'apparaître), puis disparaît.
            if let Some(shown) = auto.shown.as_mut().filter(|s| !s.manual) {
                let since = *shown.missing_since.get_or_insert(now);
                if now.duration_since(since) >= MISS_GRACE {
                    auto.shown = None;
                    if card_mode {
                        self.overlay.hide();
                    }
                }
            }
            return;
        };
        auto.dwell.probed(now, true);
        let signature = found.signature();
        if let Some(shown) = auto.shown.as_mut() {
            shown.missing_since = None;
            if shown.signature == signature {
                return; // déjà affiché
            }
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
        // En automatique, seulement les lectures sûres : jamais de carte
        // douteuse qui surgit sans avoir été demandée.
        let Some(ident) = ident.filter(|i| i.confidence == Confidence::High) else { return };
        // Même objet, retrouvé autrement (infobulle après le nom de l'icône) :
        // la carte ne bouge pas.
        if let Some(shown) = auto.shown.as_mut().filter(|s| s.item == ident.item_index) {
            shown.signature = signature;
            return;
        }
        let area = self.hover_area(found.target, found.anchor, cursor, ctx.ui_scale);
        self.present(&ident, found.target, found.anchor, Some(area), &ctx, true);
        auto.shown = Some(Shown { signature, area, item: ident.item_index, manual: false, missing_since: None });
        tracing::debug!(
            "scan auto : {:?} → {:.0} % | capture {:.0} ms ×{}, OCR {:.1} ms",
            found.target,
            ident.score * 100.0,
            t.capture.as_secs_f64() * 1000.0,
            t.captures,
            t.ocr.as_secs_f64() * 1000.0
        );
    }

    /// Zone de l'objet survolé : sa case, ou un disque autour du curseur pour
    /// une infobulle.
    fn hover_area(&self, target: Target, anchor: Rect, cursor: Point, ui_scale: f32) -> Rect {
        match target {
            Target::Cell => anchor,
            Target::Tooltip | Target::Inspect => {
                let r = (self.settings.overlay.hide_on_move_px.max(40) as f32 * ui_scale) as i32;
                Rect::new(cursor.x - r, cursor.y - r, cursor.x + r, cursor.y + r)
            }
        }
    }

    fn read_and_identify(&mut self, found: &Located, t: &mut ScanTimings) -> Option<Identification> {
        let reading = self.scanner.read(found, t).ok()?;
        let ident = self.identify(&reading);
        tracing::info!(
            "scan auto : {:?} « {} » → {}",
            reading.target,
            reading.text,
            ident
                .as_ref()
                .and_then(|i| self.catalogs.catalog().item(i.item_index).map(|it| it.display_name()))
                .unwrap_or_else(|| "inconnu".into())
        );
        ident
    }

    /// Affiche les prix de l'objet identifié (carte ou panneau) ; renvoie son
    /// nom.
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
        let summary = summarize(item, &catalog, &rules);
        let card = cards::price_card(&PriceInput {
            item,
            summary: &summary,
            ident,
            catalog: &catalog,
            fields: self.settings.overlay.fields,
            rules: &rules,
            labels: self.labels,
            now: ts_core::time::now_unix(),
        });
        let name = item.display_name();
        match self.settings.overlay.display {
            DisplayMode::Card => {
                let o = &self.settings.overlay;
                let side = if target == Target::Inspect { o.inspect_side } else { o.tooltip_side };
                // En automatique, la carte reste tant que le curseur est sur l'objet.
                let duration = if auto { Duration::from_secs(600) } else { Duration::from_millis(o.duration_ms) };
                let mut req = self.request(anchor, ctx.cursor, ctx.bounds, ctx.ui_scale, duration, side);
                if let Some(r) = keep_inside {
                    req.keep_inside = Some(inflate(r, (4.0 * ctx.ui_scale) as i32));
                    req.hide_on_move = None;
                }
                self.overlay.show(card, req);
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
        let card = cards::failure_card(failure, self.labels);
        let duration = Duration::from_millis(self.settings.overlay.error_duration_ms);
        if self.settings.overlay.display == DisplayMode::Panel && self.panel.visible {
            if let Some(req) = self.panel_request() {
                self.overlay.panel_flash(card, req, duration);
            }
            return;
        }
        let anchor = Rect::from_xywh(cursor.x - 4, cursor.y - 4, 8, 8);
        let req = self.request(anchor, cursor, bounds, ui_scale, duration, self.settings.overlay.tooltip_side);
        self.overlay.show(card, req);
    }

    /// Carte de démarrage (ou premier contenu du panneau).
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
        cards::ready_card(&ReadyInput {
            labels: self.labels,
            scan_key: self.labels.key(&s.hover.hotkey),
            quick_key: s.quick.enabled.then(|| self.labels.key(&s.quick.hotkey)),
            auto: s.auto.enabled,
            mode: self.settings.general.game_mode,
            game_language: self.locale,
            status: &self.catalogs.status(),
            warning: self.ocr_warning.as_deref(),
            now: ts_core::time::now_unix(),
            version: update::CURRENT,
            just_updated: self.just_updated,
        })
    }

    /// Zone du jeu (ou de l'écran sous le curseur) et son échelle d'UI.
    fn screen(&self) -> Option<(Rect, f32)> {
        match &self.game {
            Some(g) if !g.minimized => Some((g.client_rect, g.ui_scale())),
            _ => {
                let cursor = ts_platform::system::cursor_pos().unwrap_or(Point::new(0, 0));
                ts_platform::display::monitor_at(cursor).map(|m| (m.rect, ui_scale_for(m.rect.width(), m.rect.height())))
            }
        }
    }

    /// Notification brève, en bas à droite du jeu (ou dans le panneau).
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
            ShowRequest { anchor, bounds, scale, duration, hide_on_move: None, keep_inside: None, side: ts_overlay::Side::Above, gap: 0 },
        );
    }

    /// Aperçu demandé depuis la fenêtre de réglages.
    fn show_preview(&mut self) {
        let card =
            cards::sample_card(self.settings.overlay.fields, &self.settings.sell_rules(), self.labels, self.settings.general.game_mode);
        let Some((bounds, ui_scale)) = self.screen() else { return };
        match self.settings.overlay.display {
            DisplayMode::Card => {
                // Objet fictif de 2×1 cases au centre de l'écran du jeu.
                let c = bounds.center();
                let (w, h) = ((126.0 * ui_scale) as u32, (63.0 * ui_scale) as u32);
                let anchor = Rect::from_xywh(c.x - w as i32 / 2, c.y - h as i32 / 2, w, h);
                let req = self.request(anchor, c, bounds, ui_scale, PREVIEW_DURATION, self.settings.overlay.tooltip_side);
                self.overlay.show(card, ShowRequest { hide_on_move: None, ..req });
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
        Some(PanelRequest { bounds, scale: ui_scale * o.scale, x: o.panel.x, y: o.panel.y, locked: o.panel.locked })
    }

    /// Déverrouillé, le panneau rappelle comment le déplacer et le verrouiller.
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

    /// Le panneau n'est visible que par-dessus le jeu au premier plan (ou
    /// déverrouillé, pour le placer, ou pendant un aperçu).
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

    fn open_settings(&self) {
        let spawned = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--settings").spawn());
        if let Err(e) = spawned {
            tracing::warn!("fenêtre de réglages impossible ({e}) : ouverture du fichier");
            open_with("notepad.exe", &self.paths.config_file);
        }
    }

    /// Applique de nouveaux réglages sans redémarrer.
    fn apply(&mut self, new: Arc<Settings>) {
        let old = std::mem::replace(&mut self.settings, new.clone());
        if *old == *new {
            return;
        }
        let locale = new.general.game_language.resolve(self.detected_game_locale);
        let mode_changed = new.general.game_mode != old.general.game_mode;
        if mode_changed || locale != self.locale {
            self.data.set_target(new.general.game_mode, locale);
        }
        if locale != self.locale {
            match ts_scan::open_ocr(locale) {
                Ok(ocr) => {
                    tracing::info!("langue du jeu : {locale} ; OCR : {}", ocr.engine.language());
                    self.scanner = Scanner::new(ocr.engine, ScannerConfig::default());
                    self.ocr_warning = ocr.warning;
                }
                Err(e) => tracing::warn!("OCR inchangé : {e}"),
            }
            self.locale = locale;
        }
        if new.general.ui_language != old.general.ui_language {
            self.labels = labels::for_locale(new.general.ui_language.resolve(ts_platform::system::user_locale()));
        }
        if new.data.refresh_interval_secs != old.data.refresh_interval_secs {
            self.data.set_refresh_interval(Duration::from_secs(new.data.refresh_interval_secs));
        }
        if new.data.base_url != old.data.base_url || new.data.request_timeout_secs != old.data.request_timeout_secs {
            tracing::info!("source de données modifiée : prise en compte au prochain démarrage");
        }
        self.hotkeys.rebind(bindings(&new));

        // Scan automatique.
        let auto_changed = new.scan.auto != old.scan.auto;
        if auto_changed {
            if self.auto.take().is_some_and(|a| a.shown.is_some()) && new.overlay.display == DisplayMode::Card {
                self.overlay.hide();
            }
            self.auto = new.scan.auto.enabled.then(|| AutoScan::new(&new));
        }

        // Apparence et affichage.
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
            tracing::info!("mode : {}", new.general.game_mode);
            let card = Card::message(format!("{} : {}", self.labels.mode, new.general.game_mode.label()), None, ts_overlay::Tone::Normal);
            self.toast(card, Duration::from_millis(1500));
        }
        if new.scan.auto.enabled != old.scan.auto.enabled {
            tracing::info!("scan automatique : {}", self.labels.on_off(new.scan.auto.enabled));
            let card = Card::message(
                format!("{} : {}", self.labels.auto_scan, self.labels.on_off(new.scan.auto.enabled)),
                None,
                ts_overlay::Tone::Normal,
            );
            self.toast(card, Duration::from_millis(1500));
        }
    }

    /// Relit `config.toml` s'il a été modifié (à la main ou par les réglages).
    fn poll_config_file(&mut self) {
        let m = mtime(&self.paths.config_file);
        if m.is_some() && m != self.config_mtime {
            self.config_mtime = m;
            match self.store.reload() {
                Ok(_) => tracing::info!("configuration rechargée"),
                Err(e) => tracing::warn!("rechargement de la configuration impossible : {e}"),
            }
        }
    }

    fn refresh_tray(&mut self) {
        self.tray_refreshed = Instant::now();
        let l = self.labels;
        let s = &self.settings;
        let mode = s.general.game_mode;
        let status = self.catalogs.status();
        let tooltip = format!("Rublens · {} · {}", mode.label(), cards::data_line(l, &status, ts_core::time::now_unix()));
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
            item(menu::PVP, GameMode::Regular.label(), mode == GameMode::Regular),
            item(menu::PVE, GameMode::Pve.label(), mode == GameMode::Pve),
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

/// Raccourcis, enregistrés seulement quand c'est utile (jeu au premier plan
/// par défaut) pour ne pas confisquer F4 aux autres applications.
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
            (true, false) => match HotkeyListener::start(self.bindings.clone()) {
                Ok((listener, _)) => self.listener = Some(listener),
                Err(e) => tracing::warn!("raccourcis indisponibles : {e}"),
            },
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
    // scan.icon : phase 2 (reconnaissance d'icônes), pas encore lié.
    if let Some(h) = scan.toggle_game_mode {
        b.push((Action::ToggleMode, h));
    }
    if let Some(h) = scan.auto.toggle {
        b.push((Action::ToggleAuto, h));
    }
    b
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
        tracing::warn!("ouverture de {} impossible : {e}", path.display());
    }
}

/// Diagnostic sans affichage : configuration, jeu, données, OCR.
pub fn check(paths: &AppPaths) -> Result<()> {
    let (store, warnings) = ConfigStore::open(&paths.config_file).context("lecture de la configuration")?;
    let settings = store.get();
    println!("Configuration : {}", paths.config_file.display());
    for w in &warnings {
        println!("  ⚠ {w}");
    }
    let gs = ts_platform::game_settings::read();
    println!("Jeu : langue {:?}, affichage {:?}, résolution {:?}", gs.language.map(|l| l.code()), gs.fullscreen_mode, gs.resolution);
    match find_game_window() {
        Some(g) => println!("  fenêtre : {}x{}, échelle d'UI {:.3}", g.client_rect.width(), g.client_rect.height(), g.ui_scale()),
        None => println!("  fenêtre : jeu non lancé"),
    }
    let locale = settings.general.game_language.resolve(gs.language.or_else(ts_platform::system::user_locale));
    println!("Langue retenue : {locale} ; mode : {}", settings.general.game_mode);
    println!("OCR Windows installé pour : {:?}", WinOcr::available_languages());
    let ocr = ts_scan::open_ocr(locale).context("aucun moteur OCR Windows disponible")?;
    println!("  moteur retenu : {}", ocr.engine.language());
    if let Some(w) = &ocr.warning {
        println!("  ⚠ {w}");
    }
    let data = DataService::start(data_config(&settings, paths, locale));
    let status = data.store().status();
    println!("Données locales : {} objets ({:?})", status.items, status.origin);
    let s = &settings.scan;
    let opt = |h: Option<Hotkey>| h.map_or_else(|| "aucun".into(), |h| h.to_string());
    println!(
        "Raccourcis : scan {} ; lecture rapide {} ; inspection {} ; PvP/PvE {} ; scan auto {} ; seulement en jeu : {}",
        s.hover.hotkey,
        if s.quick.enabled { s.quick.hotkey.to_string() } else { "désactivée".into() },
        s.inspect.hotkey,
        opt(s.toggle_game_mode),
        opt(s.auto.toggle),
        s.hotkeys_only_in_game
    );
    println!("Scan automatique : {} ; affichage : {:?}", if s.auto.enabled { "activé" } else { "désactivé" }, settings.overlay.display);
    Ok(())
}

/// Aperçu hors écran de la carte d'un objet, avec les données locales.
pub fn preview(paths: &AppPaths, query: &str, out: &Path) -> Result<()> {
    let (store, _) = ConfigStore::open(&paths.config_file).context("lecture de la configuration")?;
    let settings = store.get();
    let gs = ts_platform::game_settings::read();
    let locale = settings.general.game_language.resolve(gs.language.or_else(ts_platform::system::user_locale));
    let labels = labels::for_locale(settings.general.ui_language.resolve(ts_platform::system::user_locale()));
    let data = DataService::start(data_config(&settings, paths, locale));
    let catalog = data.store().catalog();
    let ident =
        identify(&catalog, query, false, &MatchPolicy::default()).with_context(|| format!("aucun objet ne ressemble à « {query} »"))?;
    let item = catalog.item(ident.item_index).context("objet introuvable")?;
    let rules = settings.sell_rules();
    let summary = summarize(item, &catalog, &rules);
    let card = cards::price_card(&PriceInput {
        item,
        summary: &summary,
        ident: &ident,
        catalog: &catalog,
        fields: settings.overlay.fields,
        rules: &rules,
        labels,
        now: ts_core::time::now_unix(),
    });
    let scale = gs.resolution.map_or(1.0, |(w, h)| ui_scale_for(w, h)) * settings.overlay.scale;
    let (w, h, bgra) = ts_overlay::render_preview(&card, &style(&settings), scale)?;
    // Composé sur un fond sombre proche de l'inventaire du jeu.
    let px = ts_overlay::flatten(&bgra, [28, 28, 28]);
    ts_capture::Frame { width: w, height: h, origin: Point::new(0, 0), bgra: px }.save_png(out)?;
    println!("{} → {} ({w}x{h})", item.display_name(), out.display());
    Ok(())
}

/// Images de la documentation : cartes de vrais objets (prix locaux, textes
/// français, fond transparent) à l'échelle d'un écran 1440p.
pub fn readme_cards(paths: &AppPaths, dir: &Path, items: &[(&str, &str)]) -> Result<()> {
    let (store, _) = ConfigStore::open(&paths.config_file).context("lecture de la configuration")?;
    let mut settings = (*store.get()).clone();
    settings.sell = ts_config::SellSettings::default();
    settings.overlay.fields = ts_config::OverlayFields::default();
    let labels = labels::for_locale(Locale::Fr);
    let data = DataService::start(data_config(&settings, paths, Locale::En));
    let catalog = data.store().catalog();
    let rules = settings.sell_rules();
    for (query, file) in items {
        let ident = identify(&catalog, query, false, &MatchPolicy::default()).with_context(|| format!("« {query} » introuvable"))?;
        let item = catalog.item(ident.item_index).context("objet introuvable")?;
        let summary = summarize(item, &catalog, &rules);
        let card = cards::price_card(&PriceInput {
            item,
            summary: &summary,
            ident: &ident,
            catalog: &catalog,
            fields: settings.overlay.fields,
            rules: &rules,
            labels,
            now: ts_core::time::now_unix(),
        });
        save_card(&card, &style(&settings), &dir.join(file))?;
        println!("{} → {file}", item.display_name());
    }
    Ok(())
}

/// Carte en PNG avec transparence (alpha non prémultiplié).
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
