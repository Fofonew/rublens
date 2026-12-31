//! Settings window: `rublens --settings`, opened from the notification icon.
//!
//! Separate process: the interface (egui, OpenGL rendering) only exists while
//! the settings are open, so the application running in game stays light.
//! Each change is saved to `config.toml` (validated, atomic write) then
//! signaled to the application, which applies it at once. A card preview,
//! drawn by the same engine as the overlay, follows the settings.

use crate::app::{style, to_side};
use crate::cards;
use crate::labels;
use crate::theme::{self, color, size, space};
use crate::ui::{self, Icon, Tone};
use crate::ui_kit::event_hotkey;
use crate::window_place::PlaceKeeper;
use anyhow::{Result, anyhow};
use eframe::egui::{self, RichText, Vec2};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};
use ts_config::{AppPaths, ConfigStore, Density, DisplayMode, Hotkey, LanguageSetting, MAX_BAND_TEXT, MarkerStyle, Settings, Side};
use ts_core::progress::SeenTraders;
use ts_core::{AmmoVerdict, Catalog, FleaReference, GameMode, Locale, NeedMode};
use ts_data::{TrackerError, TrackerState};
use ts_overlay::{Card, external};

mod character;
mod shell;

/// Window title, in the interface language: the window is also found by it.
fn title(locale: Locale) -> &'static str {
    labels::for_locale(locale).settings_title
}

/// Smallest window: everything still fits.
const MIN_SIZE: [f32; 2] = [1120.0, 560.0];

/// Delay between the last change and the save.
const SAVE_DELAY: Duration = Duration::from_millis(250);
const FILE_POLL: Duration = Duration::from_secs(1);

const PREVIEW_WIDTH: std::ops::RangeInclusive<f32> = 320.0..=480.0;
const PREVIEW_DEFAULT: f32 = 400.0;
const NARROW: f32 = 1000.0;

/// Closes the open settings window, if there is one, and waits for its process
/// to end: it runs from the same executable, which an update replaces.
pub fn close_open(timeout: Duration) {
    for locale in crate::i18n::available() {
        if let Some(pid) = ts_platform::system::window_process(title(locale)) {
            ts_platform::system::close_windows_of(pid);
            ts_platform::system::wait_for_process(pid, timeout);
        }
    }
}

pub fn run(paths: AppPaths) -> Result<()> {
    let Some(_instance) = ts_platform::system::single_instance(&paths.lock_name("RublensSettings")) else {
        // The open window may use another language than the saved one.
        for locale in crate::i18n::available() {
            if ts_platform::system::focus_window(title(locale)) {
                break;
            }
        }
        return Ok(());
    };
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let locale = store.get().general.ui_language.resolve(ts_platform::system::user_locale());
    let mut place = PlaceKeeper::load(&paths.cache_dir, "settings");
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(title(locale))
            .with_icon(crate::ui_kit::window_icon())
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size(MIN_SIZE),
        ..Default::default()
    };
    eframe::run_native(
        title(locale),
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            place.restore(title(locale), &cc.egui_ctx);
            Ok(Box::new(Window { app: SettingsApp::new(store, paths, true), place }))
        }),
    )
    .map_err(|e| anyhow!("settings window: {e}"))
}

/// What the preview was made from: made again when any of it changes.
type Previewed = (Settings, Option<GameMode>, Option<ts_core::Progress>, AmmoVerdict, Option<Tab>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    /// The player, in the active mode. The others are shared by the modes.
    Character,
    Scan,
    Card,
    Content,
    Ammo,
    Map,
    Shortcuts,
    General,
}

impl Tab {
    /// In order, with the key of their name.
    const ALL: [(Tab, &str); 8] = [
        (Tab::Character, "tab_character"),
        (Tab::Scan, "tab_scan"),
        (Tab::Card, "tab_card"),
        (Tab::Content, "tab_content"),
        (Tab::Ammo, "tab_ammo"),
        (Tab::Map, "tab_map"),
        (Tab::Shortcuts, "tab_shortcuts"),
        (Tab::General, "tab_general"),
    ];

    fn name(self) -> &'static str {
        Tab::ALL.iter().find(|(tab, _)| *tab == self).map_or("", |(_, name)| name)
    }

    fn has_preview(self) -> bool {
        matches!(self, Tab::Character | Tab::Card | Tab::Content | Tab::Ammo)
    }

    fn needs_items(self) -> bool {
        matches!(self, Tab::Character | Tab::Content | Tab::Ammo)
    }
}

/// Shortcut being captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Hover,
    Quick,
    Inspect,
    ToggleMode,
    ToggleAuto,
    ToggleAmmo,
    ToggleMap,
    ToggleStash,
    SortStash,
    StashKeys,
    CopyPrice,
    OpenWiki,
    Report,
}

impl Slot {
    const ALL: [Slot; 13] = [
        Slot::Hover,
        Slot::Quick,
        Slot::Inspect,
        Slot::ToggleMode,
        Slot::ToggleAuto,
        Slot::ToggleAmmo,
        Slot::ToggleMap,
        Slot::ToggleStash,
        Slot::SortStash,
        Slot::StashKeys,
        Slot::CopyPrice,
        Slot::OpenWiki,
        Slot::Report,
    ];

    /// Name in [`Settings::duplicate_hotkeys`], and key of the name shown.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Slot::Hover => ("scan.hover", "hovered_item_tooltip"),
            Slot::Quick => ("scan.quick", "quick_read_short_name_on_the_icon"),
            Slot::Inspect => ("scan.inspect", "inspect_window"),
            Slot::ToggleMode => ("scan.toggle_game_mode", "switch_game_mode"),
            Slot::ToggleAuto => ("scan.auto.toggle", "automatic_scan_on_hover"),
            Slot::ToggleAmmo => ("ammo.toggle", "ammo_chart"),
            Slot::ToggleMap => ("map.toggle", "raid_map"),
            Slot::ToggleStash => ("stash.toggle", "stash_prices"),
            Slot::SortStash => ("stash.sort", "stash_sort"),
            Slot::StashKeys => ("stash.keys", "stash_keys"),
            Slot::CopyPrice => ("price_copy.hotkey", "price_copy"),
            Slot::OpenWiki => ("wiki.hotkey", "wiki"),
            Slot::Report => ("report.hotkey", "report_item"),
        }
    }
}

struct SettingsApp {
    store: ConfigStore,
    paths: AppPaths,
    saved: Settings,
    edit: Settings,
    changed_at: Option<Instant>,
    file_mtime: Option<SystemTime>,
    file_checked: Instant,
    tab: Tab,
    capture: Option<Slot>,
    capture_error: Option<String>,
    status: Option<(Tone, String, Instant)>,
    confirm_reset: bool,
    /// Game UI scale (resolution read from the game settings).
    game_scale: f32,
    game_size: (u32, u32),
    preview: Option<(egui::TextureHandle, (u32, u32))>,
    preview_of: Option<Previewed>,
    /// Band of the previewed round: the last one touched.
    band: AmmoVerdict,
    /// Items, loaded when the ammo tab opens.
    catalog: Option<Catalog>,
    items_reading: Option<(GameMode, Receiver<Result<Catalog, String>>)>,
    items_failed: bool,
    items_mode: GameMode,
    folders: Folders,
    preview_width: f32,
    /// Date of its file: the application refreshes it while this window is open.
    catalog_mtime: Option<SystemTime>,
    /// What the application last read from the tracker, in the current mode.
    tracker: TrackerState,
    /// Levels of the traders the game showed, in the current mode.
    seen_traders: SeenTraders,
    /// The same for every mode, in the order of `GameMode::ALL`.
    trackers: [TrackerState; 3],
    /// Token being typed, before it goes to its mode.
    new_token: String,
    /// Address of the relay while it is typed.
    relay: Option<String>,
    /// Address of the reports being typed.
    reports: Option<String>,
    /// What came of the last token entered, and whether it was taken.
    token_result: Option<(String, bool)>,
    /// Mode whose token goes at the next click.
    confirm_token: Option<GameMode>,
    /// Notify the running application (off in tests).
    notify: bool,
    /// Scroll to the Intelligence Center level once (from the warning).
    focus_ic: bool,
}

impl SettingsApp {
    fn new(store: ConfigStore, paths: AppPaths, notify: bool) -> Self {
        let saved = (*store.get()).clone();
        let trackers = GameMode::ALL.map(|m| tracker_state(&saved, &paths, m));
        let tracker = tracker_state(&saved, &paths, saved.general.game_mode);
        let seen_traders = crate::app::seen_traders(&saved, &paths);
        let res = ts_platform::game_settings::read().resolution.unwrap_or((2560, 1440));
        let items_mode = saved.general.game_mode;
        let preview_width = Layout::load(&paths).preview;
        let mut app = SettingsApp {
            file_mtime: mtime(&paths.config_file),
            store,
            paths,
            edit: saved.clone(),
            saved,
            changed_at: None,
            file_checked: Instant::now(),
            tab: Tab::Scan,
            focus_ic: false,
            capture: None,
            capture_error: None,
            status: None,
            confirm_reset: false,
            game_scale: ts_platform::game::ui_scale_for(res.0, res.1),
            game_size: res,
            preview: None,
            preview_of: None,
            band: AmmoVerdict::Rare,
            catalog: None,
            items_reading: None,
            items_failed: false,
            items_mode,
            folders: Folders::default(),
            preview_width,
            catalog_mtime: None,
            tracker,
            seen_traders,
            trackers,
            new_token: String::new(),
            relay: None,
            reports: None,
            token_result: None,
            confirm_token: None,
            notify,
        };
        // First things first.
        if !app.resolved().advice_available() {
            app.tab = Tab::Character;
        }
        app
    }

    /// Language of the interface.
    fn ui_locale(&self) -> Locale {
        self.edit.general.ui_language.resolve(ts_platform::system::user_locale())
    }

