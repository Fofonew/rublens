use super::{SettingsApp, decimals};
use crate::labels;
use crate::theme::space;
use crate::ui::{self, Segment, Slider};
use eframe::egui::Ui;
use ts_core::{FleaReference, NeedMode};

const MOST_GAIN: u32 = 1000;

impl SettingsApp {
    pub(super) fn tab_content(&mut self, ui: &mut Ui) {
        self.card_rows(ui);
        self.advice(ui);
        self.needed_items(ui);
    }

    fn card_rows(&mut self, ui: &mut Ui) {
        let available = self.resolved().advice_available();
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let f = &mut self.edit.overlay.fields;
        ui::section(ui, t("rows_shown"));
        ui::stack(ui, |ui| {
            let missing = (!available).then(|| t("set_the_intelligence_center_level"));
            ui.add_enabled_ui(available, |ui| ui::option(ui, &mut f.advice, t("advice_sell_on_the_flea_or_to_a"), None));
            if let Some(missing) = missing {
                ui::hint(ui, missing);
                ui.add_space(space::S);
            }
            for (on, key) in [
                (&mut f.flea_recent, "recent_flea_price"),
                (&mut f.avg24h, "24_h_average"),
                (&mut f.change_48h, "48_h_trend"),
                (&mut f.best_trader, "best_trader"),
                (&mut f.per_slot, "price_per_slot"),
                (&mut f.flea_fee, "flea_fee"),
                (&mut f.subtitle, "subtitle_short_name_size_mode"),
                (&mut f.freshness, "price_age"),
            ] {
                ui::option(ui, on, t(key), None);
            }
        });
    }

    fn advice(&mut self, ui: &mut Ui) {
        let resolved = self.resolved();
        let comma = labels::for_locale(self.ui_locale()).decimal_comma;
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let sell = &mut self.edit.sell;
        ui::section(ui, t("flea_or_trader"));
        ui::hint(ui, t("the_flea_is_advised_when_after_the"));
        ui::stack(ui, |ui| {
            ui::setting(ui, t("flea_pays_at_least"), None, |ui| {
                let mut pct = sell.min_gain_percent.round() as u32;
                if ui.add(Slider::new(&mut pct, 0..=100, " %").typed_up_to(MOST_GAIN)).changed() {
                    sell.min_gain_percent = pct.min(MOST_GAIN) as f32;
                }
            });
            ui::setting(ui, t("and_at_least"), Some(t("0_no_minimum")), |ui| {
                ui.add(ui::number(&mut sell.min_gain_rub, 0..=10_000_000, " ₽").speed(250.0));
            });
            let prices = [
                (FleaReference::Last, t("last_low_price_recent")),
                (FleaReference::Average, t("24_h_average")),
                (FleaReference::Lowest, t("the_lower_of_both_cautious")),
            ];
            ui::setting(ui, t("flea_price_used"), None, |ui| ui::choices(ui, "flea_ref", &mut sell.flea_reference, &prices));
            let ic3 = resolved.fees.intel_center_level.is_some_and(|l| l >= 3);
            let discount = &mut self.edit.fees.intel_center_discount_percent;
            ui::setting(ui, t("level_3_reduction"), Some(t("fee_computed_with_the_game_formula")), |ui| {
                ui.add_enabled(ic3, Slider::new(discount, 0..=100, " %"));
                if ic3 {
                    let total = f64::from(*discount) * (1.0 + f64::from(resolved.character().hideout_management_level) * 0.01);
                    ui::hint(ui, &t("effective_reduction").replace("{}", &decimals(total, comma)));
                }
            });
        });
    }

    fn needed_items(&mut self, ui: &mut Ui) {
        let l = labels::for_locale(self.ui_locale());
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        let mode = self.edit.general.game_mode;
        let shared = &mut self.edit.needs;
        let needs = &mut self.edit.progress.mode_mut(mode).needs;
        ui::section(ui, t("needs_title"));
        ui::hint(ui, t("needs_hint"));
        ui::stack(ui, |ui| {
            for (name, value) in [(l.need_hideout, &mut needs.hideout), (l.need_quests, &mut needs.quests)] {
                ui::setting(ui, &format!("{name} ({})", l.game_mode(mode)), None, |ui| need_choice(ui, value, &t));
            }
            let shown = needs.hideout != NeedMode::Off || needs.quests != NeedMode::Off;
            let follows = needs.hideout == NeedMode::Tracker || needs.quests == NeedMode::Tracker;
            if follows && self.tracker.progress.is_none() {
                ui::hint(ui, t("needs_no_tracker"));
                ui.add_space(space::S);
            }
            ui.add_enabled_ui(shown, |ui| {
                ui::setting(ui, t("needs_lines"), None, |ui| {
                    ui.add(Slider::new(&mut shared.lines, ts_config::settings::NEED_LINES, ""));
                });
                ui::option(ui, &mut shared.found_in_raid, t("needs_fir"), Some(t("needs_fir_hint")));
            });
            ui.add_enabled_ui(follows, |ui| ui::option(ui, &mut shared.band, t("needs_band"), Some(t("needs_band_hint"))));
        });
    }
}

fn need_choice(ui: &mut Ui, value: &mut NeedMode, t: &impl Fn(&str) -> &'static str) {
    let modes = [NeedMode::Tracker, NeedMode::Always, NeedMode::Off];
    let items = [
        Segment::new(t("needs_tracker"), *value == NeedMode::Tracker).tip(t("needs_tracker_hint")),
        Segment::new(t("needs_always"), *value == NeedMode::Always).tip(t("needs_always_hint")),
        Segment::new(t("needs_off"), *value == NeedMode::Off),
    ];
    if let Some(i) = ui::segments(ui, &items) {
        *value = modes[i];
    }
}
