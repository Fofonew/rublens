//! Conditions of the extracts in words, and the quests of the map.

use super::load::Loaded;
use super::{MapApp, Panel};
use crate::map::paint::MUTED;
use crate::ui_kit::GOLD;
use eframe::egui::{self, Rect, RichText, Vec2};
use ts_core::GameMode;
use ts_map::{Layer, Marker, Rule};

/// A quest with something to do on the map.
#[derive(Debug, PartialEq)]
pub struct Quest {
    pub id: String,
    pub name: String,
    /// Each objective, with its markers.
    pub goals: Vec<(String, Vec<usize>)>,
}

/// Quests among the markers, in their order.
pub fn quests(markers: &[Marker]) -> Vec<Quest> {
    let mut out: Vec<Quest> = Vec::new();
    for (i, m) in markers.iter().enumerate() {
        let Some(id) = &m.quest else { continue };
        let at = out.iter().position(|q| q.id == *id).unwrap_or_else(|| {
            out.push(Quest { id: id.clone(), name: m.name.clone(), goals: Vec::new() });
            out.len() - 1
        });
        let goals = &mut out[at].goals;
        match goals.iter_mut().find(|(text, _)| *text == m.detail) {
            Some((_, places)) => places.push(i),
            None => goals.push((m.detail.clone(), vec![i])),
        }
    }
    out
}

/// 20000 → "20 000".
fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{A0}');
        }
        out.push(c);
    }
    out
}

impl MapApp {
    /// A condition, in one sentence.
    pub(super) fn rule_text(&self, rule: &Rule) -> String {
        let with = |key: &str, item: &str| {
            let item = if item.is_empty() { self.t("rule_some_item") } else { item };
            self.t(key).replace("{}", item)
        };
        match rule {
            Rule::Pay { amount, currency } => with("rule_pay", &format!("{}\u{A0}{currency}", grouped(*amount))),
            Rule::Give { item, count: 1 } => with("rule_give", item),
            Rule::Give { item, count } => format!("{} ×{count}", with("rule_give", item)),
            Rule::Carry(item) => with("rule_carry", item),
            Rule::Key(item) => with("rule_key", item),
            Rule::Coop => self.t("rule_coop").to_owned(),
            Rule::Flare => self.t("rule_flare").to_owned(),
            Rule::GreenFlares => self.t("rule_green_flares").to_owned(),
            Rule::NoBackpack => self.t("rule_no_backpack").to_owned(),
            Rule::NoArmor => self.t("rule_no_armor").to_owned(),
            Rule::Vehicle => self.t("rule_vehicle").to_owned(),
            Rule::Train(from, to) => self.t("rule_train").replace("{from}", &from.to_string()).replace("{to}", &to.to_string()),
            Rule::After(minutes) => with("rule_after", &minutes.to_string()),
            Rule::Chance(percent) => with("rule_chance", &percent.to_string()),
            Rule::Unknown => self.t("rule_unknown").to_owned(),
            Rule::Step(text) => text.clone(),
        }
    }

    /// The condition in a word, beside the name of the extract. `None` when
    /// the name already says it.
    fn rule_tag(&self, rule: &Rule, name: &str) -> Option<String> {
        let key = match rule {
            Rule::Pay { amount, currency } => return Some(format!("{}\u{A0}{currency}", grouped(*amount))),
            Rule::After(minutes) => return Some(format!("{minutes} min")),
            Rule::Vehicle | Rule::Train(..) | Rule::Unknown => return None,
            Rule::Chance(percent) => return Some(format!("{percent}\u{A0}%")),
            // "(Co-op)", "(Flare)".
            Rule::Coop | Rule::Flare if name.contains('(') => return None,
            Rule::Coop => "tag_coop",
            Rule::Flare | Rule::GreenFlares => "tag_flare",
            Rule::Give { .. } | Rule::Carry(_) => "tag_item",
            Rule::Key(_) => "tag_key",
            Rule::NoBackpack => "tag_no_backpack",
            Rule::NoArmor => "tag_no_armor",
            Rule::Step(_) => "tag_step",
        };
        Some(self.t(key).to_owned())
    }

    /// Name written under a marker.
    pub(super) fn caption(&self, m: &Marker) -> String {
        let mut parts = vec![m.name.clone()];
        for tag in m.rules.iter().filter_map(|r| self.rule_tag(r, &m.name)) {
            if !parts.contains(&tag) {
                parts.push(tag);
            }
        }
        parts.join(" · ")
    }

    /// Lines of the card of a marker, under its name.
    pub(super) fn details(&self, m: &Marker) -> Vec<String> {
        let mut lines = Vec::new();
        if !m.detail.is_empty() {
            lines.push(m.detail.clone());
        }
        lines.extend(m.rules.iter().map(|r| format!("• {}", self.rule_text(r))));
        if matches!(m.layer, Layer::ExtractPmc | Layer::ExtractScav) {
            if m.rules.is_empty() {
                lines.push(self.t("no_known_rule").to_owned());
            }
            if m.layer == Layer::ExtractPmc && self.source.mode == GameMode::Season && !self.map.as_ref().is_some_and(|m| m.season_complete)
            {
                lines.push(self.t("season_rules").to_owned());
            }
        }
        lines
    }

    /// The quest brought out: under the cursor, else the chosen one.
    pub(super) fn quest_shown(&self) -> Option<&str> {
        self.quest_hovered.as_deref().or(self.quest_chosen.as_deref())
    }