    fn texts(&self) -> &'static crate::i18n::Texts {
        crate::i18n::texts(self.ui_locale())
    }

    /// Interface text `settings.<key>` in the interface language.
    fn t(&self, key: &str) -> &'static str {
        self.texts().get(&format!("settings.{key}"))
    }

    fn say(&mut self, tone: Tone, msg: impl Into<String>) {
        self.status = Some((tone, msg.into(), Instant::now()));
    }

    fn update(&mut self, ui: &egui::Ui) {
        self.handle_capture(ui);
        self.follow_items(ui.ctx());
        if matches!(self.tab, Tab::Map | Tab::General) {
            self.folders.follow(&self.edit);
        }
        if self.tab.has_preview() {
            self.refresh_preview(ui.ctx());
        }
    }

    fn follow_items(&mut self, ctx: &egui::Context) {
        let mode = self.edit.general.game_mode;
        if let Some((of, read)) = self.items_reading.as_ref().and_then(|(of, r)| Some((*of, r.try_recv().ok()?))) {
            self.items_reading = None;
            if of == mode {
                self.take_items(read);
            }
        }
        if self.items_mode != mode {
            self.items_mode = mode;
            self.items_failed = false;
        }
        if self.catalog.as_ref().is_some_and(|c| c.mode() != mode) {
            self.catalog = None;
        }
        if self.tab.needs_items() && self.catalog.is_none() && !self.items_failed {
            self.read_items(ctx);
        }
    }

    fn read_items(&mut self, ctx: &egui::Context) {
        if self.items_reading.is_some() {
            return;
        }
        self.catalog_mtime = self.items_mtime();
        let (settings, paths) = (self.edit.clone(), self.paths.clone());
        let read = move || crate::ammo_ui::local_catalog(&settings, &paths).map_err(|e| format!("{e:#}"));
        if !self.notify {
            self.take_items(read());
            return;
        }
        let (tx, rx) = channel();
        self.items_reading = Some((self.edit.general.game_mode, rx));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read());
            ctx.request_repaint();
        });
    }

    fn take_items(&mut self, read: Result<Catalog, String>) {
        match read {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                self.items_failed = false;
            }
            Err(e) => {
                tracing::warn!("settings items: {e}");
                self.items_failed = true;
            }
        }
        self.preview_of = None;
    }

    /// Saves after a short delay without changes, then notifies the running
    /// application.
    fn autosave(&mut self, ctx: &egui::Context) {
        if self.edit != self.saved {
            let at = *self.changed_at.get_or_insert_with(Instant::now);
            if at.elapsed() < SAVE_DELAY {
                ctx.request_repaint_after(SAVE_DELAY);
                return;
            }
            self.save_now();
        }
        self.changed_at = None;
        // File changed elsewhere (application, editor): reload it if nothing
        // is pending here.
        if self.file_checked.elapsed() >= FILE_POLL {
            self.file_checked = Instant::now();
            if (self.catalog.is_some() || self.items_failed) && self.catalog_mtime != self.items_mtime() {
                self.read_items(ctx);
            }
            let m = mtime(&self.paths.config_file);
            if m != self.file_mtime {
                self.file_mtime = m;
                if let Ok(s) = self.store.reload() {
                    self.saved = (*s).clone();
                    self.edit = self.saved.clone();
                }
            }
            // After the file: the mode may have changed with it.
            self.read_trackers();
        }
        ctx.request_repaint_after(FILE_POLL);
    }

    fn save_now(&mut self) {
        // The application or the map may have written since the last read: only
        // what was changed here goes over it.
        if mtime(&self.paths.config_file) != self.file_mtime
            && let Ok(disk) = self.store.reload()
        {
            self.edit = merged(&self.saved, &self.edit, &disk);
        }
        let edit = self.edit.clone();
        match self.store.update(move |s| *s = edit) {
            Ok(s) => {
                self.saved = (*s).clone();
                // Values corrected by the validation: take them back.
                self.edit = self.saved.clone();
                self.file_mtime = mtime(&self.paths.config_file);
                let running = self.notify && ts_overlay::notify_running(external::CONFIG_CHANGED);
                let msg = if running { "saved_and_applied" } else { "saved_rublens_is_not_running_applied" };
                self.say(Tone::Success, self.t(msg));
            }
            Err(e) => self.say(Tone::Error, labels::for_locale(self.ui_locale()).pair(self.t("save_failed"), &e.to_string())),
        }
        self.changed_at = None;
    }

    fn handle_capture(&mut self, ui: &egui::Ui) {
        let Some(slot) = self.capture else { return };
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            if matches!(ev, egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }) {
                self.capture = None;
                self.capture_error = None;
                return;
            }
            let Some(hk) = event_hotkey(&ev) else { continue };
            // A plain left or right click would trigger a scan on every click.
            if hk.modifiers.is_empty() && matches!(hk.key.vk(), 0x01 | 0x02) {
                self.capture_error = Some(self.t("a_plain_click_is_not_allowed_add").into());
                continue;
            }
            self.set_hotkey(slot, Some(hk));
            self.capture = None;
            self.capture_error = None;
            return;
        }
    }

    /// Shortcut button: click it, then press the wanted combination.
    fn hotkey_button(&mut self, ui: &mut egui::Ui, slot: Slot) {
        let l = labels::for_locale(self.ui_locale());
        let waiting = self.capture == Some(slot);
        let text = if waiting {
            RichText::new(self.t("press_a_key_esc_cancel")).color(color::ACCENT)
        } else {
            RichText::new(self.hotkey(slot).map_or_else(|| self.t("none").to_owned(), |h| l.key(&h))).strong()
        };
        // "Click" sense only: the capture reads the following clicks.
        if ui.add(egui::Button::new(text).min_size(Vec2::new(size::FIELD, size::CONTROL))).clicked() && !waiting {
            self.capture = Some(slot);
            self.capture_error = None;
        }
    }

    fn hotkey(&self, slot: Slot) -> Option<Hotkey> {
        let s = &self.edit;
        match slot {
            Slot::Hover => Some(s.scan.hover.hotkey),
            Slot::Quick => Some(s.scan.quick.hotkey),
            Slot::Inspect => Some(s.scan.inspect.hotkey),
            Slot::ToggleMode => s.scan.toggle_game_mode,
            Slot::ToggleAuto => s.scan.auto.toggle,
            Slot::ToggleAmmo => s.ammo.toggle,
            Slot::ToggleMap => s.map.toggle,
            Slot::ToggleStash => s.stash.toggle,
            Slot::SortStash => s.stash.sort,
            Slot::StashKeys => s.stash.keys,
            Slot::CopyPrice => s.price_copy.hotkey,
            Slot::OpenWiki => s.wiki.hotkey,
            Slot::Report => s.report.hotkey,
        }
    }

    fn set_hotkey(&mut self, slot: Slot, hk: Option<Hotkey>) {
        let s = &mut self.edit;
        let always = match slot {
            Slot::Hover => &mut s.scan.hover.hotkey,
            Slot::Quick => &mut s.scan.quick.hotkey,
            Slot::Inspect => &mut s.scan.inspect.hotkey,
            Slot::ToggleMode => return s.scan.toggle_game_mode = hk,
            Slot::ToggleAuto => return s.scan.auto.toggle = hk,
            Slot::ToggleAmmo => return s.ammo.toggle = hk,
            Slot::ToggleMap => return s.map.toggle = hk,
            Slot::ToggleStash => return s.stash.toggle = hk,
            Slot::SortStash => return s.stash.sort = hk,
            Slot::StashKeys => return s.stash.keys = hk,
            Slot::CopyPrice => return s.price_copy.hotkey = hk,
            Slot::OpenWiki => return s.wiki.hotkey = hk,
            Slot::Report => return s.report.hotkey = hk,
        };
        // These are turned off with their checkbox.
        if let Some(hk) = hk {
            *always = hk;
        }
    }

    /// Row of a shortcut: its name, its key, and what is wrong with it.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, slot: Slot, help: Option<&str>) {
        let (id, key) = slot.names();
        let label = self.t(key);
        let scan = &mut self.edit.scan;
        let enabled = match slot {
            Slot::Hover => Some(&mut scan.hover.enabled),
            Slot::Quick => Some(&mut scan.quick.enabled),
            Slot::Inspect => Some(&mut scan.inspect.enabled),
            _ => None,
        };
        let optional = enabled.is_none();
        ui.horizontal(|ui| {
            match enabled {
                Some(on) => ui::switch(ui, on, label),
                None => ui.label(label),
            };
            if let Some(help) = help {
                ui::help(ui, help);
            }
        });
        ui.horizontal(|ui| {
            self.hotkey_button(ui, slot);
            if optional && self.hotkey(slot).is_some() && ui::icon_button(ui, Icon::Close, self.t("no_shortcut")).clicked() {
                self.set_hotkey(slot, None);
            }
        });
        ui.end_row();
        if self.capture == Some(slot)
            && let Some(error) = &self.capture_error
        {
            ui.label("");
            ui::status(ui, Tone::Warning, error);
            ui.end_row();
        }
        let l = labels::for_locale(self.ui_locale());
        for (a, b, hk) in self.edit.duplicate_hotkeys() {
            let other = if a == id { b } else { a };
            if a != id && b != id {
                continue;
            }
            let other = Slot::ALL.iter().find(|s| s.names().0 == other).map_or(other, |s| self.t(s.names().1));
            ui.label("");
            ui::status(ui, Tone::Warning, &self.t("shortcut_shared").replace("{key}", &l.key(&hk)).replace("{other}", other));
            ui.end_row();
        }
    }

    fn tab_scan(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, self.t("automatic_scan_on_hover"));
        ui::hint(ui, self.t("when_the_cursor_rests_on_an_item_the"));
        let label = self.t("enabled_2");
        ui::switch(ui, &mut self.edit.scan.auto.enabled, label);
        ui.add_space(space::S);
        ui.add_enabled_ui(self.edit.scan.auto.enabled, |ui| {
            grid(ui, "auto", |ui| {
                ui.label(self.t("delay_before_reading"));
                ui.add(ui::Slider::new(&mut self.edit.scan.auto.rest_ms, 0..=1000, " ms"));
                ui.end_row();
                ui.label(self.t("read"));
                let icon_label = self.t("the_icon_short_name_fastest");
                let tooltip_label = self.t("the_game_tooltip_equipment_slots");
                ui.vertical(|ui| {
                    let a = &mut self.edit.scan.auto;
                    let (icon, tooltip) = (a.icon_name, a.tooltip);
                    // At least one source stays on.
                    ui::switch_if(ui, tooltip, &mut a.icon_name, icon_label);
                    ui::switch_if(ui, icon, &mut a.tooltip, tooltip_label);
                });
                ui.end_row();
                label_help(ui, self.t("inspect_windows"), self.t("inspect_on_open_hint"));
                let label = self.t("inspect_on_open");
                ui::switch(ui, &mut self.edit.scan.auto.inspect, label);
                ui.end_row();
                ui.label(self.t("reading"));
                let label = self.t("loading_bar_on_the_item");
                ui::switch(ui, &mut self.edit.scan.auto.progress, label);
                ui.end_row();
            });
        });

        ui::section(ui, self.t("doubtful_names"));
        ui::hint(ui, self.t("a_shared_or_misread_short_name_is"));
        let label = self.t("compare_icons_tarkov_dev_cached");
        ui::switch(ui, &mut self.edit.scan.icons.enabled, label);
    }

    fn tab_shortcuts(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, self.t("keys_read"));
        grid(ui, "keys_read", |ui| {
            self.hotkey_row(ui, Slot::Quick, Some(self.t("reads_the_name_printed_at_the_top")));
            self.hotkey_row(ui, Slot::Hover, Some(self.t("hover_hint")));
            self.hotkey_row(ui, Slot::Inspect, None);
        });
        ui::section(ui, self.t("keys_show"));
        grid(ui, "keys_show", |ui| {
            self.hotkey_row(ui, Slot::ToggleAmmo, None);
            self.hotkey_row(ui, Slot::ToggleMap, Some(self.t("map_key_hint")));
            self.hotkey_row(ui, Slot::ToggleStash, Some(self.t("stash_prices_hint")));
            self.hotkey_row(ui, Slot::SortStash, Some(self.t("stash_sort_hint")));
            self.hotkey_row(ui, Slot::StashKeys, Some(self.t("stash_keys_hint")));
            self.hotkey_row(ui, Slot::OpenWiki, Some(self.t("wiki_hint")));
            label_help(ui, self.t("wiki_quest_language"), self.t("wiki_quest_language_hint"));
            let auto = self.t("same_as_rublens");
            language_combo(ui, "wiki_lang", &mut self.edit.wiki.quest_language, auto, &crate::i18n::available());
            ui.end_row();
        });
        ui::section(ui, self.t("keys_offer"));
        grid(ui, "keys_offer", |ui| {
            self.hotkey_row(ui, Slot::CopyPrice, Some(self.t("price_copy_hint")));
            label_help(ui, self.t("price_copy_step"), self.t("price_copy_step_hint"));
            ui.add(egui::DragValue::new(&mut self.edit.price_copy.step).range(0..=100_000).speed(10.0).suffix(" ₽"));
            ui.end_row();
        });
        ui::section(ui, self.t("keys_report"));
        grid(ui, "keys_report", |ui| {
            self.hotkey_row(ui, Slot::Report, Some(self.t("report_item_hint")));
            label_help(ui, self.t("report_address"), self.t("report_address_hint"));
            let mut text = self.reports.take().unwrap_or_else(|| self.edit.report.url.clone());
            let field = ui.add(ui::field(&mut text));
            if field.lost_focus() {
                self.edit.report.url = text;
                self.edit.validate();
            } else if field.has_focus() {
                self.reports = Some(text);
            }
            ui.end_row();
        });
        ui::section(ui, self.t("keys_toggle"));
        grid(ui, "keys_toggle", |ui| {
            self.hotkey_row(ui, Slot::ToggleAuto, None);
            self.hotkey_row(ui, Slot::ToggleMode, None);
        });
        ui.add_space(space::S);
        let label = self.t("keys_active_only_while_the_game_is");
        ui::switch(ui, &mut self.edit.scan.hotkeys_only_in_game, label);
    }

    fn tab_card(&mut self, ui: &mut egui::Ui) {
        let comma = labels::for_locale(self.ui_locale()).decimal_comma;
        ui::section(ui, self.t("where_to_show_prices"));
        let label = self.t("card_next_to_the_item");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Card, label);
        let label = self.t("fixed_panel_placed_where_you_want");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Panel, label);

        ui::section(ui, self.t("position"));
        if self.edit.overlay.display == DisplayMode::Card {
            grid(ui, "card", |ui| {
                ui.label(self.t("side_item_or_tooltip"));
                self.side_combo(ui, "tooltip_side", true);
                ui.end_row();
                ui.label(self.t("side_inspect_window"));
                self.side_combo(ui, "inspect_side", false);
                ui.end_row();
                ui.label(self.t("gap"));
                ui.add(ui::Slider::new(&mut self.edit.overlay.gap_px, 0..=40, " px"));
                ui.end_row();
            });
            ui::section(ui, self.t("card_goes"));
            ui::hint(ui, self.t("card_goes_hint"));
            grid(ui, "card_goes", |ui| {
                ui.label(self.t("display_time"));
                secs_slider(ui, &mut self.edit.overlay.duration_ms, 0.5..=20.0, comma);
                ui.end_row();
                label_help(ui, self.t("hide_when_the_cursor_moves_away_by"), self.t("1080p_pixels_0_never"));
                ui.add(ui::Slider::new(&mut self.edit.overlay.hide_on_move_px, 0..=600, " px"));
                ui.end_row();
                label_help(ui, self.t("tooltip_card_hide_at"), self.t("cursor_distance_in_1080p_pixels_the"));
                ui.add(ui::Slider::new(&mut self.edit.scan.auto.leave_px, 16..=400, " px"));
                ui.end_row();
            });
        } else {
            ui::hint(ui, self.t("move_the_panel_in_the_preview_on_the"));
            let mut unlocked = !self.edit.overlay.panel.locked;
            if ui::switch(ui, &mut unlocked, self.t("movable_with_the_mouse_in_game")).changed() {
                self.edit.overlay.panel.locked = !unlocked;
            }
            ui.add_space(space::S);
            grid(ui, "panel", |ui| {
                ui.label(self.t("corner"));
                ui.horizontal(|ui| {
                    for (label, x, y) in [("↖", 0.015, 0.02), ("↗", 0.985, 0.02), ("↙", 0.015, 0.98), ("↘", 0.985, 0.98), ("→", 0.985, 0.5)]
                    {
                        if ui::button(ui, label).clicked() {
                            self.edit.overlay.panel.x = x;
                            self.edit.overlay.panel.y = y;
                        }
                    }
                });
                ui.end_row();
                ui.label(self.t("horizontal"));
                pct_slider(ui, &mut self.edit.overlay.panel.x, 0..=100);
                ui.end_row();
                ui.label(self.t("vertical"));
                pct_slider(ui, &mut self.edit.overlay.panel.y, 0..=100);
                ui.end_row();
            });
        }

        ui::section(ui, self.t("look"));
        grid(ui, "look", |ui| {
            label_help(ui, self.t("size"), self.t("on_top_of_the_game_ui_scale"));
            pct_slider(ui, &mut self.edit.overlay.scale, 50..=300);
            ui.end_row();
            ui.label(self.t("background_opacity"));
            pct_slider(ui, &mut self.edit.overlay.opacity, 20..=100);
            ui.end_row();
            ui.label(self.t("spacing"));
            ui.horizontal(|ui| {
                let label = self.t("comfortable");
                ui.radio_value(&mut self.edit.overlay.density, Density::Comfortable, label);
                let label = self.t("compact");
                ui.radio_value(&mut self.edit.overlay.density, Density::Compact, label);
            });
            ui.end_row();
            ui.label(self.t("font"));
            // Other installed fonts can be set in config.toml.
            let current = self.edit.overlay.font_family.clone();
            ui::select(ui, "font", &current, |ui| {
                for f in ["Segoe UI", "Segoe UI Semibold", "Bahnschrift", "Arial", "Verdana", "Tahoma", "Consolas"] {
                    ui.selectable_value(&mut self.edit.overlay.font_family, f.to_owned(), f);
                }
            });
            ui.end_row();
        });

        ui::section(ui, self.t("messages"));
        grid(ui, "msg", |ui| {
            ui.label(self.t("failure_message_time"));
            secs_slider(ui, &mut self.edit.overlay.error_duration_ms, 0.3..=10.0, comma);
            ui.end_row();
            label_help(ui, self.t("screenshots"), self.t("keeps_reads_from_seeing_the_card"));
            let label = self.t("hide_the_card_from_captures");
            ui::switch(ui, &mut self.edit.overlay.hide_from_captures, label);
            ui.end_row();
        });
    }

    fn side_combo(&mut self, ui: &mut egui::Ui, id: &str, tooltip: bool) {
        let names = [
            (Side::Above, self.t("above")),
            (Side::Below, self.t("below")),
            (Side::Left, self.t("left")),
            (Side::Right, self.t("right")),
            (Side::Beside, self.t("left_or_right_most_room_at_the_top")),
        ];
        let value = if tooltip { &mut self.edit.overlay.tooltip_side } else { &mut self.edit.overlay.inspect_side };
        let current = names.iter().find(|(s, _)| s == value).map_or("", |(_, n)| *n);
        ui::select(ui, id, current, |ui| {
            for (s, n) in names {
                ui.selectable_value(value, s, n);
            }
        });
    }

    fn tab_content(&mut self, ui: &mut egui::Ui) {
        let l = labels::for_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let s = self.resolved();
        let available = s.advice_available();

        ui::section(ui, t("rows_shown"));
        let f = &mut self.edit.overlay.fields;
        ui::switch_if(ui, available, &mut f.advice, t("advice_sell_on_the_flea_or_to_a"));
        if !available {
            ui.indent("advice_off", |ui| ui::hint(ui, t("set_the_intelligence_center_level")));
        }
        ui::switch(ui, &mut f.flea_recent, t("recent_flea_price"));
        ui::switch(ui, &mut f.avg24h, t("24_h_average"));
        ui::switch(ui, &mut f.change_48h, t("48_h_trend"));
        ui::switch(ui, &mut f.best_trader, t("best_trader"));
        ui::switch(ui, &mut f.per_slot, t("price_per_slot"));
        ui::switch(ui, &mut f.flea_fee, t("flea_fee"));
        ui::switch(ui, &mut f.subtitle, t("subtitle_short_name_size_mode"));
        ui::switch(ui, &mut f.freshness, t("price_age"));

        ui::section(ui, t("flea_or_trader"));
        ui::hint(ui, t("the_flea_is_advised_when_after_the"));
        grid(ui, "sell", |ui| {
            ui.label(t("flea_pays_at_least"));
            let mut pct = self.edit.sell.min_gain_percent.round() as u32;
            if ui.add(ui::Slider::new(&mut pct, 0..=100, " %").typed_up_to(1000)).changed() {
                self.edit.sell.min_gain_percent = pct.min(1000) as f32;
            }
            ui.end_row();
            label_help(ui, t("and_at_least"), t("0_no_minimum"));
            ui.add(egui::DragValue::new(&mut self.edit.sell.min_gain_rub).range(0..=10_000_000).speed(250.0).suffix(" ₽"));
            ui.end_row();
            ui.label(t("flea_price_used"));
            let refs = [
                (FleaReference::Last, t("last_low_price_recent")),
                (FleaReference::Average, t("24_h_average")),
                (FleaReference::Lowest, t("the_lower_of_both_cautious")),
            ];
            let current = refs.iter().find(|(r, _)| *r == self.edit.sell.flea_reference).map_or("", |(_, n)| *n);
            ui::select(ui, "flea_ref", current, |ui| {
                for (r, n) in refs {
                    ui.selectable_value(&mut self.edit.sell.flea_reference, r, n);
                }
            });
            ui.end_row();
            let ic3 = s.fees.intel_center_level.is_some_and(|l| l >= 3);
            label_help(ui, t("level_3_reduction"), t("fee_computed_with_the_game_formula"));
            ui.horizontal(|ui| {
                ui.add_enabled(ic3, ui::Slider::new(&mut self.edit.fees.intel_center_discount_percent, 0..=100, " %"));
                if ic3 {
                    let total = f64::from(self.edit.fees.intel_center_discount_percent)
                        * (1.0 + f64::from(s.character().hideout_management_level) * 0.01);
                    let total = decimals(total, l.decimal_comma);
                    ui.label(t("effective_reduction").replace("{}", &total));
                }
            });
            ui.end_row();
        });

        ui::section(ui, t("needs_title"));
        ui::hint(ui, t("needs_hint"));
        let mode = self.edit.general.game_mode;
        let shared = &mut self.edit.needs;
        let needs = &mut self.edit.progress.mode_mut(mode).needs;
        grid(ui, "needs", |ui| {
            for (name, value) in [(l.need_hideout, &mut needs.hideout), (l.need_quests, &mut needs.quests)] {
                ui.label(format!("{name} ({})", l.game_mode(mode)));
                ui.horizontal(|ui| {
                    ui.selectable_value(value, NeedMode::Tracker, t("needs_tracker")).on_hover_text(t("needs_tracker_hint"));
                    ui.selectable_value(value, NeedMode::Always, t("needs_always")).on_hover_text(t("needs_always_hint"));
                    ui.selectable_value(value, NeedMode::Off, t("needs_off"));
                });
                ui.end_row();
            }
        });
        let shown = needs.hideout != NeedMode::Off || needs.quests != NeedMode::Off;
        let follows = needs.hideout == NeedMode::Tracker || needs.quests == NeedMode::Tracker;
        if follows && self.tracker.progress.is_none() {
            ui::hint(ui, t("needs_no_tracker"));
        }
        ui.horizontal(|ui| {
            ui::switch_if(ui, shown, &mut shared.found_in_raid, t("needs_fir"));
            ui::help(ui, t("needs_fir_hint"));
        });
        ui.horizontal(|ui| {
            ui::switch_if(ui, follows, &mut shared.band, t("needs_band"));
            ui::help(ui, t("needs_band_hint"));
        });
        ui.add_enabled_ui(shown, |ui| {
            grid(ui, "needs_lines", |ui| {
                ui.label(t("needs_lines"));
                ui.add(ui::Slider::new(&mut shared.lines, ts_config::settings::NEED_LINES, ""));
                ui.end_row();
            });
        });

        ui::section(ui, t("stash_prices"));
        ui::hint(ui, t("stash_prices_hint"));
        grid(ui, "stash", |ui| {
            ui.label(t("stash_size"));
            pct_slider(ui, &mut self.edit.stash.size, 70..=160);
            ui.end_row();
        });
        ui::switch_if(ui, shown, &mut shared.labels, t("needs_labels"));
        let judged = self.edit.overlay.fields.ammo_keep;
        ui::switch_if(ui, judged, &mut self.edit.overlay.ammo.labels, t("band_labels"));
        ui::section(ui, t("stash_sort"));
        ui::hint(ui, t("stash_sort_hint"));
        ui::switch(ui, &mut self.edit.stash.sell_mods, t("stash_sell_mods"));
        ui::switch(ui, &mut self.edit.stash.remember, t("stash_remember"));
        ui::hint(ui, t("stash_remember_hint"));
    }

    /// Settings in use: the edited ones, completed by the tracker.
    fn resolved(&self) -> Settings {
        self.edit.with_progress(self.tracker.progress.as_ref())
    }

    fn items_mtime(&self) -> Option<SystemTime> {
        mtime(&self.paths.cache_dir.join(ts_data::ResourceKey::Items(self.edit.general.game_mode).file_name()))
    }

    fn tab_ammo(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, self.t("keep_title"));
        ui::hint(ui, self.t("keep_hint"));
        let tracked = self.tracker.progress.as_ref();
        if self.catalog.as_ref().is_some_and(|c| crate::app::buyer(&self.edit, c, tracked, &self.seen_traders).is_none()) {
            if ui::notice(ui, Tone::Warning, self.t("ammo_no_trader_level"), Some(self.t("set_it"))) {
                self.open(Tab::Character);
            }
            ui.add_space(space::S);
        }
        let label = self.t("keep_show");
        ui::switch(ui, &mut self.edit.overlay.fields.ammo_keep, label);
        self.ammo_bands(ui);

        ui::section(ui, self.t("ammo_chart"));
        grid(ui, "ammo", |ui| {
            label_help(ui, self.t("ammo_size"), self.t("ammo_size_hint"));
            pct_slider(ui, &mut self.edit.ammo.size, 40..=100);
            ui.end_row();
        });
    }

    fn tab_map(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, self.t("raid_map"));
        ui::hint(ui, self.t("raid_map_hint"));
        let texts = self.texts();
        for (text, on) in [
            (texts.get("settings.map_auto_open"), &mut self.edit.map.auto_open),
            (texts.get("settings.map_overview"), &mut self.edit.map.overview),
            (texts.get("settings.map_on_top"), &mut self.edit.map.on_top),
            (texts.get("settings.map_follow"), &mut self.edit.map.follow),
            (texts.get("settings.map_zoom"), &mut self.edit.map.zoom),
            (texts.get("settings.map_place_names"), &mut self.edit.map.place_names),
            (texts.get("settings.map_path"), &mut self.edit.map.path),
        ] {
            ui::switch(ui, on, text);
        }
        ui::switch(ui, &mut self.edit.map.standard_window, texts.get("settings.map_standard_window"));
        ui::hint(ui, self.t("map_standard_window_hint"));
        ui::switch(ui, &mut self.edit.map.alt_tab, texts.get("settings.map_alt_tab"));
        ui::hint(ui, self.t("map_alt_tab_hint"));
        ui::switch(ui, &mut self.edit.map.purge_screenshots, texts.get("settings.map_purge"));
        ui::hint(ui, self.t("map_purge_hint"));
        ui.add_space(space::S);
        grid(ui, "map", |ui| {
            ui.label(self.t("map_marker_size"));
            pct_slider(ui, &mut self.edit.map.marker_size, 60..=200);
            ui.end_row();
            ui.label(self.t("map_marker_style"));
            ui.horizontal(|ui| {
                for (style, key) in [(MarkerStyle::Shapes, "map_style_shapes"), (MarkerStyle::Icons, "map_style_icons")] {
                    let text = self.t(key);
                    ui.selectable_value(&mut self.edit.map.marker_style, style, text);
                }
            });
            ui.end_row();
            label_help(ui, self.t("map_window"), self.t("map_window_hint"));
            let label = self.t("map_window_reset");
            if ui.add_enabled(self.edit.map.window.is_some(), ui::Button::new(label)).clicked() {
                self.edit.map.window = None;
            }
            ui.end_row();
            label_help(ui, self.t("map_screenshots"), self.t("map_screenshots_hint"));
            let auto = self.t("map_automatic");
            let dir = &mut self.edit.map.screenshots_dir;
            ui.add(ui::field(dir).hint_text(auto));
            let missing = self.folders.screenshots_missing;
            ui.end_row();
            if missing {
                ui.label("");
                ui::status(ui, Tone::Warning, self.t("folder_missing"));
                ui.end_row();
            }
        });

        ui::section(ui, self.t("map_squad"));
        ui::hint(ui, self.t("map_squad_hint"));
        grid(ui, "squad", |ui| {
            label_help(ui, self.t("map_relay"), self.t("map_relay_hint"));
            let mut text = self.relay.take().unwrap_or_else(|| self.edit.map.squad.relay_url.clone());
            let field = ui.add(ui::field(&mut text));
            // Taken once typed: half an address is not one.
            if field.lost_focus() {
                self.edit.map.squad.relay_url = text;
                self.edit.validate();
            } else if field.has_focus() {
                self.relay = Some(text);
            }
            ui.end_row();
        });
    }

    /// What the card says of a round: its bands, their texts, and the rows.
    fn ammo_bands(&mut self, ui: &mut egui::Ui) {
        let l = labels::for_locale(self.ui_locale());
        let names = [self.t("band_rare"), self.t("band_best"), self.t("band_skip")];
        let seller = self.t("band_seller");
        let (penetration, neighbors) = (self.t("band_penetration"), self.t("band_neighbors"));
        let text_hint = self.t("band_text_hint");
        let enabled = self.edit.overlay.fields.ammo_keep;
        let ammo = &mut self.edit.overlay.ammo;
        let band = &mut self.band;
        ui.add_enabled_ui(enabled, |ui| {
            egui::Grid::new("ammo_bands").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                let bands = [
                    (&mut ammo.rare, AmmoVerdict::Rare, l.ammo_keep_rare),
                    (&mut ammo.best, AmmoVerdict::BestOnSale, l.ammo_keep_best),
                    (&mut ammo.skip, AmmoVerdict::Ordinary, l.ammo_skip),
                ];
                for ((b, verdict, default), name) in bands.into_iter().zip(names) {
                    let check = ui::switch(ui, &mut b.show, name);
                    let field = egui::TextEdit::singleline(&mut b.text).hint_text(default).char_limit(MAX_BAND_TEXT).desired_width(330.0);
                    let field = ui.add_enabled(b.show, field).on_hover_text(text_hint);
                    if check.changed() || field.has_focus() {
                        *band = verdict;
                    }
                    ui.end_row();
                }
            });
            ui::switch(ui, &mut ammo.penetration, penetration);
            ui::switch_if(ui, ammo.penetration, &mut ammo.neighbors, neighbors);
            ui::switch(ui, &mut ammo.seller, seller);
        });
        ui.add_space(space::S);
    }

    fn read_trackers(&mut self) {
        self.trackers = GameMode::ALL.map(|m| tracker_state(&self.edit, &self.paths, m));
        self.tracker = tracker_state(&self.edit, &self.paths, self.edit.general.game_mode);
        self.seen_traders = crate::app::seen_traders(&self.edit, &self.paths);
    }

    /// Gives the typed token to its mode.
    fn take_token(&mut self) {
        let token = std::mem::take(&mut self.new_token);
        self.confirm_token = None;
        self.token_result = Some(match ts_config::Secret::mode_of(&token) {
            Some(mode) => {
                self.edit.progress.mode_mut(mode).token.0 = token.trim().to_owned();
                self.read_trackers();
                (self.t("token_added").replace("{}", labels::for_locale(self.ui_locale()).game_mode(mode)), true)
            }
            None => (self.t("token_unknown").to_owned(), false),
        });
    }

    /// State of the token of a mode, and whether it is fine. `None` without a
    /// token.
    fn tracker_status(&self, mode: GameMode) -> Option<(String, bool)> {
        let token = &self.edit.progress.mode(mode).token;
        if token.0.is_empty() {
            return None;
        }
        if token.token_for(mode).is_none() {
            return Some((self.t("tracker_wrong_token").replace("{}", labels::for_locale(self.ui_locale()).game_mode(mode)), false));
        }
        let index = GameMode::ALL.iter().position(|&m| m == mode)?;
        let state = &self.trackers[index];
        Some(match (state.error, state.read_at) {
            (Some(TrackerError::Token), _) => (self.t("tracker_refused").to_owned(), false),
            (Some(TrackerError::Quota), _) => (self.t("tracker_quota").to_owned(), false),
            (Some(TrackerError::Unavailable), _) => (self.t("tracker_unavailable").to_owned(), false),
            (None, Some(at)) => {
                let l = labels::for_locale(self.ui_locale());
                (self.t("tracker_read").replace("{}", &l.elapsed(at, ts_core::time::now_unix())), true)
            }
            (None, None) => (self.t("tracker_waiting").to_owned(), false),
        })
    }

    /// The preview of these tabs shows a real item.
    fn real_preview(&self) -> bool {
        matches!(self.tab, Tab::Ammo | Tab::Content | Tab::Character)
    }

    /// A real item for the preview: a round with the band being edited in the
    /// ammo tab, else an item needed in the hideout and for quests.
    fn preview_real(&self) -> Option<Card> {
        let catalog = self.catalog.as_ref().filter(|_| self.real_preview())?;
        let s = self.resolved();
        let progress = self.tracker.progress.as_ref();
        let buyer = crate::app::buyer(&s, catalog, progress, &self.seen_traders);
        let item = if self.tab == Tab::Ammo {
            let rounds =
                || ts_core::ammo::rounds(catalog.items()).filter(|(_, a)| a.caliber == PREVIEW_CALIBER).map(|(i, a)| (i, a.penetration));
            let fits = |i: &ts_core::Item| crate::app::verdict(i, catalog, buyer.as_ref()).is_some_and(|v| v.verdict == self.band);
            rounds().filter(|(i, _)| fits(i)).max_by_key(|(_, pen)| *pen).or_else(|| rounds().next())?.0
        } else {
            let icons = |i: &ts_core::Item| crate::app::wanted(&i.id, catalog, &s, progress).icons().len();
            // The usual example, unless the player is done with it.
            let kinds = [s.character().needs.hideout, s.character().needs.quests].iter().filter(|&&m| m != ts_core::NeedMode::Off).count();
            let usual = catalog.items().iter().find(|i| i.normalized_name == PREVIEW_NEEDED);
            usual.filter(|i| icons(i) == kinds).or_else(|| catalog.items().iter().max_by_key(|i| icons(i)))?
        };
        let item_index = catalog.items().iter().position(|i| i.id == item.id)?;
        let rules = s.sell_rules();
        Some(cards::price_card(&cards::PriceInput {
            item,
            summary: &ts_core::pricing::summarize(item, catalog, &rules, buyer.as_ref()),
            ident: &ts_scan::Identification {
                item_index,
                score: 1.0,
                confidence: ts_scan::Confidence::High,
                doubt: None,
                alternatives: vec![],
            },
            catalog,
            fields: s.effective_fields(),
            rules: &rules,
            ammo: crate::app::verdict(item, catalog, buyer.as_ref()),
            ammo_sure: true,
            ammo_card: &s.overlay.ammo,
            wanted: &crate::app::wanted(&item.id, catalog, &s, progress),
            labels: labels::for_locale(self.ui_locale()),
            now: ts_core::time::now_unix(),
        }))
    }

    fn tab_general(&mut self, ui: &mut egui::Ui) {
        ui::section(ui, self.t("languages"));
        grid(ui, "languages", |ui| {
            ui.label(self.t("rublens_language"));
            let auto = self.t("automatic_windows");
            language_combo(ui, "ui_lang", &mut self.edit.general.ui_language, auto, &crate::i18n::available());
            ui.end_row();
            ui.label(self.t("game_language"));
            let auto = self.t("automatic_game_settings");
            language_combo(ui, "game_lang", &mut self.edit.general.game_language, auto, &Locale::ALL);
            ui.end_row();
        });

        ui::section(ui, self.t("prices"));
        grid(ui, "prices", |ui| {
            ui.label(self.t("price_refresh"));
            let mut min = (self.edit.data.refresh_interval_secs / 60) as u32;
            if ui.add(ui::Slider::new(&mut min, 1..=60, " min")).changed() {
                self.edit.data.refresh_interval_secs = u64::from(min) * 60;
            }
            ui.end_row();
        });

        ui::section(ui, self.t("updates"));
        ui.horizontal(|ui| {
            ui.label(format!("{} {}", self.t("installed_version"), crate::update::CURRENT));
            if ui::button(ui, self.t("check_now")).clicked() {
                if self.notify && ts_overlay::notify_running(external::CHECK_UPDATE) {
                    self.say(Tone::Info, self.t("check_started_the_result_shows_on"));
                } else {
                    self.say(Tone::Warning, self.t("rublens_is_not_running"));
                }
            }
        });
        let label = self.t("check_automatically");
        ui::switch(ui, &mut self.edit.update.check, label);
        ui.add_enabled_ui(self.edit.update.check, |ui| {
            ui.indent("update", |ui| {
                ui.horizontal(|ui| {
                    ui.label(self.t("every"));
                    ui.add(ui::Slider::new(&mut self.edit.update.interval_hours, 1..=48, " h"));
                });
                let label = self.t("update_at_next_start");
                ui::switch(ui, &mut self.edit.update.auto_install, label);
            });
        });

        ui::section(ui, self.t("files"));
        grid(ui, "game_dir", |ui| {
            label_help(ui, self.t("game_dir"), self.t("game_dir_hint"));
            let auto = self.t("map_automatic");
            let dir = &mut self.edit.general.game_dir;
            ui.add(ui::field(dir).hint_text(auto));
            let wrong = self.folders.game_dir_wrong;
            ui.end_row();
            if wrong {
                ui.label("");
                ui::status(ui, Tone::Warning, self.t("game_dir_wrong"));
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            if ui::button(ui, self.t("open_config_toml")).clicked() {
                crate::app::open_with("notepad.exe", &self.paths.config_file);
            }
            if ui::button(ui, self.t("logs_folder")).clicked() {
                crate::app::open_with("explorer.exe", &self.paths.logs_dir);
            }
        });

        ui::section(ui, self.t("reset"));
        ui::hint(ui, self.t("reset_hint"));
        ui.horizontal(|ui| {
            if !self.confirm_reset {
                self.confirm_reset = ui::button(ui, self.t("reset_all_settings")).clicked();
                return;
            }
            if ui::button(ui, self.t("confirm_reset_everything")).clicked() {
                self.reset();
            }
            if ui::button(ui, self.t("cancel")).clicked() {
                self.confirm_reset = false;
            }
        });
    }

    /// Back to the default settings. What describes the player is not a
    /// preference: the tokens, levels and quests stay, with the active mode.
    fn reset(&mut self) {
        let old = std::mem::take(&mut self.edit);
        self.edit.general.game_mode = old.general.game_mode;
        for mode in GameMode::ALL {
            let needs = self.edit.progress.mode(mode).needs;
            *self.edit.progress.mode_mut(mode) = ts_config::ModeProgress { needs, ..old.progress.mode(mode).clone() };
        }
        // Leaving the squad is done from the map.
        let relay_url = std::mem::take(&mut self.edit.map.squad.relay_url);
        self.edit.map.squad = ts_config::settings::SquadSettings { relay_url, ..old.map.squad };
        self.confirm_reset = false;
    }

    /// Goes to a tab. What waited for a second click or a key there is dropped.
    fn open(&mut self, tab: Tab) {
        self.tab = tab;
        self.confirm_reset = false;
        self.confirm_token = None;
        self.capture = None;
        self.capture_error = None;
    }

    /// Sample card shown in the preview, with the rows the game would show.
    fn preview_card(&self) -> Card {
        let l = labels::for_locale(self.ui_locale());
        let s = self.resolved();
        let mut card =
            self.preview_real().unwrap_or_else(|| cards::sample_card(s.effective_fields(), &s.sell_rules(), l, s.general.game_mode));
        if self.edit.overlay.display == DisplayMode::Panel && !self.edit.overlay.panel.locked {
            card.footer = Some(format!("{}\n{}", card.footer.take().unwrap_or_default(), l.panel_hint).trim().to_owned());
        }
        card
    }

    fn refresh_preview(&mut self, ctx: &egui::Context) {
        let mode = self.catalog.as_ref().filter(|_| self.real_preview()).map(|c| c.mode());
        let shown = (self.edit.clone(), mode, self.tracker.progress.clone(), self.band, self.real_preview().then_some(self.tab));
        if self.preview_of.as_ref() == Some(&shown) {
            return;
        }
        self.preview_of = Some(shown);
        let card = self.preview_card();
        let scale = self.game_scale * self.edit.overlay.scale;
        let Ok((w, h, bgra)) = ts_overlay::render_preview(&card, &style(&self.edit), scale) else { return };
        let rgba: Vec<u8> = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba);
        match &mut self.preview {
            Some((tex, size)) => {
                tex.set(image, egui::TextureOptions::LINEAR);
                *size = (w, h);
            }
            None => self.preview = Some((ctx.load_texture("preview", image, egui::TextureOptions::LINEAR), (w, h))),
        }
    }
}

