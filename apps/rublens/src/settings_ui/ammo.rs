use super::{SettingsApp, Tab, pct_slider};
use crate::labels;
use crate::ui::{self, Tone};
use eframe::egui::Ui;
use ts_config::MAX_BAND_TEXT;
use ts_core::AmmoVerdict;

const TEXT_WIDTH: f32 = 320.0;

impl SettingsApp {
    pub(super) fn tab_ammo(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        ui::section(ui, t("keep_title"));
        ui::hint(ui, t("keep_hint"));
        if self.items_failed {
            self.items_missing(ui);
        }
        let tracked = self.tracker.progress.as_ref();
        let judged = |c| crate::app::buyer(&self.edit, c, tracked, &self.seen_traders).is_some();
        if self.catalog.as_ref().is_some_and(|c| !judged(c)) && ui::notice(ui, Tone::Warning, t("ammo_no_trader_level"), Some(t("set_it")))
        {
            self.open(Tab::Character);
        }
        ui::stack(ui, |ui| {
            ui::option(ui, &mut self.edit.overlay.fields.ammo_keep, t("keep_show"), None);
            ui.add_enabled_ui(self.edit.overlay.fields.ammo_keep, |ui| self.ammo_bands(ui));
        });
        ui::section(ui, t("ammo_chart"));
        ui::setting(ui, t("ammo_size"), Some(t("ammo_size_hint")), |ui| pct_slider(ui, &mut self.edit.ammo.size, 40..=100));
    }

    fn ammo_bands(&mut self, ui: &mut Ui) {
        let l = labels::for_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let ammo = &mut self.edit.overlay.ammo;
        for (band, verdict, default, name) in [
            (&mut ammo.rare, AmmoVerdict::Rare, l.ammo_keep_rare, t("band_rare")),
            (&mut ammo.best, AmmoVerdict::BestOnSale, l.ammo_keep_best, t("band_best")),
            (&mut ammo.skip, AmmoVerdict::Ordinary, l.ammo_skip, t("band_skip")),
        ] {
            let (show, text) = (&mut band.show, &mut band.text);
            let turned = ui::row(
                ui,
                |ui| (ui::switch(ui, show, name).changed(), *show),
                |ui, (turned, shown)| {
                    let field =
                        ui::field(text).hint_text(default).char_limit(MAX_BAND_TEXT).desired_width(TEXT_WIDTH.min(ui.available_width()));
                    let field = ui.add_enabled(shown, field).on_hover_text(t("band_text_hint"));
                    turned || field.has_focus()
                },
            );
            if turned {
                self.band = verdict;
            }
        }
        ui::option(ui, &mut ammo.penetration, t("band_penetration"), None);
        ui.add_enabled_ui(ammo.penetration, |ui| ui::option(ui, &mut ammo.neighbors, t("band_neighbors"), None));
        ui::option(ui, &mut ammo.seller, t("band_seller"), None);
    }
}
