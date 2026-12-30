//! Panel of the things to take in the raid for the quests shown on the map.

use super::MapApp;
use super::cards::picture_of;
use super::icons::{self, Icon};
use super::paint::{MUTED, TEXT};
use crate::ui_kit::{self, GOLD};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Vec2};
use ts_map::Layer;
use ts_map::markers::{Need, Quest};

const PICTURE: f32 = 26.0;

impl MapApp {
    /// Quests ticked that need something on this map.
    pub(super) fn to_bring(&self) -> impl Iterator<Item = &Quest> {
        let quests = self.map.iter().flat_map(|m| &m.quests);
        quests.filter(|q| self.quests_on.contains(&q.id) && !q.bring.is_empty())
    }

    pub(super) fn bring_count(&self) -> usize {
        self.to_bring().map(|q| q.bring.len()).sum()
    }

    pub(super) fn bring_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let (mut wanted, mut go) = (Vec::new(), None);
        Self::panel(ui, body, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(self.t("bring_title")).color(GOLD).font(ui_kit::display(13.5)));
            if self.bring_count() == 0 {
                ui.add_space(4.0);
                let hint = if self.source.progress.is_none() { "quests_need_token" } else { "bring_none" };
                ui.label(RichText::new(self.t(hint)).color(MUTED).size(12.0));
            }
            for q in self.to_bring() {
                ui.add_space(8.0);
                let row = ui.add(egui::Button::new(RichText::new(&q.name).strong()).frame(false).wrap());
                if row.clicked() {
                    go = Some((q.id.clone(), q.goals.iter().flat_map(|g| g.places.clone()).collect::<Vec<_>>()));
                }
                for need in &q.bring {
                    if self.need_row(ui, need, &mut wanted).clicked() {
                        go = Some((q.id.clone(), need.places.clone()));
                    }
                }
            }
        });
        self.want_pictures(wanted);
        if let Some((quest, places)) = go {
            self.show_places(&quest, &places);
        }
    }

    /// Picture, name, and how many. A click shows where it is used.
    fn need_row(&self, ui: &mut egui::Ui, need: &Need, wanted: &mut Vec<String>) -> egui::Response {
        let mut name = need.name.clone();
        if need.others > 0 {
            name = format!("{name} {}", self.t("bring_others").replace("{}", &need.others.to_string()));
        }
        let width = ui.available_width();
        let text = ui.painter().layout(name, FontId::proportional(12.5), TEXT, width - PICTURE - 8.0 - 34.0);
        let height = text.size().y.max(PICTURE) + 4.0;
        let used = !need.places.is_empty();
        let (rect, row) = ui.allocate_exact_size(Vec2::new(width, height), if used { Sense::click() } else { Sense::hover() });
        if used && row.hovered() {
            ui.painter().rect_filled(rect, 3.0, Color32::from_white_alpha(14));
        }
        let picture = Rect::from_center_size(Pos2::new(rect.left() + PICTURE / 2.0 + 1.0, rect.center().y), Vec2::splat(PICTURE));
        self.picture(ui.painter(), picture_of(&need.item, true), picture, false, wanted);
        ui.painter().galley(Pos2::new(picture.right() + 7.0, rect.center().y - text.size().y / 2.0), text, TEXT);
        let right = Pos2::new(rect.right() - 4.0, rect.center().y);
        if need.key {
            icons::draw(ui.painter(), Icon::Key, right - Vec2::new(7.0, 0.0), 14.0, MUTED);
        } else {
            let count = format!("×{}", need.count);
            ui.painter().text(right, Align2::RIGHT_CENTER, count, FontId::proportional(13.5), GOLD);
        }
        if used { row.on_hover_text(self.t("bring_show")) } else { row }
    }

    /// Brings out a quest, and moves to some of its places.
    pub(super) fn show_places(&mut self, quest: &str, places: &[usize]) {
        (self.quest_chosen, self.pinned, self.group) = (Some(quest.to_owned()), None, None);
        if !places.is_empty() {
            self.turn_on(Layer::Quest);
            self.go_to_markers(places);
        }
    }
}