#[derive(Default)]
struct Folders {
    seen: Option<(String, String, Instant)>,
    screenshots_missing: bool,
    game_dir_wrong: bool,
}

impl Folders {
    fn follow(&mut self, s: &Settings) {
        use ts_platform::game_logs::{logs_in, typed_dir};
        let (screenshots, game) = (&s.map.screenshots_dir, &s.general.game_dir);
        if self.seen.as_ref().is_some_and(|(a, b, at)| a == screenshots && b == game && at.elapsed() < FILE_POLL) {
            return;
        }
        self.screenshots_missing = typed_dir(screenshots).is_some_and(|d| !d.is_dir());
        self.game_dir_wrong = typed_dir(game).is_some() && logs_in(game).is_none();
        self.seen = Some((screenshots.clone(), game.clone(), Instant::now()));
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Layout {
    preview: f32,
}

impl Layout {
    fn file(paths: &AppPaths) -> std::path::PathBuf {
        paths.cache_dir.join("settings-layout.json")
    }

    fn load(paths: &AppPaths) -> Layout {
        let read = std::fs::read(Self::file(paths)).ok().and_then(|b| serde_json::from_slice::<Layout>(&b).ok());
        let preview = read.map_or(PREVIEW_DEFAULT, |l| l.preview.clamp(*PREVIEW_WIDTH.start(), *PREVIEW_WIDTH.end()));
        Layout { preview }
    }

    fn save(&self, paths: &AppPaths) {
        let written = serde_json::to_vec(self).map_err(std::io::Error::other).and_then(|b| std::fs::write(Self::file(paths), b));
        if let Err(e) = written {
            tracing::warn!("settings layout not saved: {e}");
        }
    }
}

/// The window: draws the settings, and keeps its place.
struct Window {
    app: SettingsApp,
    place: PlaceKeeper,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.draw(ui);
        self.place.update(ui.ctx());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.place.save();
        Layout { preview: self.app.preview_width }.save(&self.app.paths);
    }
}

impl SettingsApp {
    /// The first answer for the token of this mode is still to come.
    fn waits_for_tracker(&self) -> bool {
        let mode = self.edit.general.game_mode;
        let token = self.edit.progress.mode(mode).token.token_for(mode).is_some();
        token && self.tracker.read_at.is_none() && self.tracker.error.is_none()
    }
}

/// Page where the player creates a token.
const TRACKER_PAGE: &str = "https://tarkovtracker.org/settings#api";
/// Caliber of the round shown in the preview.
const PREVIEW_CALIBER: &str = "Caliber556x45NATO";
/// Item shown in the preview of the tracker tab.
const PREVIEW_NEEDED: &str = "spark-plug";

fn tracker_state(s: &Settings, paths: &AppPaths, mode: GameMode) -> TrackerState {
    TrackerState::load(&paths.cache_dir, mode, s.progress.mode(mode).token.token_for(mode))
}

type Offer<'a> = (&'a ts_core::Item, &'a ts_core::AmmoOffer);

/// Every offer of a trader for a round.
fn ammo_offers(catalog: &Catalog) -> Vec<Offer<'_>> {
    ts_core::ammo::rounds(catalog.items()).flat_map(|(i, a)| a.offers.iter().map(move |o| (i, o))).collect()
}

