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
use crate::ui_kit::{self, BAR, BORDER, FIELD, GOLD, GROUND, MUTED as HINT, TEXT, WARNING, event_hotkey, section};
use crate::window_place::PlaceKeeper;
use anyhow::{Result, anyhow};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant, SystemTime};
use ts_config::{AppPaths, ConfigStore, Density, DisplayMode, Hotkey, LanguageSetting, MAX_BAND_TEXT, MarkerStyle, Settings, Side};
use ts_core::progress::{MAX_TRADER_LEVEL, SeenTraders};
use ts_core::{AmmoVerdict, Catalog, FleaReference, GameMode, Locale, NeedMode};
use ts_data::{TrackerError, TrackerState};
use ts_overlay::{Card, external};
use ts_platform::Rect;

/// Window title, in the interface language: the window is also found by it.
fn title(locale: Locale) -> &'static str {
    labels::for_locale(locale).settings_title
}

/// Smallest window: everything still fits.
const MIN_SIZE: [f32; 2] = [1120.0, 560.0];

/// Delay between the last change and the save.
const SAVE_DELAY: Duration = Duration::from_millis(250);
const FILE_POLL: Duration = Duration::from_secs(1);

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
            ui_kit::apply(&cc.egui_ctx);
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
    status: Option<(String, Instant)>,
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

    fn say(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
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
            if self.catalog_mtime != self.items_mtime() {
                self.catalog = None;
                if self.real_preview() {
                    self.load_catalog();
                }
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
                let msg = if running { self.t("saved_and_applied") } else { self.t("saved_rublens_is_not_running_applied") };
                self.say(msg);
            }
            Err(e) => self.say(labels::for_locale(self.ui_locale()).pair(self.t("save_failed"), &e.to_string())),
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
            RichText::new(self.t("press_a_key_esc_cancel")).color(GOLD)
        } else {
            RichText::new(self.hotkey(slot).map_or_else(|| self.t("none").to_owned(), |h| l.key(&h))).strong()
        };
        // "Click" sense only: the capture reads the following clicks.
        if ui.add(egui::Button::new(text).min_size(Vec2::new(170.0, 0.0))).clicked() && !waiting {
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
                Some(on) => ui_kit::switch(ui, on, label),
                None => ui.label(label),
            };
            if let Some(help) = help {
                help_icon(ui, help);
            }
        });
        ui.horizontal(|ui| {
            self.hotkey_button(ui, slot);
            if optional && self.hotkey(slot).is_some() && ui.small_button("×").on_hover_text(self.t("no_shortcut")).clicked() {
                self.set_hotkey(slot, None);
            }
        });
        ui.end_row();
        if self.capture == Some(slot)
            && let Some(error) = &self.capture_error
        {
            ui.label("");
            ui.label(RichText::new(error).color(WARNING));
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
            ui.label(RichText::new(self.t("shortcut_shared").replace("{key}", &l.key(&hk)).replace("{other}", other)).color(WARNING));
            ui.end_row();
        }
    }

    fn tab_scan(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("automatic_scan_on_hover"));
        hint(ui, self.t("when_the_cursor_rests_on_an_item_the"));
        let label = self.t("enabled_2");
        ui_kit::switch(ui, &mut self.edit.scan.auto.enabled, label);
        ui.add_space(4.0);
        ui.add_enabled_ui(self.edit.scan.auto.enabled, |ui| {
            grid(ui, "auto", |ui| {
                ui.label(self.t("delay_before_reading"));
                ui.add(egui::Slider::new(&mut self.edit.scan.auto.rest_ms, 0..=1000).suffix(" ms"));
                ui.end_row();
                ui.label(self.t("read"));
                let icon_label = self.t("the_icon_short_name_fastest");
                let tooltip_label = self.t("the_game_tooltip_equipment_slots");
                ui.vertical(|ui| {
                    let a = &mut self.edit.scan.auto;
                    let (icon, tooltip) = (a.icon_name, a.tooltip);
                    // At least one source stays on.
                    ui.add_enabled(tooltip, ui_kit::Switch::new(&mut a.icon_name, icon_label));
                    ui.add_enabled(icon, ui_kit::Switch::new(&mut a.tooltip, tooltip_label));
                });
                ui.end_row();
                label_help(ui, self.t("inspect_windows"), self.t("inspect_on_open_hint"));
                let label = self.t("inspect_on_open");
                ui_kit::switch(ui, &mut self.edit.scan.auto.inspect, label);
                ui.end_row();
                ui.label(self.t("reading"));
                let label = self.t("loading_bar_on_the_item");
                ui_kit::switch(ui, &mut self.edit.scan.auto.progress, label);
                ui.end_row();
            });
        });

        section(ui, self.t("doubtful_names"));
        hint(ui, self.t("a_shared_or_misread_short_name_is"));
        let label = self.t("compare_icons_tarkov_dev_cached");
        ui_kit::switch(ui, &mut self.edit.scan.icons.enabled, label);
    }

    fn tab_shortcuts(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("keys_read"));
        grid(ui, "keys_read", |ui| {
            self.hotkey_row(ui, Slot::Quick, Some(self.t("reads_the_name_printed_at_the_top")));
            self.hotkey_row(ui, Slot::Hover, Some(self.t("hover_hint")));
            self.hotkey_row(ui, Slot::Inspect, None);
        });
        section(ui, self.t("keys_show"));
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
        section(ui, self.t("keys_offer"));
        grid(ui, "keys_offer", |ui| {
            self.hotkey_row(ui, Slot::CopyPrice, Some(self.t("price_copy_hint")));
            label_help(ui, self.t("price_copy_step"), self.t("price_copy_step_hint"));
            ui.add(egui::DragValue::new(&mut self.edit.price_copy.step).range(0..=100_000).speed(10.0).suffix(" ₽"));
            ui.end_row();
        });
        section(ui, self.t("keys_report"));
        grid(ui, "keys_report", |ui| {
            self.hotkey_row(ui, Slot::Report, Some(self.t("report_item_hint")));
            label_help(ui, self.t("report_address"), self.t("report_address_hint"));
            let mut text = self.reports.take().unwrap_or_else(|| self.edit.report.url.clone());
            let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(COMBO));
            if field.lost_focus() {
                self.edit.report.url = text;
                self.edit.validate();
            } else if field.has_focus() {
                self.reports = Some(text);
            }
            ui.end_row();
        });
        section(ui, self.t("keys_toggle"));
        grid(ui, "keys_toggle", |ui| {
            self.hotkey_row(ui, Slot::ToggleAuto, None);
            self.hotkey_row(ui, Slot::ToggleMode, None);
        });
        ui.add_space(10.0);
        let label = self.t("keys_active_only_while_the_game_is");
        ui_kit::switch(ui, &mut self.edit.scan.hotkeys_only_in_game, label);
    }

    fn tab_card(&mut self, ui: &mut egui::Ui) {
        let comma = labels::for_locale(self.ui_locale()).decimal_comma;
        section(ui, self.t("where_to_show_prices"));
        let label = self.t("card_next_to_the_item");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Card, label);
        let label = self.t("fixed_panel_placed_where_you_want");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Panel, label);

        section(ui, self.t("position"));
        if self.edit.overlay.display == DisplayMode::Card {
            grid(ui, "card", |ui| {
                ui.label(self.t("side_item_or_tooltip"));
                self.side_combo(ui, "tooltip_side", true);
                ui.end_row();
                ui.label(self.t("side_inspect_window"));
                self.side_combo(ui, "inspect_side", false);
                ui.end_row();
                ui.label(self.t("gap"));
                ui.add(egui::Slider::new(&mut self.edit.overlay.gap_px, 0..=40).suffix(" px"));
                ui.end_row();
            });
            section(ui, self.t("card_goes"));
            hint(ui, self.t("card_goes_hint"));
            grid(ui, "card_goes", |ui| {
                ui.label(self.t("display_time"));
                secs_slider(ui, &mut self.edit.overlay.duration_ms, 0.5..=20.0, comma);
                ui.end_row();
                label_help(ui, self.t("hide_when_the_cursor_moves_away_by"), self.t("1080p_pixels_0_never"));
                ui.add(egui::Slider::new(&mut self.edit.overlay.hide_on_move_px, 0..=600).suffix(" px"));
                ui.end_row();
                label_help(ui, self.t("tooltip_card_hide_at"), self.t("cursor_distance_in_1080p_pixels_the"));
                ui.add(egui::Slider::new(&mut self.edit.scan.auto.leave_px, 16..=400).suffix(" px"));
                ui.end_row();
            });
        } else {
            hint(ui, self.t("move_the_panel_in_the_preview_on_the"));
            let mut unlocked = !self.edit.overlay.panel.locked;
            if ui_kit::switch(ui, &mut unlocked, self.t("movable_with_the_mouse_in_game")).changed() {
                self.edit.overlay.panel.locked = !unlocked;
            }
            ui.add_space(4.0);
            grid(ui, "panel", |ui| {
                ui.label(self.t("corner"));
                ui.horizontal(|ui| {
                    for (label, x, y) in [("↖", 0.015, 0.02), ("↗", 0.985, 0.02), ("↙", 0.015, 0.98), ("↘", 0.985, 0.98), ("→", 0.985, 0.5)]
                    {
                        if ui.button(label).clicked() {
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

        section(ui, self.t("look"));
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
            egui::ComboBox::from_id_salt("font").width(COMBO).selected_text(self.edit.overlay.font_family.clone()).show_ui(ui, |ui| {
                for f in ["Segoe UI", "Segoe UI Semibold", "Bahnschrift", "Arial", "Verdana", "Tahoma", "Consolas"] {
                    ui.selectable_value(&mut self.edit.overlay.font_family, f.to_owned(), f);
                }
            });
            ui.end_row();
        });

        section(ui, self.t("messages"));
        grid(ui, "msg", |ui| {
            ui.label(self.t("failure_message_time"));
            secs_slider(ui, &mut self.edit.overlay.error_duration_ms, 0.3..=10.0, comma);
            ui.end_row();
            label_help(ui, self.t("screenshots"), self.t("keeps_reads_from_seeing_the_card"));
            let label = self.t("hide_the_card_from_captures");
            ui_kit::switch(ui, &mut self.edit.overlay.hide_from_captures, label);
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
        egui::ComboBox::from_id_salt(id).width(COMBO).selected_text(current).show_ui(ui, |ui| {
            for (s, n) in names {
                ui.selectable_value(value, s, n);
            }
        });
    }

    fn tab_content(&mut self, ui: &mut egui::Ui) {
        self.load_catalog();
        let l = labels::for_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let s = self.resolved();
        let available = s.advice_available();

        section(ui, t("rows_shown"));
        let f = &mut self.edit.overlay.fields;
        ui.add_enabled(available, ui_kit::Switch::new(&mut f.advice, t("advice_sell_on_the_flea_or_to_a")));
        if !available {
            ui.indent("advice_off", |ui| hint(ui, t("set_the_intelligence_center_level")));
        }
        ui_kit::switch(ui, &mut f.flea_recent, t("recent_flea_price"));
        ui_kit::switch(ui, &mut f.avg24h, t("24_h_average"));
        ui_kit::switch(ui, &mut f.change_48h, t("48_h_trend"));
        ui_kit::switch(ui, &mut f.best_trader, t("best_trader"));
        ui_kit::switch(ui, &mut f.per_slot, t("price_per_slot"));
        ui_kit::switch(ui, &mut f.flea_fee, t("flea_fee"));
        ui_kit::switch(ui, &mut f.subtitle, t("subtitle_short_name_size_mode"));
        ui_kit::switch(ui, &mut f.freshness, t("price_age"));

        section(ui, t("flea_or_trader"));
        hint(ui, t("the_flea_is_advised_when_after_the"));
        grid(ui, "sell", |ui| {
            ui.label(t("flea_pays_at_least"));
            let mut pct = self.edit.sell.min_gain_percent.round() as u32;
            if ui.add(egui::Slider::new(&mut pct, 0..=100).suffix(" %").clamping(egui::SliderClamping::Never)).changed() {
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
            egui::ComboBox::from_id_salt("flea_ref").width(COMBO).selected_text(current).show_ui(ui, |ui| {
                for (r, n) in refs {
                    ui.selectable_value(&mut self.edit.sell.flea_reference, r, n);
                }
            });
            ui.end_row();
            let ic3 = s.fees.intel_center_level.is_some_and(|l| l >= 3);
            label_help(ui, t("level_3_reduction"), t("fee_computed_with_the_game_formula"));
            ui.horizontal(|ui| {
                ui.add_enabled(ic3, egui::Slider::new(&mut self.edit.fees.intel_center_discount_percent, 0..=100).suffix(" %"));
                if ic3 {
                    let total = f64::from(self.edit.fees.intel_center_discount_percent)
                        * (1.0 + f64::from(s.character().hideout_management_level) * 0.01);
                    let total = decimals(total, l.decimal_comma);
                    ui.label(t("effective_reduction").replace("{}", &total));
                }
            });
            ui.end_row();
        });

        section(ui, t("needs_title"));
        hint(ui, t("needs_hint"));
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
            hint(ui, t("needs_no_tracker"));
        }
        ui.horizontal(|ui| {
            ui.add_enabled(shown, ui_kit::Switch::new(&mut shared.found_in_raid, t("needs_fir")));
            help_icon(ui, t("needs_fir_hint"));
        });
        ui.horizontal(|ui| {
            ui.add_enabled(follows, ui_kit::Switch::new(&mut shared.band, t("needs_band")));
            help_icon(ui, t("needs_band_hint"));
        });
        ui.add_enabled_ui(shown, |ui| {
            grid(ui, "needs_lines", |ui| {
                ui.label(t("needs_lines"));
                ui.add(egui::Slider::new(&mut shared.lines, ts_config::settings::NEED_LINES));
                ui.end_row();
            });
        });

        section(ui, t("stash_prices"));
        hint(ui, t("stash_prices_hint"));
        grid(ui, "stash", |ui| {
            ui.label(t("stash_size"));
            pct_slider(ui, &mut self.edit.stash.size, 70..=160);
            ui.end_row();
        });
        ui.add_enabled(shown, ui_kit::Switch::new(&mut shared.labels, t("needs_labels")));
        let judged = self.edit.overlay.fields.ammo_keep;
        ui.add_enabled(judged, ui_kit::Switch::new(&mut self.edit.overlay.ammo.labels, t("band_labels")));
        section(ui, t("stash_sort"));
        hint(ui, t("stash_sort_hint"));
        ui_kit::switch(ui, &mut self.edit.stash.sell_mods, t("stash_sell_mods"));
        ui_kit::switch(ui, &mut self.edit.stash.remember, t("stash_remember"));
        hint(ui, t("stash_remember_hint"));
    }

    /// Settings in use: the edited ones, completed by the tracker.
    fn resolved(&self) -> Settings {
        self.edit.with_progress(self.tracker.progress.as_ref())
    }

    fn items_mtime(&self) -> Option<SystemTime> {
        mtime(&self.paths.cache_dir.join(ts_data::ResourceKey::Items(self.edit.general.game_mode).file_name()))
    }

    /// Items of the current mode, from the local data.
    fn load_catalog(&mut self) {
        if self.catalog.as_ref().is_none_or(|c| c.mode() != self.edit.general.game_mode) {
            self.catalog_mtime = self.items_mtime();
            self.preview_of = None;
            self.catalog = crate::ammo_ui::local_catalog(&self.edit, &self.paths).map_err(|e| tracing::warn!("settings items: {e:#}")).ok();
        }
    }

    fn tab_ammo(&mut self, ui: &mut egui::Ui) {
        self.load_catalog();
        section(ui, self.t("keep_title"));
        hint(ui, self.t("keep_hint"));
        let tracked = self.tracker.progress.as_ref();
        if self.catalog.as_ref().is_some_and(|c| crate::app::buyer(&self.edit, c, tracked, &self.seen_traders).is_none()) {
            let warning = format!("⚠ {}", self.t("ammo_no_trader_level"));
            if ui.link(RichText::new(warning).color(WARNING)).clicked() {
                self.open(Tab::Character);
            }
            ui.add_space(4.0);
        }
        let label = self.t("keep_show");
        ui_kit::switch(ui, &mut self.edit.overlay.fields.ammo_keep, label);
        self.ammo_bands(ui);

        section(ui, self.t("ammo_chart"));
        grid(ui, "ammo", |ui| {
            label_help(ui, self.t("ammo_size"), self.t("ammo_size_hint"));
            pct_slider(ui, &mut self.edit.ammo.size, 40..=100);
            ui.end_row();
        });
    }

    fn tab_map(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("raid_map"));
        hint(ui, self.t("raid_map_hint"));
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
            ui_kit::switch(ui, on, text);
        }
        ui_kit::switch(ui, &mut self.edit.map.standard_window, texts.get("settings.map_standard_window"));
        hint(ui, self.t("map_standard_window_hint"));
        ui_kit::switch(ui, &mut self.edit.map.alt_tab, texts.get("settings.map_alt_tab"));
        hint(ui, self.t("map_alt_tab_hint"));
        ui_kit::switch(ui, &mut self.edit.map.purge_screenshots, texts.get("settings.map_purge"));
        hint(ui, self.t("map_purge_hint"));
        ui.add_space(4.0);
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
            if ui.add_enabled(self.edit.map.window.is_some(), egui::Button::new(label)).clicked() {
                self.edit.map.window = None;
            }
            ui.end_row();
            label_help(ui, self.t("map_screenshots"), self.t("map_screenshots_hint"));
            let auto = self.t("map_automatic");
            let dir = &mut self.edit.map.screenshots_dir;
            ui.add(egui::TextEdit::singleline(dir).hint_text(auto).desired_width(COMBO));
            let missing = ts_platform::game_logs::typed_dir(dir).is_some_and(|d| !d.is_dir());
            ui.end_row();
            if missing {
                ui.label("");
                ui.label(RichText::new(self.t("folder_missing")).color(WARNING));
                ui.end_row();
            }
        });

        section(ui, self.t("map_squad"));
        hint(ui, self.t("map_squad_hint"));
        grid(ui, "squad", |ui| {
            label_help(ui, self.t("map_relay"), self.t("map_relay_hint"));
            let mut text = self.relay.take().unwrap_or_else(|| self.edit.map.squad.relay_url.clone());
            let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(COMBO));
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

    /// Quests that let the traders sell more rounds.
    fn ammo_quests(&mut self, ui: &mut egui::Ui) {
        let mode = self.edit.general.game_mode;
        let l = labels::for_locale(self.ui_locale());
        let wiki = self.edit.wiki.quest_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let Some(catalog) = &self.catalog else { return };
        let tracked = self.tracker.progress.as_ref();
        let progress = self.edit.progress.mode_mut(mode);
        let offers = ammo_offers(catalog);
        section(ui, t("ammo_quests"));
        hint(ui, t("ammo_quests_hint"));
        egui::Grid::new("quests").num_columns(3).min_col_width(0.0).spacing([18.0, 8.0]).show(ui, |ui| {
            for QuestRounds { quest, name, rounds, page } in quest_rounds(catalog, &offers) {
                let mut done = progress.quests.get(&quest).copied();
                ui.label(rounds);
                if let Some(p) = tracked {
                    let auto = if p.quests.contains(&quest) { t("yes") } else { t("no") };
                    choice(ui, &mut done, &format!("TarkovTracker ({auto})"), &[(true, t("yes").into()), (false, t("no").into())]);
                } else {
                    // Without a tracker, not set is no: nothing is stored, so a
                    // token added later is not overridden.
                    ui.horizontal(|ui| {
                        if ui.selectable_label(done == Some(true), t("yes")).clicked() {
                            done = Some(true);
                        }
                        if quiet(ui, done != Some(true), t("no"), 0.0).clicked() {
                            done = None;
                        }
                    });
                }
                let title = l.pair(t("quest"), name.as_deref().unwrap_or("?"));
                if quest_help(ui, &title, page.is_some().then(|| t("quest_wiki")))
                    && let Some(page) = &page
                {
                    crate::app::open_quest_page(page.clone(), wiki);
                }
                match done {
                    Some(d) => progress.quests.insert(quest, d),
                    None => progress.quests.remove(&quest),
                };
                ui.end_row();
            }
        });
    }

    /// Game mode in use, above every tab, and the only place to change it. The
    /// settings of the character are those of this mode.
    fn mode_bar(&mut self, ui: &mut egui::Ui) {
        let mode = self.edit.general.game_mode;
        let l = labels::for_locale(self.ui_locale());
        ui.scope(|ui| {
            let row = Vec2::new(ui.available_width(), 30.0);
            ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(self.t("active_mode")).color(HINT));
                for m in GameMode::ALL {
                    ui.selectable_value(&mut self.edit.general.game_mode, m, RichText::new(l.game_mode(m)).size(15.0));
                }
                ui.add_space(16.0);
                let label = self.t("follow_the_mode_picked_in_the_game");
                ui_kit::switch(ui, &mut self.edit.general.follow_game_mode, label);
                help_icon(ui, self.t("read_from_the_game_logs_like"));
            });
        });
        ui.add_space(4.0);
        if mode != self.edit.general.game_mode {
            // Another character.
            self.read_trackers();
        }
    }

    /// Everything about the player, which each mode has its own.
    fn tab_character(&mut self, ui: &mut egui::Ui) {
        self.load_catalog();
        let mode = self.edit.general.game_mode;
        let l = labels::for_locale(self.ui_locale());
        ui.add_space(6.0);
        hint(ui, &self.t("active_mode_hint").replace("{}", l.game_mode(mode)));
        section(ui, self.t("tracker_title"));
        hint(ui, self.t("tracker_hint"));
        self.token_entry(ui);
        self.token_rows(ui);
        if GameMode::ALL.iter().any(|&m| self.edit.progress.mode(m).token.token_for(m).is_some()) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(self.t("tracker_every"));
                let secs = &mut self.edit.progress.refresh_interval_secs;
                let mut min = (*secs / 60).max(2);
                if ui.add(egui::Slider::new(&mut min, 2..=60).suffix(" min")).changed() {
                    *secs = min * 60;
                }
                if ui.button(self.t("tracker_refresh")).clicked()
                    && !(self.notify && ts_overlay::notify_running(external::REFRESH_PROGRESS))
                {
                    self.say(self.t("rublens_is_not_running"));
                }
            });
            let label = self.t("tracker_send");
            ui_kit::switch(ui, &mut self.edit.progress.send_objectives, label);
            hint(ui, self.t("tracker_send_hint"));
        }
        self.hideout(ui);
        self.trader_levels(ui);
        self.ammo_quests(ui);
    }

    /// What sets the flea fee.
    fn hideout(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("hideout"));
        hint(ui, self.t("hideout_hint"));
        let mode = self.edit.general.game_mode;
        let focus = std::mem::take(&mut self.focus_ic);
        let ic3 = self.resolved().fees.intel_center_level.is_some_and(|l| l >= 3);
        let auto = self.tracker.progress.as_ref().and_then(|p| p.intel_center_level);
        let auto = auto.map_or_else(|| self.t("not_set").to_owned(), |l| format!("TarkovTracker ({l})"));
        grid(ui, "hideout", |ui| {
            let label = ui.label(self.t("intelligence_center"));
            if focus {
                label.scroll_to_me(Some(egui::Align::Center));
            }
            choice(ui, &mut self.edit.progress.mode_mut(mode).intel_center_level, &auto, &[0, 1, 2, 3].map(|l| (l, l.to_string())));
            ui.end_row();
            label_help(ui, self.t("hideout_management"), self.t("hideout_management_hint"));
            let level = &mut self.edit.progress.mode_mut(mode).hideout_management_level;
            ui.add_enabled(ic3, egui::Slider::new(level, 0..=51));
            ui.end_row();
        });
    }

    /// Loyalty level of each trader: the one of the tracker, or a number.
    fn trader_levels(&mut self, ui: &mut egui::Ui) {
        let mode = self.edit.general.game_mode;
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let Some(catalog) = &self.catalog else { return };
        let tracked = self.tracker.progress.as_ref();
        let known = crate::app::buyer(&self.edit, catalog, tracked, &self.seen_traders).is_some();
        let seen = &self.seen_traders;
        section(ui, t("trader_levels"));
        hint(ui, t("trader_levels_hint"));
        let reads = &mut self.edit.progress.read_traders;
        let turned = ui_kit::switch(ui, reads, t("read_traders")).changed();
        hint(ui, t("read_traders_hint"));
        let progress = self.edit.progress.mode_mut(mode);
        grid(ui, "traders", |ui| {
            for trader in catalog.traders().iter().filter(|t| t.pays_by_level()) {
                let mut level = progress.traders.get(&trader.normalized_name).copied();
                ui.label(trader.display_name());
                let tracker = || tracked.and_then(|p| p.trader_level(trader, catalog.needs().quests()));
                let auto = match seen.get(&trader.id).copied().or_else(tracker) {
                    Some(l) if seen.contains_key(&trader.id) => t("level_in_game").replace("{}", &l.to_string()),
                    Some(l) => format!("TarkovTracker ({l})"),
                    None if known => t("level_by_default").to_owned(),
                    None => t("not_set").to_owned(),
                };
                let levels: Vec<_> = (1..=MAX_TRADER_LEVEL).map(|l| (l, l.to_string())).collect();
                choice(ui, &mut level, &auto, &levels);
                match level {
                    Some(l) => progress.traders.insert(trader.normalized_name.clone(), l),
                    None => progress.traders.remove(&trader.normalized_name),
                };
                ui.end_row();
            }
        });
        if turned {
            self.seen_traders = crate::app::seen_traders(&self.edit, &self.paths);
        }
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
                    let check = ui_kit::switch(ui, &mut b.show, name);
                    let field = egui::TextEdit::singleline(&mut b.text).hint_text(default).char_limit(MAX_BAND_TEXT).desired_width(330.0);
                    let field = ui.add_enabled(b.show, field).on_hover_text(text_hint);
                    if check.changed() || field.has_focus() {
                        *band = verdict;
                    }
                    ui.end_row();
                }
            });
            ui_kit::switch(ui, &mut ammo.penetration, penetration);
            ui.add_enabled(ammo.penetration, ui_kit::Switch::new(&mut ammo.neighbors, neighbors));
            ui_kit::switch(ui, &mut ammo.seller, seller);
        });
        ui.add_space(6.0);
    }

    fn read_trackers(&mut self) {
        self.trackers = GameMode::ALL.map(|m| tracker_state(&self.edit, &self.paths, m));
        self.tracker = tracker_state(&self.edit, &self.paths, self.edit.general.game_mode);
        self.seen_traders = crate::app::seen_traders(&self.edit, &self.paths);
    }

    /// One field for every token: its first letters tell its mode.
    fn token_entry(&mut self, ui: &mut egui::Ui) {
        let paste = self.t("token_paste").to_owned();
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.new_token).password(true).hint_text(paste);
            let field = ui.add(field.desired_width(260.0));
            let pasted = field.changed() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !self.new_token.trim().is_empty();
            let clicked = ui.add_enabled(ready, egui::Button::new(self.t("token_add"))).clicked();
            if ready && (pasted || entered || clicked) {
                self.take_token();
            }
            if ui.button(self.t("tracker_create")).clicked() {
                ts_platform::system::open_url(TRACKER_PAGE);
            }
        });
        if let Some((text, good)) = &self.token_result {
            ui.label(RichText::new(text).color(if *good { FINE } else { WARNING }));
        }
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

    /// The token of each mode, and whether it works.
    fn token_rows(&mut self, ui: &mut egui::Ui) {
        let l = labels::for_locale(self.ui_locale());
        let mut removed = None;
        egui::Grid::new("tokens").num_columns(3).spacing([18.0, 8.0]).show(ui, |ui| {
            for mode in GameMode::ALL {
                let name = RichText::new(l.game_mode(mode));
                ui.label(if mode == self.edit.general.game_mode { name.strong().color(GOLD) } else { name });
                let Some((text, good)) = self.tracker_status(mode) else {
                    ui.label(RichText::new(self.t("token_none")).color(HINT));
                    ui.end_row();
                    continue;
                };
                ui.label(RichText::new(text).color(if good { FINE } else { WARNING }));
                let sure = self.confirm_token == Some(mode);
                ui.horizontal(|ui| {
                    if ui.button(self.t(if sure { "token_remove_sure" } else { "token_remove" })).clicked() {
                        self.confirm_token = (!sure).then_some(mode);
                        removed = sure.then_some(mode);
                    }
                    if sure && ui.button(self.t("cancel")).clicked() {
                        self.confirm_token = None;
                    }
                });
                ui.end_row();
            }
        });
        if let Some(mode) = removed {
            self.edit.progress.mode_mut(mode).token.0.clear();
            self.token_result = None;
            self.read_trackers();
        }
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
        section(ui, self.t("languages"));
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

        section(ui, self.t("prices"));
        grid(ui, "prices", |ui| {
            ui.label(self.t("price_refresh"));
            let mut min = (self.edit.data.refresh_interval_secs / 60) as u32;
            if ui.add(egui::Slider::new(&mut min, 1..=60).suffix(" min")).changed() {
                self.edit.data.refresh_interval_secs = u64::from(min) * 60;
            }
            ui.end_row();
        });

        section(ui, self.t("updates"));
        ui.horizontal(|ui| {
            ui.label(format!("{} {}", self.t("installed_version"), crate::update::CURRENT));
            if ui.button(self.t("check_now")).clicked() {
                let msg = if self.notify && ts_overlay::notify_running(external::CHECK_UPDATE) {
                    self.t("check_started_the_result_shows_on")
                } else {
                    self.t("rublens_is_not_running")
                };
                self.say(msg);
            }
        });
        let label = self.t("check_automatically");
        ui_kit::switch(ui, &mut self.edit.update.check, label);
        ui.add_enabled_ui(self.edit.update.check, |ui| {
            ui.indent("update", |ui| {
                ui.horizontal(|ui| {
                    ui.label(self.t("every"));
                    ui.add(egui::Slider::new(&mut self.edit.update.interval_hours, 1..=48).suffix(" h"));
                });
                let label = self.t("update_at_next_start");
                ui_kit::switch(ui, &mut self.edit.update.auto_install, label);
            });
        });

        section(ui, self.t("files"));
        grid(ui, "game_dir", |ui| {
            use ts_platform::game_logs::{logs_in, typed_dir};
            label_help(ui, self.t("game_dir"), self.t("game_dir_hint"));
            let auto = self.t("map_automatic");
            let dir = &mut self.edit.general.game_dir;
            ui.add(egui::TextEdit::singleline(dir).hint_text(auto).desired_width(COMBO));
            let wrong = typed_dir(dir).is_some() && logs_in(dir).is_none();
            ui.end_row();
            if wrong {
                ui.label("");
                ui.label(RichText::new(self.t("game_dir_wrong")).color(WARNING));
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            if ui.button(self.t("open_config_toml")).clicked() {
                crate::app::open_with("notepad.exe", &self.paths.config_file);
            }
            if ui.button(self.t("logs_folder")).clicked() {
                crate::app::open_with("explorer.exe", &self.paths.logs_dir);
            }
        });

        section(ui, self.t("reset"));
        hint(ui, self.t("reset_hint"));
        ui.horizontal(|ui| {
            if !self.confirm_reset {
                self.confirm_reset = ui.button(self.t("reset_all_settings")).clicked();
                return;
            }
            if ui.button(RichText::new(self.t("confirm_reset_everything")).color(WARNING)).clicked() {
                self.reset();
            }
            if ui.button(self.t("cancel")).clicked() {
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

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.t("preview"));
        let ppp = ui.ctx().pixels_per_point();
        let room = (ui.available_width() - 24.0) * ppp;
        let shrunk = self.preview.as_ref().map(|(_, (w, _))| room / *w as f32).filter(|k| *k < 0.995);
        match shrunk {
            Some(k) => hint(ui, &self.t("preview_shrunk").replace("{}", &format!("{:.0}", k * 100.0))),
            None => hint(ui, self.t("actual_size_on_your_game_screen")),
        }
        if let Some((tex, (w, h))) = &self.preview {
            let max_w = ui.available_width() - 24.0;
            let mut size = Vec2::new(*w as f32 / ppp, *h as f32 / ppp);
            if size.x > max_w {
                size *= max_w / size.x;
            }
            egui::Frame::new().fill(FIELD).stroke(Stroke::new(1.0, BORDER)).inner_margin(egui::Margin::same(12)).corner_radius(6.0).show(
                ui,
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.image((tex.id(), size));
                },
            );
        }
        ui.add_space(10.0);
        if ui.button(self.t("test_in_game_5_s")).clicked() {
            if self.edit != self.saved {
                self.save_now();
            }
            let ok = self.notify && ts_overlay::notify_running(external::PREVIEW);
            let msg = if ok { self.t("preview_shown_on_the_game_screen") } else { self.t("rublens_is_not_running") };
            self.say(msg);
        }
        if self.tab == Tab::Card {
            ui.add_space(12.0);
            ui.label(RichText::new(self.t("position_on_screen")).strong());
            self.placement_map(ui);
        }
    }

    /// Map of the game screen: where the card goes around a tooltip and an
    /// inspect window, or where the panel is (it can be moved here).
    fn placement_map(&mut self, ui: &mut egui::Ui) {
        let (gw, gh) = self.game_size;
        let width = ui.available_width() - 8.0;
        let k = width / gw as f32;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, gh as f32 * k), Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, FIELD);
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let to_ui = |r: Rect| {
            egui::Rect::from_min_max(
                rect.min + Vec2::new(r.left as f32 * k, r.top as f32 * k),
                rect.min + Vec2::new(r.right as f32 * k, r.bottom as f32 * k),
            )
        };
        let screen = Rect::new(0, 0, gw as i32, gh as i32);
        let card = self.preview.as_ref().map_or((300, 160), |(_, s)| *s);
        let gold = GOLD.gamma_multiply(0.85);
        let font = egui::FontId::proportional(11.0);
        let o = &self.edit.overlay;
        match o.display {
            DisplayMode::Card => {
                let s = self.game_scale;
                let gap = (o.gap_px as f32 * s) as i32;
                // Hovered item (2×1 slots) at the center.
                let item = Rect::from_xywh((gw as f32 * 0.55) as i32, (gh as f32 * 0.55) as i32, (126.0 * s) as u32, (63.0 * s) as u32);
                let p = ts_overlay::place(card, item, screen, gap, to_side(o.tooltip_side));
                painter.rect_filled(to_ui(item), 2.0, Color32::from_gray(90));
                painter.rect_filled(to_ui(Rect::from_xywh(p.x, p.y, card.0, card.1)), 2.0, gold);
                // Inspect window on the left.
                let bar = Rect::from_xywh((gw as f32 * 0.08) as i32, (gh as f32 * 0.2) as i32, (560.0 * s) as u32, (21.0 * s) as u32);
                let window = Rect::new(bar.left, bar.top, bar.right, bar.top + (420.0 * s) as i32);
                let p = ts_overlay::place(card, bar, screen, gap, to_side(o.inspect_side));
                painter.rect_filled(to_ui(window), 2.0, Color32::from_gray(45));
                painter.rect_filled(to_ui(bar), 0.0, Color32::from_gray(100));
                painter.rect_filled(to_ui(Rect::from_xywh(p.x, p.y, card.0, card.1)), 2.0, gold);
                painter.text(to_ui(window).center(), egui::Align2::CENTER_CENTER, self.t("inspect"), font.clone(), Color32::from_gray(160));
                painter.text(
                    to_ui(item).center_bottom() + Vec2::new(0.0, 8.0),
                    egui::Align2::CENTER_TOP,
                    self.t("item"),
                    font,
                    Color32::from_gray(160),
                );
            }
            DisplayMode::Panel => {
                let p = ts_overlay::panel_position(card, screen, o.panel.x, o.panel.y);
                let mut panel = Rect::from_xywh(p.x, p.y, card.0, card.1);
                if response.dragged() {
                    let d = response.drag_delta() / k;
                    panel = Rect::new(panel.left + d.x as i32, panel.top + d.y as i32, panel.right + d.x as i32, panel.bottom + d.y as i32);
                    let (x, y) = ts_overlay::panel_fractions(panel, screen);
                    self.edit.overlay.panel.x = x;
                    self.edit.overlay.panel.y = y;
                }
                let r = to_ui(panel);
                painter.rect_filled(r, 2.0, gold);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, self.t("panel_2"), egui::FontId::proportional(9.5), Color32::BLACK);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
                }
            }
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
    }
}

