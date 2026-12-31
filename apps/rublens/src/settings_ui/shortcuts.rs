use super::{SettingsApp, Slot, language_choice, typed};
use crate::labels;
use crate::theme::{size, space};
use crate::ui::{self, Icon, Tone};
use eframe::egui::Ui;

impl SettingsApp {
    pub(super) fn tab_shortcuts(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let t = |key: &str| texts.get(&format!("settings.{key}"));
        ui::section(ui, t("keys_read"));
        ui::stack(ui, |ui| {
            self.hotkey_row(ui, Slot::Quick, Some(t("reads_the_name_printed_at_the_top")));
            self.hotkey_row(ui, Slot::Hover, Some(t("hover_hint")));
            self.hotkey_row(ui, Slot::Inspect, None);
        });
        ui::section(ui, t("keys_show"));
        ui::stack(ui, |ui| {
            self.hotkey_row(ui, Slot::ToggleAmmo, None);
            self.hotkey_row(ui, Slot::ToggleMap, Some(t("map_key_hint")));
            self.hotkey_row(ui, Slot::ToggleStash, Some(t("stash_prices_hint")));
            self.hotkey_row(ui, Slot::SortStash, Some(t("stash_sort_hint")));
            self.hotkey_row(ui, Slot::StashKeys, Some(t("stash_keys_hint")));
            self.hotkey_row(ui, Slot::OpenWiki, Some(t("wiki_hint")));
            ui::setting(ui, t("wiki_quest_language"), Some(t("wiki_quest_language_hint")), |ui| {
                let language = &mut self.edit.wiki.quest_language;
                language_choice(ui, "wiki_lang", language, t("same_as_rublens"), &crate::i18n::available());
            });
        });
        ui::section(ui, t("keys_offer"));
        ui::stack(ui, |ui| {
            self.hotkey_row(ui, Slot::CopyPrice, Some(t("price_copy_hint")));
            ui::setting(ui, t("price_copy_step"), Some(t("price_copy_step_hint")), |ui| {
                ui.add(ui::number(&mut self.edit.price_copy.step, 0..=100_000, " ₽").speed(10.0));
            });
        });
        ui::section(ui, t("keys_report"));
        ui::stack(ui, |ui| {
            self.hotkey_row(ui, Slot::Report, Some(t("report_item_hint")));
            let about = Some(t("report_address_hint"));
            if ui::setting(ui, t("report_address"), about, |ui| typed(ui, &mut self.reports, &mut self.edit.report.url)) {
                self.edit.validate();
            }
        });
        ui::section(ui, t("keys_toggle"));
        ui::stack(ui, |ui| {
            self.hotkey_row(ui, Slot::ToggleAuto, None);
            self.hotkey_row(ui, Slot::ToggleMode, None);
            ui::option(ui, &mut self.edit.scan.hotkeys_only_in_game, t("keys_active_only_while_the_game_is"), None);
        });
    }

    fn hotkey_row(&mut self, ui: &mut Ui, slot: Slot, about: Option<&str>) {
        let (id, key) = slot.names();
        let name = self.t(key);
        let scan = &self.edit.scan;
        let enabled = match slot {
            Slot::Hover => Some(scan.hover.enabled),
            Slot::Quick => Some(scan.quick.enabled),
            Slot::Inspect => Some(scan.inspect.enabled),
            _ => None,
        };
        if let Some(mut on) = enabled {
            let label = |ui: &mut Ui| {
                ui.scope(|ui| {
                    let taken = about.map_or(0.0, |_| size::ICON + space::S);
                    ui.set_max_width(ui.available_width() - taken);
                    ui::switch(ui, &mut on, name);
                });
                if let Some(about) = about {
                    ui::help(ui, about);
                }
            };
            ui::row(ui, label, |ui, ()| self.hotkey_field(ui, slot));
            let scan = &mut self.edit.scan;
            match slot {
                Slot::Hover => scan.hover.enabled = on,
                Slot::Quick => scan.quick.enabled = on,
                _ => scan.inspect.enabled = on,
            }
        } else {
            ui::setting(ui, name, about, |ui| {
                self.hotkey_field(ui, slot);
                if self.hotkey(slot).is_some() && ui::icon_button(ui, Icon::Close, self.t("no_shortcut")).clicked() {
                    self.set_hotkey(slot, None);
                }
            });
        }
        if self.capture == Some(slot)
            && let Some(error) = &self.capture_error
        {
            ui::setting(ui, "", None, |ui| ui::status(ui, Tone::Warning, error));
        }
        let l = labels::for_locale(self.ui_locale());
        for (a, b, hotkey) in self.edit.duplicate_hotkeys() {
            if a != id && b != id {
                continue;
            }
            let other = if a == id { b } else { a };
            let other = Slot::ALL.iter().find(|s| s.names().0 == other).map_or(other, |s| self.t(s.names().1));
            let shared = self.t("shortcut_shared").replace("{key}", &l.key(&hotkey)).replace("{other}", other);
            ui::setting(ui, "", None, |ui| ui::status(ui, Tone::Warning, &shared));
        }
    }

    fn hotkey_field(&mut self, ui: &mut Ui, slot: Slot) {
        let l = labels::for_locale(self.ui_locale());
        let waiting = self.capture == Some(slot);
        let key = self.hotkey(slot).map(|h| l.key(&h));
        let text = if waiting { self.t("press_a_key_esc_cancel") } else { key.as_deref().unwrap_or(self.t("none")) };
        if ui::key_field(ui, text, waiting).clicked() && !waiting {
            self.capture = Some(slot);
            self.capture_error = None;
        }
    }
}