/// Quest that unlocks rounds.
struct QuestRounds {
    quest: String,
    name: Option<String>,
    /// Trader, level and rounds, for display.
    rounds: String,
    /// Address of its wiki page.
    page: Option<String>,
}

/// "?" icon that names a quest when hovered, with a link to its wiki page.
/// True when the page is asked for, with the link or the icon.
fn quest_help(ui: &mut egui::Ui, title: &str, link: Option<&str>) -> bool {
    let mut asked = false;
    let icon = ui::help_mark(ui);
    // The tooltip stays while the pointer goes to its link.
    let icon = icon.on_hover_ui(|ui| {
        ui.label(RichText::new(title).strong());
        if let Some(link) = link {
            asked = ui.link(link).clicked();
        }
    });
    asked || (link.is_some() && icon.clicked())
}

/// Quests that unlock rounds, by trader.
fn quest_rounds(catalog: &Catalog, offers: &[Offer]) -> Vec<QuestRounds> {
    let mut quests: std::collections::BTreeMap<_, (Option<&str>, Vec<String>)> = Default::default();
    for (item, offer) in offers {
        let Some(quest) = &offer.quest else { continue };
        let trader = catalog.trader_by_id(&offer.trader_id).map_or("?", |t| t.display_name());
        let caliber = item.ammo.as_ref().map_or("", |a| ts_core::ammo::caliber_label(&a.caliber));
        let (name, rounds) = quests.entry((trader, offer.level, quest.as_str())).or_default();
        *name = offer.quest_name.as_deref();
        rounds.push(format!("{caliber} {}", item.short_name));
    }
    quests
        .into_iter()
        .map(|((trader, level, quest), (name, rounds))| QuestRounds {
            quest: quest.to_owned(),
            name: name.map(str::to_owned),
            page: catalog.needs().quests().iter().find(|q| q.id == quest).and_then(ts_core::wiki::quest_url),
            rounds: format!("{trader} {level} · {}", rounds.join(", ")),
        })
        .collect()
}