impl SettingsApp {
    fn draw(&mut self, ui: &mut egui::Ui) {
        self.handle_capture(ui);
        let ctx = ui.ctx().clone();
        self.refresh_preview(&ctx);

        let bar = |margin| egui::Frame::new().fill(BAR).inner_margin(margin);
        egui::Panel::top("head").frame(bar(egui::Margin { left: 16, right: 16, top: 0, bottom: 4 })).show(ui, |ui| {
            let row = Vec2::new(ui.available_width(), 44.0);
            ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Rublens").font(ui_kit::display(22.0)).color(GOLD));
                ui.add_space(28.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                self.mode_bar(ui);
            });
            if self.tab != Tab::Character && !self.resolved().advice_available() && !self.waits_for_tracker() {
                self.ic_warning(ui);
            }
        });
        egui::Panel::bottom("status").frame(bar(egui::Margin::symmetric(16, 5))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let msg = self.status.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(6)).map(|(m, _)| m.clone());
                match msg {
                    Some(m) => ui.label(RichText::new(m).color(GOLD)),
                    None => ui.label(RichText::new(self.t("changes_are_saved_and_applied")).color(HINT)),
                };
            });
        });
        egui::Panel::left("pages").resizable(false).exact_size(190.0).frame(bar(egui::Margin::same(10))).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("pages_scroll").show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (tab, key) in Tab::ALL {
                    if ui_kit::page(ui, self.tab == tab, self.t(key), self.t(&format!("{key}_about"))).clicked() && self.tab != tab {
                        self.open(tab);
                    }
                }
            });
        });
        // A small window keeps the room for the settings.
        let preview = if ui.available_width() < 1060.0 { 330.0 } else { 440.0 };
        egui::Panel::right("preview")
            .resizable(false)
            .exact_size(preview)
            .frame(egui::Frame::new().fill(GROUND).inner_margin(egui::Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.add_space(8.0);
                egui::ScrollArea::vertical().id_salt("preview_scroll").show(ui, |ui| self.preview_panel(ui));
            });
        egui::CentralPanel::default().show(ui, |ui| {
            // Each tab keeps its own place.
            egui::ScrollArea::vertical().id_salt(("settings_scroll", self.tab)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(600.0));
                ui_kit::sections(ui, |ui| match self.tab {
                    Tab::Character => self.tab_character(ui),
                    Tab::Scan => self.tab_scan(ui),
                    Tab::Card => self.tab_card(ui),
                    Tab::Content => self.tab_content(ui),
                    Tab::Ammo => self.tab_ammo(ui),
                    Tab::Map => self.tab_map(ui),
                    Tab::Shortcuts => self.tab_shortcuts(ui),
                    Tab::General => self.tab_general(ui),
                });
                ui.add_space(16.0);
            });
        });

        self.autosave(&ctx);
    }

    /// The first answer for the token of this mode is still to come.
    fn waits_for_tracker(&self) -> bool {
        let mode = self.edit.general.game_mode;
        let token = self.edit.progress.mode(mode).token.token_for(mode).is_some();
        token && self.tracker.read_at.is_none() && self.tracker.error.is_none()
    }

    /// Shown until the Intelligence Center level is known; a click leads to it.
    fn ic_warning(&mut self, ui: &mut egui::Ui) {
        let text = format!("⚠ {}", self.t("flea_or_trader_advice_is_off_set"));
        if ui.link(RichText::new(text).color(WARNING)).clicked() {
            self.open(Tab::Character);
            self.focus_ic = true;
        }
        ui.add_space(4.0);
    }
}