    /// Brings the markers `places` in sight, on their floor if it is the same.
    fn go_to_markers(&mut self, places: &[usize]) {
        let Some(map) = &self.map else { return };
        let found: Vec<_> = places.iter().filter_map(|i| map.markers.get(*i)).map(|m| m.position).collect();
        let Some(first) = found.first() else { return };
        let floor = map.meta.floor_at(*first);
        let same = found.iter().all(|p| map.meta.floor_at(*p) == floor);
        let points: Vec<_> = found.iter().map(|p| egui::Pos2::from(map.projection.to_map(*p))).collect();
        self.show_floor(if same { floor } else { None });
        self.frame(Rect::from_points(&points));
    }

    pub(super) fn quests_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let list = self.map.as_ref().map(|m: &Loaded| quests(&m.markers)).unwrap_or_default();
        let (mut hovered, mut clicked, mut goal) = (None, None, None);
        Self::panel(ui, body, |ui| {
            if list.is_empty() {
                let text = if self.source.progress.is_none() { "quests_need_token" } else { "no_quest" };
                ui.label(RichText::new(self.t(text)).color(MUTED).size(12.0));
                return;
            }
            ui.label(RichText::new(self.t("quests_hint")).color(MUTED).size(11.5));
            for q in &list {
                ui.add_space(5.0);
                let chosen = self.quest_chosen.as_deref() == Some(&q.id);
                let name = RichText::new(&q.name).strong();
                let row = ui.add(egui::Button::selectable(chosen, if chosen { name.color(GOLD) } else { name }).wrap());
                if row.hovered() {
                    hovered = Some(q.id.clone());
                }
                if row.clicked() {
                    clicked = Some((q.id.clone(), !chosen));
                }
                for (text, places) in &q.goals {
                    let text = if text.is_empty() { self.layer_name(Layer::Quest) } else { text };
                    let row = ui.add(egui::Button::new(RichText::new(text).color(MUTED).size(11.5)).frame(false).wrap());
                    if row.hovered() {
                        hovered = Some(q.id.clone());
                    }
                    if row.clicked() {
                        goal = Some((q.id.clone(), places.clone()));
                    }
                }
            }
        });
        if hovered.is_some() || self.hover_from_panel {
            self.hover_from_panel = hovered.is_some();
            self.hover_quest(hovered);
        }
        let places = match (clicked, goal) {
            (Some((_, false)), _) => {
                (self.quest_chosen, self.pinned) = (None, None);
                return;
            }
            (Some((id, true)), _) => {
                let all = list.iter().find(|q| q.id == id).map(|q| q.goals.iter().flat_map(|(_, p)| p.clone()).collect());
                (self.quest_chosen, self.pinned) = (Some(id), None);
                all.unwrap_or_default()
            }
            (None, Some((id, places))) => {
                (self.quest_chosen, self.pinned) = (Some(id), places.first().copied());
                places
            }
            (None, None) => return,
        };
        if !self.layer_on(Layer::Quest) {
            self.save(|m| m.layers.push(Layer::Quest.id().to_owned()));
        }
        self.go_to_markers(&places);
    }

    pub(super) fn hover_quest(&mut self, quest: Option<String>) {
        if self.quest_hovered != quest {
            self.quest_hovered = quest;
            // Drawn before the panels: seen at the next image.
            self.ctx.request_repaint();
        }
    }

    /// Click on the map: the card of a marker stays, a click beside it goes.
    pub(super) fn pick(&mut self, marker: Option<usize>) {
        self.pinned = marker.filter(|m| self.pinned != Some(*m));
        self.quest_chosen = self.pinned.and_then(|i| self.map.as_ref()?.markers.get(i)?.quest.clone());
    }
}

/// Panels of the bar, in order, with the key of their name.
pub(super) const PANELS: [(Panel, &str); 3] = [(Panel::Layers, "layers"), (Panel::Quests, "quests"), (Panel::Squad, "squad")];

/// Room of a card beside `at`, on the side where there is some.
pub(super) fn card_rect(at: egui::Pos2, size: Vec2, screen: Rect) -> Rect {
    let x = if at.x + 14.0 + size.x < screen.right() { at.x + 14.0 } else { at.x - 14.0 - size.x };
    let y = (at.y + 10.0).min(screen.bottom() - size.y - 4.0).max(screen.top() + 2.0);
    Rect::from_min_size(egui::Pos2::new(x.max(screen.left() + 2.0), y), size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_map::{Shape, Vec3};

    fn goal(quest: &str, detail: &str) -> Marker {
        let position = Vec3::new(1.0, 2.0, 3.0);
        let (name, detail) = (format!("Quest {quest}"), detail.to_owned());
        Marker { layer: Layer::Quest, position, shape: Shape::Point, name, detail, rules: Vec::new(), quest: Some(quest.to_owned()) }
    }

    #[test]
    fn the_markers_of_a_quest_are_gathered() {
        let mut other = goal("a", "");
        (other.layer, other.quest) = (Layer::Boss, None);
        let list = quests(&[other, goal("a", "Find"), goal("b", "Mark"), goal("a", "Find"), goal("a", "Leave")]);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].goals, [("Find".to_owned(), vec![1, 3]), ("Leave".to_owned(), vec![4])]);
        assert_eq!((list[1].name.as_str(), list[1].goals.len()), ("Quest b", 1));
    }

    #[test]
    fn amounts_are_readable() {
        assert_eq!([grouped(5), grouped(150), grouped(2400), grouped(1_234_567)], ["5", "150", "2\u{A0}400", "1\u{A0}234\u{A0}567"]);
    }
}