/// `disk`, with what changed from `base` to `edit`.
fn merged(base: &Settings, edit: &Settings, disk: &Settings) -> Settings {
    use toml::{Table, Value};
    fn merge(base: &Table, edit: &Table, disk: &mut Table) {
        for key in base.keys().chain(edit.keys()) {
            match (base.get(key), edit.get(key)) {
                (b, e) if b == e => {}
                (_, None) => {
                    disk.remove(key);
                }
                (Some(Value::Table(b)), Some(Value::Table(e))) if disk.get(key).is_some_and(Value::is_table) => {
                    if let Some(Value::Table(d)) = disk.get_mut(key) {
                        merge(b, e, d);
                    }
                }
                (_, Some(e)) => {
                    disk.insert(key.clone(), e.clone());
                }
            }
        }
    }
    let table = |s: &Settings| Table::try_from(s);
    let (Ok(base), Ok(changed), Ok(mut out)) = (table(base), table(edit), table(disk)) else { return edit.clone() };
    merge(&base, &changed, &mut out);
    out.try_into().unwrap_or_else(|_| edit.clone())
}

/// Settings one under the other: a label, then its control.
fn grid(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).min_col_width(size::LABEL).spacing([space::L, space::S]).show(ui, rows);
}

fn label_help(ui: &mut egui::Ui, label: &str, help: &str) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui::help(ui, help);
    });
}

