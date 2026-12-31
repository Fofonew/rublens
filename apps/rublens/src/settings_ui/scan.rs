use super::SettingsApp;
use crate::ui::{self, Slider};
use eframe::egui::Ui;

impl SettingsApp {
    pub(super) fn tab_scan(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let scan = &mut self.edit.scan;
        ui::section(ui, t("automatic_scan_on_hover"));
        ui::hint(ui, t("when_the_cursor_rests_on_an_item_the"));
        ui::stack(ui, |ui| {
            ui::option(ui, &mut scan.auto.enabled, t("enabled_2"), None);
            ui.add_enabled_ui(scan.auto.enabled, |ui| {
                let auto = &mut scan.auto;
                ui::setting(ui, t("delay_before_reading"), None, |ui| ui.add(Slider::new(&mut auto.rest_ms, 0..=1000, " ms")));
                let (icon, tooltip) = (auto.icon_name, auto.tooltip);
                ui::setting(ui, t("read"), None, |ui| ui::switch_if(ui, tooltip, &mut auto.icon_name, t("the_icon_short_name_fastest")));
                ui::setting(ui, "", None, |ui| ui::switch_if(ui, icon, &mut auto.tooltip, t("the_game_tooltip_equipment_slots")));
                let about = Some(t("inspect_on_open_hint"));
                ui::setting(ui, t("inspect_windows"), about, |ui| ui::switch(ui, &mut auto.inspect, t("inspect_on_open")));
                ui::setting(ui, t("reading"), None, |ui| ui::switch(ui, &mut auto.progress, t("loading_bar_on_the_item")));
            });
        });
        ui::section(ui, t("doubtful_names"));
        ui::hint(ui, t("a_shared_or_misread_short_name_is"));
        ui::option(ui, &mut scan.icons.enabled, t("compare_icons_tarkov_dev_cached"), None);
    }
}
