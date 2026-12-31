use super::{SettingsApp, pct_slider};
use crate::ui;
use eframe::egui::Ui;
use ts_core::NeedMode;

impl SettingsApp {
    pub(super) fn tab_stash(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let needs = &self.edit.progress.mode(self.edit.general.game_mode).needs;
        let needed = needs.hideout != NeedMode::Off || needs.quests != NeedMode::Off;
        let judged = self.edit.overlay.fields.ammo_keep;
        ui::section(ui, t("stash_prices"));
        ui::hint(ui, t("stash_prices_hint"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("stash_size"), None, |ui| pct_slider(ui, &mut self.edit.stash.size, 70..=160));
            ui.add_enabled_ui(needed, |ui| ui::option(ui, &mut self.edit.needs.labels, t("needs_labels"), None));
            ui.add_enabled_ui(judged, |ui| ui::option(ui, &mut self.edit.overlay.ammo.labels, t("band_labels"), None));
        });
        ui::section(ui, t("stash_sort"));
        ui::hint(ui, t("stash_sort_hint"));
        ui::stack(ui, |ui| {
            ui::option(ui, &mut self.edit.stash.sell_mods, t("stash_sell_mods"), None);
            ui::option(ui, &mut self.edit.stash.remember, t("stash_remember"), Some(t("stash_remember_hint")));
        });
    }
}