/// An automatic value, or one set by hand. Only the latter stands out.
fn choice<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut Option<T>, auto: &str, values: &[(T, String)]) {
    const AUTOMATIC: f32 = 160.0;
    let mut items = vec![ui::Segment::new(auto, value.is_none()).automatic(AUTOMATIC)];
    items.extend(values.iter().map(|(v, name)| ui::Segment::new(name, *value == Some(*v))));
    if let Some(i) = ui::segments(ui, &items) {
        *value = i.checked_sub(1).map(|i| values[i].0);
    }
}

fn decimals(v: f64, comma: bool) -> String {
    let text = format!("{v:.1}");
    if comma { text.replace('.', ",") } else { text }
}

/// Duration in seconds, stored in milliseconds.
fn secs_slider(ui: &mut egui::Ui, ms: &mut u64, range: std::ops::RangeInclusive<f64>, comma: bool) {
    let mut secs = *ms as f64 / 1000.0;
    let slider = ui::Slider::new(&mut secs, range, " s").decimal(0.1, comma);
    if ui.add(slider).changed() {
        *ms = (secs * 1000.0).round() as u64;
    }
}

fn pct_slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<u32>) {
    let mut pct = (*v * 100.0).round() as u32;
    if ui.add(ui::Slider::new(&mut pct, range, " %")).changed() {
        *v = pct as f32 / 100.0;
    }
}

fn language_combo(ui: &mut egui::Ui, id: &str, value: &mut LanguageSetting, auto: &str, choices: &[Locale]) {
    let current = match value {
        LanguageSetting::Auto => auto.to_owned(),
        LanguageSetting::Fixed(l) => l.native_name().to_owned(),
    };
    ui::select(ui, id, &current, |ui| {
        ui.selectable_value(value, LanguageSetting::Auto, auto);
        for &l in choices {
            ui.selectable_value(value, LanguageSetting::Fixed(l), l.native_name());
        }
    });
}