/// Text of something that works, and of something to look at.
const FINE: Color32 = Color32::from_rgb(0x86, 0xC9, 0x8A);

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
    let icon = ui.add(egui::Button::new(RichText::new("?").strong()).small().corner_radius(8.0));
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

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(HINT));
    ui.add_space(4.0);
}

/// Width of the labels and of the lists, the same in every tab: the controls
/// line up.
const LABELS: f32 = 225.0;
const COMBO: f32 = 230.0;

/// Settings one under the other: a label, then its control.
fn grid(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).min_col_width(LABELS).spacing([18.0, 8.0]).show(ui, rows);
}

/// "?" icon that explains the setting beside it when hovered.
fn help_icon(ui: &mut egui::Ui, text: &str) {
    let icon = egui::Button::new(RichText::new("?").strong()).small().corner_radius(8.0).sense(Sense::hover());
    ui.add(icon).on_hover_text(text);
}

fn label_help(ui: &mut egui::Ui, label: &str, help: &str) {
    ui.horizontal(|ui| {
        ui.label(label);
        help_icon(ui, help);
    });
}

/// Selected without the accent color: a value nobody chose.
fn quiet(ui: &mut egui::Ui, selected: bool, text: &str, width: f32) -> egui::Response {
    ui.scope(|ui| {
        let selection = &mut ui.visuals_mut().selection;
        selection.bg_fill = BORDER;
        selection.stroke.color = TEXT;
        ui.add(egui::Button::selectable(selected, text).min_size(Vec2::new(width, 0.0)))
    })
    .inner
}

