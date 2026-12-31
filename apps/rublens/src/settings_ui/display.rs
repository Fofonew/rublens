use super::{SettingsApp, pct_slider, secs_slider};
use crate::labels;
use crate::ui::{self, Slider};
use eframe::egui::Ui;
use ts_config::{Density, DisplayMode, Side};

const FONTS: [&str; 7] = ["Segoe UI", "Segoe UI Semibold", "Bahnschrift", "Arial", "Verdana", "Tahoma", "Consolas"];
const CORNERS: [(&str, f32, f32); 5] = [("↖", 0.015, 0.02), ("↗", 0.985, 0.02), ("↙", 0.015, 0.98), ("↘", 0.985, 0.98), ("→", 0.985, 0.5)];

impl SettingsApp {
    pub(super) fn tab_display(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        ui::section(ui, t("where_to_show_prices"));
        let places = [(DisplayMode::Card, t("card_next_to_the_item")), (DisplayMode::Panel, t("fixed_panel_placed_where_you_want"))];
        ui::segmented(ui, &mut self.edit.overlay.display, &places);
        ui::section(ui, t("position"));
        match self.edit.overlay.display {
            DisplayMode::Card => self.card_place(ui),
            DisplayMode::Panel => self.panel_place(ui),
        }
        self.look(ui);
    }

    fn card_place(&mut self, ui: &mut Ui) {
        let comma = labels::for_locale(self.ui_locale()).decimal_comma;
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let sides = [
            (Side::Above, t("above")),
            (Side::Below, t("below")),
            (Side::Left, t("left")),
            (Side::Right, t("right")),
            (Side::Beside, t("left_or_right_most_room_at_the_top")),
        ];
        let o = &mut self.edit.overlay;
        ui::stack(ui, |ui| {
            ui::setting(ui, t("side_item_or_tooltip"), None, |ui| ui::choices(ui, "tooltip_side", &mut o.tooltip_side, &sides));
            ui::setting(ui, t("side_inspect_window"), None, |ui| ui::choices(ui, "inspect_side", &mut o.inspect_side, &sides));
            ui::setting(ui, t("gap"), None, |ui| ui.add(Slider::new(&mut o.gap_px, 0..=40, " px")));
        });
        ui::section(ui, t("card_goes"));
        ui::hint(ui, t("card_goes_hint"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("display_time"), None, |ui| secs_slider(ui, &mut o.duration_ms, 0.5..=20.0, comma));
            let about = Some(t("1080p_pixels_0_never"));
            ui::setting(ui, t("hide_when_the_cursor_moves_away_by"), about, |ui| {
                ui.add(Slider::new(&mut o.hide_on_move_px, 0..=600, " px"));
            });
            let about = Some(t("cursor_distance_in_1080p_pixels_the"));
            ui::setting(ui, t("tooltip_card_hide_at"), about, |ui| {
                ui.add(Slider::new(&mut self.edit.scan.auto.leave_px, 16..=400, " px"));
            });
        });
    }

    fn panel_place(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let panel = &mut self.edit.overlay.panel;
        ui::hint(ui, t("move_the_panel_in_the_preview_on_the"));
        ui::stack(ui, |ui| {
            let mut unlocked = !panel.locked;
            if ui::option(ui, &mut unlocked, t("movable_with_the_mouse_in_game"), None).changed() {
                panel.locked = !unlocked;
            }
            ui::setting(ui, t("corner"), None, |ui| {
                for (arrow, x, y) in CORNERS {
                    if ui::button(ui, arrow).clicked() {
                        (panel.x, panel.y) = (x, y);
                    }
                }
            });
            ui::setting(ui, t("horizontal"), None, |ui| pct_slider(ui, &mut panel.x, 0..=100));
            ui::setting(ui, t("vertical"), None, |ui| pct_slider(ui, &mut panel.y, 0..=100));
        });
    }

    fn look(&mut self, ui: &mut Ui) {
        let comma = labels::for_locale(self.ui_locale()).decimal_comma;
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let o = &mut self.edit.overlay;
        ui::section(ui, t("look"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("size"), Some(t("on_top_of_the_game_ui_scale")), |ui| pct_slider(ui, &mut o.scale, 50..=300));
            ui::setting(ui, t("background_opacity"), None, |ui| pct_slider(ui, &mut o.opacity, 20..=100));
            let densities = [(Density::Comfortable, t("comfortable")), (Density::Compact, t("compact"))];
            ui::setting(ui, t("spacing"), None, |ui| ui::segmented(ui, &mut o.density, &densities));
            ui::setting(ui, t("font"), None, |ui| {
                let current = o.font_family.clone();
                ui::select(ui, "font", &current, |ui| {
                    for font in FONTS {
                        if ui.add(ui::Row::new(font, current == font)).clicked() {
                            o.font_family = font.to_owned();
                        }
                    }
                });
            });
        });
        ui::section(ui, t("messages"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("failure_message_time"), None, |ui| secs_slider(ui, &mut o.error_duration_ms, 0.3..=10.0, comma));
            let about = Some(t("keeps_reads_from_seeing_the_card"));
            ui::setting(ui, t("screenshots"), about, |ui| ui::switch(ui, &mut o.hide_from_captures, t("hide_the_card_from_captures")));
        });
    }
}