fn mtime(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Documentation images: the settings window, tab by tab, rendered off screen
/// (nothing is shown).
pub fn readme_shots(dir: &std::path::Path) -> Result<()> {
    shots(dir, Some(3), Locale::En, "")
}

/// Size of the documentation images, at twice the size of the window.
const WINDOW: (u32, u32) = (2120, 1520);

/// Renders the character and card tabs into `dir`, offscreen.
fn shots(dir: &std::path::Path, intel_center_level: Option<u8>, ui: Locale, prefix: &str) -> Result<()> {
    shots_of(
        dir,
        intel_center_level,
        ui,
        prefix,
        WINDOW,
        &[(Tab::Character, DisplayMode::Card, "settings-character.png"), (Tab::Card, DisplayMode::Panel, "settings-card.png")],
    )
}

fn shots_of(
    dir: &std::path::Path,
    intel_center_level: Option<u8>,
    ui: Locale,
    prefix: &str,
    size: (u32, u32),
    shots: &[(Tab, DisplayMode, &str)],
) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("ts-readme-{prefix}{}", std::process::id()));
    let paths = AppPaths::under(&tmp, true);
    paths.ensure_dirs()?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let mut app = SettingsApp::new(store, paths, false);
    app.edit.general.ui_language = LanguageSetting::Fixed(ui);
    app.edit.progress.pvp.intel_center_level = intel_center_level;
    if intel_center_level.is_none() {
        app.edit.general.game_dir = "Z:/missing".into();
    }
    app.edit.progress.pvp.hideout_management_level = 20;
    if intel_center_level.is_some() {
        app.edit.progress.pvp.traders = [("prapor", 3), ("peacekeeper", 3), ("jaeger", 2)].map(|(t, l)| (t.to_owned(), l)).into();
    } else {
        // Shows the settings that need a token, and the warning without one.
        app.edit.progress.season.token.0 = "SZN_demo".into();
    }
    app.edit.scan.auto.enabled = true;
    // Fixed reference screen: the images do not depend on the machine, and stay
    // sharp on a high-density screen.
    app.game_size = (3840, 2160);
    app.game_scale = 2.0;
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut snap = crate::snapshot::Snapshot::new(ctx);
    for &(tab, display, file) in shots {
        app.tab = tab;
        app.edit.overlay.display = display;
        // Demo settings treated as saved: nothing is written and the status
        // bar stays neutral.
        app.saved = app.edit.clone();
        app.changed_at = None;
        app.status = None;
        let canvas = snap.render(size, 2.0, color::WINDOW, |ui| app.draw(ui));
        let frame =
            ts_capture::Frame { width: canvas.width, height: canvas.height, origin: ts_platform::Point::new(0, 0), bgra: canvas.to_bgra() };
        frame.save_png(&dir.join(format!("{prefix}{file}")))?;
        println!("settings → {prefix}{file}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offscreen render for review: `RUBLENS_SHOTS=<dir> cargo test -p rublens
    /// review_shots -- --ignored`. Level unset, so the warning shows.
    #[test]
    fn the_preview_has_no_advice_until_the_level_is_set() {
        let tmp = TempDir::new("preview-advice");
        let paths = AppPaths::under(&tmp.0, true);
        paths.ensure_dirs().unwrap();
        let (store, _) = ConfigStore::open(&paths.config_file).unwrap();
        let mut app = SettingsApp::new(store, paths, false);
        app.edit.general.ui_language = LanguageSetting::Fixed(Locale::En);
        app.edit.progress.pvp.intel_center_level = None;
        assert!(app.preview_card().rows.iter().all(|r| r.label != "Sell"));
        app.edit.progress.pvp.intel_center_level = Some(1);
        assert!(app.preview_card().rows.iter().any(|r| r.label == "Sell"));
        // The level of another character does not count.
        app.edit.general.game_mode = GameMode::Season;
        assert!(app.preview_card().rows.iter().all(|r| r.label != "Sell"));
    }

    #[test]
    #[ignore = "writes images for a manual review"]
    fn review_shots_fr() {
        review(None, Locale::Fr, "fr-");
    }

    #[test]
    #[ignore = "writes images for a manual review"]
    fn review_shots_en() {
        review(Some(2), Locale::En, "en-");
    }

    fn review(intel_center_level: Option<u8>, ui: Locale, prefix: &str) {
        let dir = std::path::PathBuf::from(std::env::var("RUBLENS_SHOTS").expect("RUBLENS_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        let all = [
            (Tab::Character, DisplayMode::Card, "character.png"),
            (Tab::Scan, DisplayMode::Card, "scan.png"),
            (Tab::Card, DisplayMode::Card, "card.png"),
            (Tab::Card, DisplayMode::Panel, "panel.png"),
            (Tab::Content, DisplayMode::Card, "content.png"),
            (Tab::Ammo, DisplayMode::Card, "ammo.png"),
            (Tab::Map, DisplayMode::Card, "map.png"),
            (Tab::Shortcuts, DisplayMode::Card, "shortcuts.png"),
            (Tab::General, DisplayMode::Card, "general.png"),
        ];
        // Whole tabs, without scrolling, then the smallest window.
        shots_of(&dir, intel_center_level, ui, prefix, (2480, 2300), &all).unwrap();
        shots_of(&dir, intel_center_level, ui, &format!("{prefix}small-"), (2240, 1120), &all).unwrap();
    }

    #[test]
    fn a_save_keeps_what_the_map_wrote_meanwhile() {
        let base = Settings::default();
        let (mut edit, mut disk) = (base.clone(), base.clone());
        edit.map.marker_size = 1.5;
        edit.ammo.toggle = None;
        disk.map.squad.code.0 = "CODE".into();
        disk.map.layers = vec!["boss".into()];
        disk.map.window = Some(ts_config::WindowPlace { x: 1, y: 2, width: 300, height: 300 });
        disk.general.game_mode = GameMode::Pve;
        let s = merged(&base, &edit, &disk);
        let mut expected = disk.clone();
        (expected.map.marker_size, expected.ammo.toggle) = (1.5, None);
        assert_eq!(s, expected);
        // The window forgets the place of the map: it goes.
        let mut back = s.clone();
        back.map.window = None;
        assert_eq!(merged(&s, &back, &s).map.window, None);
    }

    /// Temporary folder owned by the test, removed at the end.
    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("ts-settings-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app(dir: &std::path::Path) -> SettingsApp {
        let paths = AppPaths::under(dir, true);
        paths.ensure_dirs().unwrap();
        let (store, _) = ConfigStore::open(&paths.config_file).unwrap();
        SettingsApp::new(store, paths, false)
    }

    fn frame(ctx: &egui::Context, app: &mut SettingsApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1060.0, 720.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.draw(ui));
        out.textures_delta.clear();
    }

    /// Every symbol written in this window (₽, arrows, pictograms) must exist
    /// in its fonts, otherwise it shows as an empty square.
    #[test]
    fn every_symbol_of_the_window_has_a_glyph() {
        let source = include_str!("settings_ui.rs");
        let mut symbols: Vec<char> = source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::chars)
            .filter(|&c| c as u32 >= 0x2000 && !c.is_alphanumeric())
            .collect();
        symbols.sort_unstable();
        symbols.dedup();
        assert!(symbols.contains(&'₽') && symbols.contains(&'↖'), "the symbol search finds nothing: {symbols:?}");
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for family in [egui::FontId::proportional(14.0), egui::FontId::monospace(14.0)] {
                let missing: String = symbols.iter().filter(|&&c| !ui.fonts_mut(|f| f.has_glyph(&family, c))).collect();
                assert!(missing.is_empty(), "no glyph for {family:?}: {missing}");
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn every_tab_draws_with_a_preview() {
        let dir = TempDir::new("tabs");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        for (tab, _) in Tab::ALL {
            app.tab = tab;
            for display in [DisplayMode::Card, DisplayMode::Panel] {
                app.edit.overlay.display = display;
                frame(&ctx, &mut app, vec![]);
            }
        }
        let (_, (w, h)) = app.preview.as_ref().expect("preview drawn");
        assert!(*w > 100 && *h > 60, "{w}x{h}");
    }

    #[test]
    fn the_ammo_tab_marks_a_round_once_a_trader_level_is_known() {
        let dir = TempDir::new("ammo");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        app.tab = Tab::Ammo;
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.preview_card().banner, None);
        app.edit.progress.pvp.traders.insert("peacekeeper".into(), 2);
        assert!(matches!(app.preview_card().banner, Some((ts_overlay::Mark::Rare, _))));
        // The preview follows the band being edited.
        app.band = AmmoVerdict::Ordinary;
        app.edit.overlay.ammo.skip.text = "Sell it".into();
        assert_eq!(app.preview_card().banner, Some((ts_overlay::Mark::Skip, "Sell it".into())));
        app.band = AmmoVerdict::Rare;
        let catalog = app.catalog.as_ref().unwrap();
        let offers = ammo_offers(catalog);
        let quests = quest_rounds(catalog, &offers);
        assert!(!quests.is_empty() && quests.iter().all(|q| q.name.is_some() && q.page.is_some() && !q.rounds.contains('?')));

        // A token put in the wrong mode by hand is explained, not sent.
        assert_eq!(app.tracker_status(GameMode::Regular), None);
        app.edit.progress.pvp.token.0 = "PVE_x".into();
        assert!(app.tracker_status(GameMode::Regular).unwrap().0.contains("PvP"));
    }

    #[test]
    fn the_levels_the_game_showed_are_used() {
        let dir = TempDir::new("seen");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        app.tab = Tab::Ammo;
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.preview_card().banner, None);
        let peacekeeper = app.catalog.as_ref().unwrap().traders().iter().find(|t| t.normalized_name == "peacekeeper").unwrap().id.clone();
        std::fs::create_dir_all(&app.paths.cache_dir).unwrap();
        std::fs::write(app.paths.cache_dir.join("traders-pvp.json"), format!("{{\"{peacekeeper}\": 2}}")).unwrap();
        app.read_trackers();
        assert!(matches!(app.preview_card().banner, Some((ts_overlay::Mark::Rare, _))));
        // Turned off: only what is set here counts.
        app.edit.progress.read_traders = false;
        app.read_trackers();
        assert_eq!(app.preview_card().banner, None);
    }

    #[test]
    fn a_pasted_token_goes_to_its_mode() {
        let dir = TempDir::new("tokens");
        let mut app = app(dir.path());
        let paste = |app: &mut SettingsApp, text: &str| {
            app.new_token = text.into();
            app.take_token();
            assert!(app.new_token.is_empty());
            app.token_result.as_ref().unwrap().1
        };
        // Whatever the active mode.
        assert!(paste(&mut app, " SZN_abc\n") && paste(&mut app, "PVP_abc"));
        let tokens = |app: &SettingsApp| GameMode::ALL.map(|m| app.edit.progress.mode(m).token.0.clone());
        assert_eq!(tokens(&app), ["PVP_abc", "", "SZN_abc"]);
        assert!(!paste(&mut app, "something else"));
        assert_eq!(tokens(&app), ["PVP_abc", "", "SZN_abc"], "nothing lost");
        // Each mode tells its own state.
        let status = GameMode::ALL.map(|m| app.tracker_status(m).map(|(text, _)| text));
        let waiting = Some(app.t("tracker_waiting").to_owned());
        assert_eq!(status, [waiting.clone(), None, waiting]);
    }

    #[test]
    fn every_trader_whose_price_depends_on_the_level_can_be_set() {
        let dir = TempDir::new("levels");
        let mut app = app(dir.path());
        app.read_items(&egui::Context::default());
        let catalog = app.catalog.as_ref().unwrap();
        let names: Vec<_> = catalog.traders().iter().filter(|t| t.pays_by_level()).map(|t| t.normalized_name.as_str()).collect();
        for trader in ["prapor", "therapist", "skier", "peacekeeper", "mechanic", "ragman", "jaeger", "ref"] {
            assert!(names.contains(&trader), "{trader} missing from {names:?}");
        }
        // None of those who sell rounds is left out.
        let sellers = ammo_offers(catalog);
        assert!(sellers.iter().all(|(_, o)| catalog.trader_by_id(&o.trader_id).is_some_and(|t| t.pays_by_level())));
    }

    #[test]
    fn changes_are_saved_after_a_pause() {
        let dir = TempDir::new("save");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        app.edit.scan.auto.enabled = true;
        app.edit.overlay.display = DisplayMode::Panel;
        frame(&ctx, &mut app, vec![]);
        std::thread::sleep(SAVE_DELAY + Duration::from_millis(50));
        frame(&ctx, &mut app, vec![]);
        let (store, _) = ConfigStore::open(&app.paths.config_file).unwrap();
        let saved = store.get();
        assert!(saved.scan.auto.enabled);
        assert_eq!(saved.overlay.display, DisplayMode::Panel);
    }

    /// The application follows the game while a change waits here.
    #[test]
    fn a_save_keeps_the_mode_picked_in_the_game() {
        let dir = TempDir::new("mode");
        let mut app = app(dir.path());
        app.edit.progress.pvp.traders.insert("mechanic".into(), 2);
        let (other, _) = ConfigStore::open(&app.paths.config_file).unwrap();
        other.update(|s| s.general.game_mode = GameMode::Season).unwrap();
        app.file_mtime = None;
        app.save_now();
        assert_eq!((app.edit.general.game_mode, app.edit.progress.pvp.traders["mechanic"]), (GameMode::Season, 2));
        // A mode picked here wins.
        app.edit.general.game_mode = GameMode::Pve;
        other.update(|s| s.general.game_mode = GameMode::Regular).unwrap();
        app.file_mtime = None;
        app.save_now();
        assert_eq!(app.store.get().general.game_mode, GameMode::Pve);
    }

    /// The link must be reachable: the tooltip stays while the pointer goes
    /// from the icon to it.
    #[test]
    fn the_help_of_a_quest_leads_to_its_page() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut time = 0.0;
        let mut run = |events: Vec<egui::Event>| {
            time += 0.1;
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 400.0)));
            let input = egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() };
            let mut asked = false;
            let mut out = ctx.run_ui(input, |ui| asked = quest_help(ui, "Quest: Test", Some("Wiki page")));
            out.textures_delta.clear();
            let at = |text: &str| {
                out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
                    _ => None,
                })
            };
            (asked, at("?"), at("Wiki page"))
        };
        let icon = run(vec![]).1.expect("icon");
        assert_eq!(run(vec![]).2, None, "nothing until hovered");
        run(vec![egui::Event::PointerMoved(icon)]);
        let mut link = None;
        for _ in 0..15 {
            link = run(vec![]).2;
        }
        let link = link.expect("tooltip with its link");
        for step in 1..=10 {
            run(vec![egui::Event::PointerMoved(icon + (link - icon) * (step as f32 / 10.0))]);
        }
        for _ in 0..10 {
            assert!(run(vec![]).2.is_some(), "the tooltip went away before the click");
        }
        let button = |pressed| egui::Event::PointerButton {
            pos: link,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (down, up) = (run(vec![button(true)]).0, run(vec![button(false)]).0);
        assert!(!down && up, "one page per click");
    }

    #[test]
    fn a_reset_keeps_the_player() {
        let dir = TempDir::new("reset");
        let mut app = app(dir.path());
        app.edit.general.game_mode = GameMode::Season;
        app.edit.overlay.scale = 2.0;
        app.edit.progress.refresh_interval_secs = 1200;
        app.edit.progress.season.token.0 = "SZN_abc".into();
        app.edit.progress.season.traders.insert("mechanic".into(), 2);
        app.edit.progress.season.needs.quests = NeedMode::Off;
        app.reset();
        let (s, d) = (&app.edit, Settings::default());
        assert_eq!((s.overlay.scale, s.progress.refresh_interval_secs), (d.overlay.scale, d.progress.refresh_interval_secs));
        assert_eq!(s.progress.season.needs, d.progress.season.needs);
        assert_eq!((s.general.game_mode, s.progress.season.token.0.as_str()), (GameMode::Season, "SZN_abc"));
        assert_eq!(s.progress.season.traders["mechanic"], 2);
    }

    #[test]
    fn leaving_a_tab_drops_what_waited_there() {
        let dir = TempDir::new("leave");
        let mut app = app(dir.path());
        (app.confirm_reset, app.confirm_token, app.capture) = (true, Some(GameMode::Pve), Some(Slot::Hover));
        app.open(Tab::Content);
        assert_eq!((app.confirm_reset, app.confirm_token, app.capture), (false, None, None));
    }

    /// Every tab can be reached and nothing is cut, down to the smallest window.
    #[test]
    fn everything_fits_in_the_smallest_window() {
        let dir = TempDir::new("small");
        let mut app = app(dir.path());
        for mode in GameMode::ALL {
            let prefix = ["PVP_a", "PVE_a", "SZN_a"].into_iter().find(|t| ts_config::Secret::mode_of(t) == Some(mode)).unwrap();
            app.edit.progress.mode_mut(mode).token.0 = prefix.into();
        }
        app.trackers.iter_mut().for_each(|t| t.error = Some(TrackerError::Quota));
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut cut = std::collections::BTreeSet::new();
        for locale in [Locale::Fr, Locale::En] {
            app.edit.general.ui_language = LanguageSetting::Fixed(locale);
            for (tab, _) in Tab::ALL {
                for display in [DisplayMode::Card, DisplayMode::Panel] {
                    app.tab = tab;
                    app.edit.overlay.display = display;
                    // Tall, to see the end of the tab.
                    let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(MIN_SIZE[0], 3000.0)));
                    let mut last = vec![];
                    for _ in 0..3 {
                        let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| app.draw(ui));
                        out.textures_delta.clear();
                        last = out.shapes;
                    }
                    for shape in last {
                        if let egui::Shape::Text(t) = &shape.shape {
                            let (text, clip) = (t.visual_bounding_rect(), shape.clip_rect);
                            if !t.galley.text().is_empty() && text.right() > clip.right() + 1.0 {
                                cut.insert(format!("{locale:?} {tab:?} {display:?}: {}", t.galley.text()));
                            }
                        }
                    }
                }
            }
        }
        assert!(cut.is_empty(), "cut: {cut:#?}");
    }

    #[test]
    fn set_it_leads_to_the_level_even_after_a_scroll() {
        let dir = TempDir::new("set-it");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        app.edit.general.ui_language = LanguageSetting::Fixed(Locale::En);
        app.edit.progress.pvp.intel_center_level = None;
        app.tab = Tab::Character;
        let run = |app: &mut SettingsApp, events| {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(MIN_SIZE[0], MIN_SIZE[1])));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, focused: true, ..Default::default() }, |ui| app.draw(ui));
            out.textures_delta.clear();
            let shown = |text: &str| {
                out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == text && s.clip_rect.contains(t.visual_bounding_rect().center()) => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
            };
            (shown("Intelligence Center"), shown("Set it"))
        };
        let middle = egui::Pos2::new(480.0, 300.0);
        assert!((0..3).map(|_| run(&mut app, vec![]).0).last().unwrap().is_some());
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![egui::Event::PointerMoved(middle), wheel]);
        assert!((0..60).map(|_| run(&mut app, vec![]).0).last().unwrap().is_none(), "scrolled away");
        app.open(Tab::Scan);
        let at = (0..3).map(|_| run(&mut app, vec![]).1).last().unwrap().expect("the warning");
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![egui::Event::PointerMoved(at)]);
        run(&mut app, vec![press(true)]);
        run(&mut app, vec![press(false)]);
        assert_eq!(app.tab, Tab::Character);
        assert!((0..60).map(|_| run(&mut app, vec![]).0).last().unwrap().is_some());
    }

    #[test]
    fn a_narrow_window_does_not_lose_the_width_of_the_preview() {
        let dir = TempDir::new("preview-width");
        let mut app = app(dir.path());
        app.tab = Tab::Card;
        app.preview_width = 460.0;
        let ctx = egui::Context::default();
        for width in [1400.0, MIN_SIZE[0], 1400.0] {
            let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 800.0)));
            for _ in 0..3 {
                let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| app.draw(ui));
                out.textures_delta.clear();
            }
        }
        assert!((app.preview_width - 460.0).abs() < 1.0, "{}", app.preview_width);
    }

    #[test]
    fn hotkey_capture_takes_a_modified_click_but_not_a_plain_one() {
        let dir = TempDir::new("keys");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        let click = |modifiers| egui::Event::PointerButton {
            pos: egui::pos2(5.0, 5.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        };
        app.capture = Some(Slot::Quick);
        frame(&ctx, &mut app, vec![click(egui::Modifiers::NONE)]);
        assert_eq!(app.capture, Some(Slot::Quick), "a plain click is refused");
        assert!(app.capture_error.is_some());
        frame(&ctx, &mut app, vec![click(egui::Modifiers::CTRL)]);
        assert_eq!(app.capture, None);
        assert_eq!(app.edit.scan.quick.hotkey.to_string(), "Ctrl+MouseLeft");

        app.capture = Some(Slot::Hover);
        let key =
            egui::Event::Key { key: egui::Key::F6, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT };
        frame(&ctx, &mut app, vec![key]);
        assert_eq!(app.edit.scan.hover.hotkey.to_string(), "Shift+F6");
    }
}
