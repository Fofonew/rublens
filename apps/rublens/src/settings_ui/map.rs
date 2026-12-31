use super::{SettingsApp, pct_slider, typed};
use crate::ui::{self, Button, Tone};
use eframe::egui::Ui;
use ts_config::MarkerStyle;

impl SettingsApp {
    pub(super) fn tab_map(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let map = &mut self.edit.map;
        ui::section(ui, t("raid_map"));
        ui::hint(ui, t("raid_map_hint"));
        ui::stack(ui, |ui| {
            ui::option(ui, &mut map.auto_open, t("map_auto_open"), None);
            ui::option(ui, &mut map.overview, t("map_overview"), None);
            ui::option(ui, &mut map.follow, t("map_follow"), None);
            ui::option(ui, &mut map.zoom, t("map_zoom"), None);
        });

        ui::section(ui, t("map_group_drawn"));
        ui::stack(ui, |ui| {
            let styles = [(MarkerStyle::Shapes, t("map_style_shapes")), (MarkerStyle::Icons, t("map_style_icons"))];
            ui::setting(ui, t("map_marker_style"), None, |ui| ui::segmented(ui, &mut map.marker_style, &styles));
            ui::setting(ui, t("map_marker_size"), None, |ui| pct_slider(ui, &mut map.marker_size, 60..=200));
            ui::option(ui, &mut map.place_names, t("map_place_names"), None);
            ui::option(ui, &mut map.path, t("map_path"), None);
        });

        ui::section(ui, t("map_window"));
        ui::stack(ui, |ui| {
            ui::option(ui, &mut map.on_top, t("map_on_top"), None);
            ui::option(ui, &mut map.standard_window, t("map_standard_window"), Some(t("map_standard_window_hint")));
            ui::option(ui, &mut map.alt_tab, t("map_alt_tab"), Some(t("map_alt_tab_hint")));
            ui::setting(ui, t("map_group_place"), Some(t("map_window_hint")), |ui| {
                if ui.add_enabled(map.window.is_some(), Button::new(t("map_window_reset"))).clicked() {
                    map.window = None;
                }
            });
        });

        ui::section(ui, t("map_group_captures"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("map_screenshots"), Some(t("map_screenshots_hint")), |ui| {
                ui.add(ui::field(&mut map.screenshots_dir).hint_text(t("map_automatic")));
            });
            if self.folders.screenshots_missing {
                ui::setting(ui, "", None, |ui| ui::status(ui, Tone::Warning, t("folder_missing")));
            }
            ui::option(ui, &mut map.purge_screenshots, t("map_purge"), None);
            ui::hint(ui, t("map_purge_hint"));
        });

        ui::section(ui, t("map_squad"));
        ui::hint(ui, t("map_squad_hint"));
        let taken = ui::setting(ui, t("map_relay"), Some(t("map_relay_hint")), |ui| typed(ui, &mut self.relay, &mut map.squad.relay_url));
        if taken {
            self.edit.validate();
        }
    }
}
