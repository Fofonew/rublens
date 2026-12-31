use super::{SettingsApp, TRACKER_PAGE, ammo_offers, choice, quest_help, quest_rounds};
use crate::labels;
use crate::theme::size;
use crate::ui::{self, Button, Icon, Kind, Tone};
use eframe::egui::{self, Align, Layout, Ui, Vec2};
use ts_core::GameMode;
use ts_core::progress::MAX_TRADER_LEVEL;
use ts_overlay::external;

impl SettingsApp {
    pub(super) fn tab_character(&mut self, ui: &mut Ui) {
        let l = labels::for_locale(self.ui_locale());
        ui::hint(ui, &self.t("active_mode_hint").replace("{}", l.game_mode(self.edit.general.game_mode)));
        self.hideout(ui);
        self.trader_levels(ui);
        self.tracker_settings(ui);
        self.ammo_quests(ui);
    }

    fn hideout(&mut self, ui: &mut Ui) {
        ui::section(ui, self.t("hideout"));
        ui::hint(ui, self.t("hideout_hint"));
        let mode = self.edit.general.game_mode;
        let focus = std::mem::take(&mut self.focus_ic);
        let ic3 = self.resolved().fees.intel_center_level.is_some_and(|l| l >= 3);
        let auto = self.tracker.progress.as_ref().and_then(|p| p.intel_center_level);
        let auto = auto.map_or_else(|| self.t("not_set").to_owned(), |l| format!("TarkovTracker ({l})"));
        let name = self.t("intelligence_center");
        ui::setting(ui, name, None, |ui| {
            if focus {
                ui.scroll_to_cursor(Some(Align::Center));
            }
            choice(ui, &mut self.edit.progress.mode_mut(mode).intel_center_level, &auto, &[0, 1, 2, 3].map(|l| (l, l.to_string())));
        });
        let (name, about) = (self.t("hideout_management"), self.t("hideout_management_hint"));
        ui::setting(ui, name, Some(about), |ui| {
            ui.add_enabled(ic3, ui::Slider::new(&mut self.edit.progress.mode_mut(mode).hideout_management_level, 0..=51, ""));
        });
    }

