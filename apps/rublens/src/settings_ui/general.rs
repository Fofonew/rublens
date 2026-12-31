use super::{SettingsApp, language_choice};
use crate::theme::space;
use crate::ui::{self, Button, Kind, Slider, Tone};
use eframe::egui::{Align, Layout, Ui};
use ts_core::Locale;
use ts_overlay::external;

impl SettingsApp {
    pub(super) fn tab_general(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        ui::section(ui, t("languages"));
        ui::stack(ui, |ui| {
            let general = &mut self.edit.general;
            ui::setting(ui, t("rublens_language"), None, |ui| {
                language_choice(ui, "ui_lang", &mut general.ui_language, t("automatic_windows"), &crate::i18n::available());
            });
            ui::setting(ui, t("game_language"), None, |ui| {
                language_choice(ui, "game_lang", &mut general.game_language, t("automatic_game_settings"), &Locale::ALL);
            });
        });

        ui::section(ui, t("prices"));
        ui::setting(ui, t("price_refresh"), None, |ui| {
            let mut min = (self.edit.data.refresh_interval_secs / 60) as u32;
            if ui.add(Slider::new(&mut min, 1..=60, " min")).changed() {
                self.edit.data.refresh_interval_secs = u64::from(min) * 60;
            }
        });

        ui::section(ui, t("updates"));
        ui::stack(ui, |ui| {
            let version = format!("{} {}", t("installed_version"), crate::update::CURRENT);
            if ui::setting(ui, &version, None, |ui| ui::button(ui, t("check_now")).clicked()) {
                if self.notify && ts_overlay::notify_running(external::CHECK_UPDATE) {
                    self.say(Tone::Info, t("check_started_the_result_shows_on"));
                } else {
                    self.say(Tone::Warning, t("rublens_is_not_running"));
                }
            }
            let update = &mut self.edit.update;
            ui::option(ui, &mut update.check, t("check_automatically"), None);
            ui.add_enabled_ui(update.check, |ui| {
                ui::setting(ui, t("every"), None, |ui| ui.add(Slider::new(&mut update.interval_hours, 1..=48, " h")));
                ui::option(ui, &mut update.auto_install, t("update_at_next_start"), None);
            });
        });

        ui::section(ui, t("files"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("game_dir"), Some(t("game_dir_hint")), |ui| {
                ui.add(ui::field(&mut self.edit.general.game_dir).hint_text(t("map_automatic")));
            });
            if self.folders.game_dir_wrong {
                ui::setting(ui, "", None, |ui| ui::status(ui, Tone::Warning, t("game_dir_wrong")));
            }
        });
        ui.horizontal(|ui| {
            if ui::button(ui, t("open_config_toml")).clicked() {
                crate::app::open_with("notepad.exe", &self.paths.config_file);
            }
            if ui::button(ui, t("logs_folder")).clicked() {
                crate::app::open_with("explorer.exe", &self.paths.logs_dir);
            }
        });

        ui::section(ui, t("reset"));
        ui::hint(ui, t("reset_hint"));
        self.confirm_reset |= ui::button(ui, t("reset_all_settings")).clicked();
        if self.confirm_reset {
            self.ask_reset(ui);
        }
    }

    fn ask_reset(&mut self, ui: &Ui) {
        let (hint, reset, cancel) = (self.t("reset_hint"), self.t("confirm_reset_everything"), self.t("cancel"));
        let ((sure, no), away) = ui::dialog(ui.ctx(), "reset", self.t("reset"), |ui| {
            ui::hint(ui, hint);
            ui.add_space(space::S);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let sure = ui.add(Button::new(reset).kind(Kind::Primary)).clicked();
                (sure, ui::button(ui, cancel).clicked())
            })
            .inner
        });
        if sure {
            self.reset();
        } else if no || away {
            self.confirm_reset = false;
        }
    }
}