/// An automatic value, or one set by hand. Only the latter stands out.
fn choice<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut Option<T>, auto: &str, values: &[(T, String)]) {
    ui.horizontal(|ui| {
        // Same width whatever the text: the values stay in place.
        if quiet(ui, value.is_none(), auto, 130.0).clicked() {
            *value = None;
        }
        for (v, name) in values {
            ui.selectable_value(value, Some(*v), name);
        }
    });
}

fn decimals(v: f64, comma: bool) -> String {
    let text = format!("{v:.1}");
    if comma { text.replace('.', ",") } else { text }
}

/// Duration in seconds, stored in milliseconds.
fn secs_slider(ui: &mut egui::Ui, ms: &mut u64, range: std::ops::RangeInclusive<f64>, comma: bool) {
    let mut secs = *ms as f64 / 1000.0;
    let slider = egui::Slider::new(&mut secs, range)
        .suffix(" s")
        .custom_formatter(move |v, _| decimals(v, comma))
        .custom_parser(|text| text.trim().trim_end_matches('s').trim().replace(',', ".").parse().ok());
    if ui.add(slider).changed() {
        *ms = (secs * 1000.0).round() as u64;
    }
}

fn pct_slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<u32>) {
    let mut pct = (*v * 100.0).round() as u32;
    if ui.add(egui::Slider::new(&mut pct, range).suffix(" %")).changed() {
        *v = pct as f32 / 100.0;
    }
}

fn language_combo(ui: &mut egui::Ui, id: &str, value: &mut LanguageSetting, auto: &str, choices: &[Locale]) {
    let current = match value {
        LanguageSetting::Auto => auto.to_owned(),
        LanguageSetting::Fixed(l) => l.native_name().to_owned(),
    };
    egui::ComboBox::from_id_salt(id).width(COMBO).selected_text(current).show_ui(ui, |ui| {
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
    ui_kit::apply(&ctx);
    let mut snap = crate::snapshot::Snapshot::new(ctx);
    for &(tab, display, file) in shots {
        app.tab = tab;
        app.edit.overlay.display = display;
        // Demo settings treated as saved: nothing is written and the status
        // bar stays neutral.
        app.saved = app.edit.clone();
        app.changed_at = None;
        app.status = None;
        let canvas = snap.render(size, 2.0, GROUND, |ui| app.draw(ui));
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
        ui_kit::apply(&ctx);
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
        app.load_catalog();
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
        ui_kit::apply(&ctx);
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
        ui_kit::apply(&ctx);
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