    fn trader_levels(&mut self, ui: &mut Ui) {
        let mode = self.edit.general.game_mode;
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        ui::section(ui, t("trader_levels"));
        ui::hint(ui, t("trader_levels_hint"));
        let turned = ui
            .horizontal(|ui| {
                let turned = ui::switch(ui, &mut self.edit.progress.read_traders, t("read_traders")).changed();
                ui::help(ui, t("read_traders_hint"));
                turned
            })
            .inner;
        if turned {
            self.seen_traders = crate::app::seen_traders(&self.edit, &self.paths);
        }
        let Some(catalog) = &self.catalog else {
            self.items_missing(ui);
            return;
        };
        let tracked = self.tracker.progress.as_ref();
        let known = crate::app::buyer(&self.edit, catalog, tracked, &self.seen_traders).is_some();
        let seen = &self.seen_traders;
        let progress = self.edit.progress.mode_mut(mode);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for trader in catalog.traders().iter().filter(|t| t.pays_by_level()) {
                let mut level = progress.traders.get(&trader.normalized_name).copied();
                let tracker = || tracked.and_then(|p| p.trader_level(trader, catalog.needs().quests()));
                let auto = match seen.get(&trader.id).copied().or_else(tracker) {
                    Some(l) if seen.contains_key(&trader.id) => t("level_in_game").replace("{}", &l.to_string()),
                    Some(l) => format!("TarkovTracker ({l})"),
                    None if known => t("level_by_default").to_owned(),
                    None => t("not_set").to_owned(),
                };
                let levels: Vec<_> = (1..=MAX_TRADER_LEVEL).map(|l| (l, l.to_string())).collect();
                ui::setting(ui, trader.display_name(), None, |ui| choice(ui, &mut level, &auto, &levels));
                match level {
                    Some(l) => progress.traders.insert(trader.normalized_name.clone(), l),
                    None => progress.traders.remove(&trader.normalized_name),
                };
            }
        });
    }

    pub(super) fn items_missing(&mut self, ui: &mut Ui) {
        if !self.items_failed {
            ui::placeholder(ui, Tone::Neutral, self.t("items_loading"), None);
        } else if ui::placeholder(ui, Tone::Error, self.t("items_failed"), Some(self.t("try_again"))) {
            self.items_failed = false;
        }
    }

    fn tracker_settings(&mut self, ui: &mut Ui) {
        ui::section(ui, self.t("tracker_title"));
        ui::hint(ui, self.t("tracker_hint"));
        self.token_entry(ui);
        self.token_rows(ui);
        if !GameMode::ALL.iter().any(|&m| self.edit.progress.mode(m).token.token_for(m).is_some()) {
            return;
        }
        let (every, refresh) = (self.t("tracker_every"), self.t("tracker_refresh"));
        let asked = ui::setting(ui, every, None, |ui| {
            let secs = &mut self.edit.progress.refresh_interval_secs;
            let mut min = (*secs / 60).max(2);
            if ui.add(ui::Slider::new(&mut min, 2..=60, " min")).changed() {
                *secs = min * 60;
            }
            ui::icon_button(ui, Icon::Refresh, refresh).clicked()
        });
        if asked && !(self.notify && ts_overlay::notify_running(external::REFRESH_PROGRESS)) {
            self.say(Tone::Warning, self.t("rublens_is_not_running"));
        }
        ui.horizontal(|ui| {
            let label = self.t("tracker_send");
            ui::switch(ui, &mut self.edit.progress.send_objectives, label);
            ui::help(ui, self.t("tracker_send_hint"));
        });
    }

    fn token_entry(&mut self, ui: &mut Ui) {
        let (paste, add, create) = (self.t("token_paste"), self.t("token_add"), self.t("tracker_create"));
        ui.horizontal(|ui| {
            let field = ui.add(ui::field(&mut self.new_token).password(true).hint_text(paste));
            let pasted = field.changed() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !self.new_token.trim().is_empty();
            let clicked = ui.add_enabled(ready, Button::new(add).kind(Kind::Primary)).clicked();
            if ready && (pasted || entered || clicked) {
                self.take_token();
            }
            if ui.add(Button::new(create).kind(Kind::Quiet).icon(Icon::External)).clicked() {
                ts_platform::system::open_url(TRACKER_PAGE);
            }
        });
        if let Some((text, good)) = &self.token_result {
            ui::status(ui, if *good { Tone::Success } else { Tone::Error }, text);
        }
    }

    fn token_rows(&mut self, ui: &mut Ui) {
        let l = labels::for_locale(self.ui_locale());
        let mut removed = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for mode in GameMode::ALL {
                ui::setting(ui, l.game_mode(mode), None, |ui| {
                    let Some((state, good)) = self.tracker_status(mode) else {
                        ui::hint(ui, self.t("token_none"));
                        return;
                    };
                    let sure = self.confirm_token == Some(mode);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if sure && ui::button(ui, self.t("cancel")).clicked() {
                            self.confirm_token = None;
                        }
                        let text = self.t(if sure { "token_remove_sure" } else { "token_remove" });
                        if ui.push_id(mode, |ui| ui::button(ui, text)).inner.clicked() {
                            self.confirm_token = (!sure).then_some(mode);
                            removed = sure.then_some(mode);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui::status(ui, if good { Tone::Success } else { Tone::Warning }, &state);
                        });
                    });
                });
            }
        });
        if let Some(mode) = removed {
            self.edit.progress.mode_mut(mode).token.0.clear();
            self.token_result = None;
            self.read_trackers();
        }
    }

    fn ammo_quests(&mut self, ui: &mut Ui) {
        let mode = self.edit.general.game_mode;
        let l = labels::for_locale(self.ui_locale());
        let wiki = self.edit.wiki.quest_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let Some(catalog) = &self.catalog else { return };
        let tracked = self.tracker.progress.as_ref();
        let progress = self.edit.progress.mode_mut(mode);
        let offers = ammo_offers(catalog);
        ui::section(ui, t("ammo_quests"));
        ui::hint(ui, t("ammo_quests_hint"));
        ui.spacing_mut().item_spacing.y = 0.0;
        for row in quest_rounds(catalog, &offers) {
            let mut done = progress.quests.get(&row.quest).copied();
            let line = Vec2::new(ui.available_width(), size::ROW);
            ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
                ui.push_id(&row.quest, |ui| {
                    ui.set_min_height(size::ROW);
                    ui.allocate_ui_with_layout(Vec2::new(size::LABEL, size::ROW), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_width(size::LABEL);
                        ui.add(egui::Label::new(&row.rounds).wrap());
                    });
                    let known = tracked.map(|p| if p.quests.contains(&row.quest) { t("yes") } else { t("no") });
                    quest_choice(ui, &mut done, known, (t("yes"), t("no")));
                    let title = l.pair(t("quest"), row.name.as_deref().unwrap_or("?"));
                    if quest_help(ui, &title, row.page.is_some().then(|| t("quest_wiki")))
                        && let Some(page) = &row.page
                    {
                        crate::app::open_quest_page(page.clone(), wiki);
                    }
                });
            });
            match done {
                Some(d) => progress.quests.insert(row.quest, d),
                None => progress.quests.remove(&row.quest),
            };
        }
    }
}

fn quest_choice(ui: &mut Ui, done: &mut Option<bool>, tracked: Option<&str>, (yes, no): (&str, &str)) {
    if let Some(known) = tracked {
        choice(ui, done, &format!("TarkovTracker ({known})"), &[(true, yes.into()), (false, no.into())]);
        return;
    }
    let items = [ui::Segment::new(yes, *done == Some(true)), ui::Segment::new(no, *done != Some(true)).automatic(0.0)];
    if let Some(i) = ui::segments(ui, &items) {
        *done = (i == 0).then_some(true);
    }
}
