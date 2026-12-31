//! Conditions of the extracts in words, and the quests of the map.

use super::icons::Icon;
use super::pins::rule_icon;
use super::{MapApp, Panel, has_keyboard};
use crate::theme::{self, color, size, space};
use crate::ui::{self, Row, Tone};
use eframe::egui::{self, Rect, RichText, Vec2};
use ts_core::GameMode;
use ts_map::markers::{Quest, QuestState};
use ts_map::{Layer, Marker, Rule};

const INDENT: f32 = 32.0;

/// Is a quest on the map? A choice made by hand wins over the tracker, until
/// the quest is over: what is over is only shown for the time of the window
/// (`again`).
fn shown(quest: &Quest, chosen: Option<bool>, again: bool) -> bool {
    match quest.state {
        QuestState::Done | QuestState::Closed => again,
        QuestState::Open => chosen.unwrap_or(true),
        QuestState::Blocked { .. } | QuestState::Unknown => chosen.unwrap_or(false),
    }
}

/// Does a quest have every word of the search, itself normalized?
fn matches(quest: &Quest, search: &str) -> bool {
    search.split(' ').all(|word| quest.search.contains(word))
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
            Rule::Sometimes => self.t("rule_sometimes").to_owned(),
            Rule::Window(from, to) => self.t("rule_window").replace("{from}", &from.to_string()).replace("{to}", &to.to_string()),
            Rule::Skill(skill, level) => {
                // One this version does not know keeps its English name.
                let name = self.texts.find(&format!("map.skill_{}", skill.to_lowercase())).unwrap_or(skill);
                self.t("rule_skill").replace("{skill}", name).replace("{level}", &level.to_string())
            }
            Rule::Activate => self.t("rule_activate").to_owned(),
            Rule::Unclear => self.t("rule_unclear").to_owned(),
            Rule::Step(text) => text.clone(),
        }
    }

    /// The condition in a word, beside the name of the extract. `None` when
    /// the name already says it.
    fn rule_tag(&self, rule: &Rule, name: &str) -> Option<String> {
        let key = match rule {
            Rule::Pay { amount, currency } => return Some(format!("{}\u{A0}{currency}", grouped(*amount))),
            Rule::After(minutes) => return Some(format!("{minutes} min")),
            Rule::Vehicle | Rule::Train(..) | Rule::Window(..) | Rule::Sometimes | Rule::Unclear | Rule::Unknown => return None,
            Rule::Chance(percent) => return Some(format!("{percent}\u{A0}%")),
            // "(Co-op)", "(Flare)".
            Rule::Coop | Rule::Flare if name.contains('(') => return None,
            Rule::Coop => "tag_coop",
            Rule::Flare | Rule::GreenFlares => "tag_flare",
            Rule::Give { .. } | Rule::Carry(_) => "tag_item",
            Rule::Key(_) => "tag_key",
            Rule::NoBackpack => "tag_no_backpack",
            Rule::NoArmor => "tag_no_armor",
            Rule::Step(_) | Rule::Activate => "tag_step",
            Rule::Skill(..) => "tag_skill",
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

    /// What the card of a marker says under its name: conditions with their
    /// icon, then remarks.
    pub(super) fn details<'a>(&'a self, m: &'a Marker) -> (Vec<(Icon, String)>, Vec<&'a str>) {
        let rules = m.rules.iter().map(|r| (rule_icon(r), self.rule_text(r))).collect();
        let mut remarks = Vec::new();
        if !m.detail.is_empty() {
            remarks.push(m.detail.as_str());
        }
        if matches!(m.layer, Layer::ExtractPmc | Layer::ExtractScav) {
            if m.rules.is_empty() {
                remarks.push(self.t("no_known_rule"));
            }
            if m.layer == Layer::ExtractPmc
                && !m.defined
                && self.source.mode == GameMode::Season
                && !self.map.as_ref().is_some_and(|m| m.season_complete)
            {
                remarks.push(self.t("season_rules"));
            }
        }
        (rules, remarks)
    }

    /// The quest brought out: under the cursor, else the chosen one. One
    /// without a place would only fade the others.
    pub(super) fn quest_shown(&self) -> Option<&str> {
        let quest = self.quest_hovered.as_deref().or(self.quest_chosen.as_deref())?;
        let mut markers = self.map.as_ref()?.markers.iter().enumerate();
        let placed = markers.any(|(i, m)| m.quest.as_deref() == Some(quest) && !self.finished.contains(&i));
        placed.then_some(quest)
    }

    /// Brings the markers `places` in sight, on their floor if it is the same.
    pub(super) fn go_to_markers(&mut self, places: &[usize]) {
        let Some(map) = &self.map else { return };
        let found: Vec<_> =
            places.iter().filter(|i| !self.finished.contains(i)).filter_map(|i| map.markers.get(*i)).map(|m| m.position).collect();
        let Some(first) = found.first() else { return };
        let floor = map.meta.floor_at(*first);
        let same = found.iter().all(|p| map.meta.floor_at(*p) == floor);
        let points: Vec<_> = found.iter().map(|p| egui::Pos2::from(map.projection.to_map(*p))).collect();
        self.show_floor(if same { floor } else { None });
        self.frame(Rect::from_points(&points));
    }

    /// Quests on the map, after a change of the map, the tracker or a box.
    pub(super) fn choose_quests(&mut self) {
        let chosen = self.settings.quests.get(self.source.mode.api_path());
        let on = |q: &&Quest| shown(q, chosen.and_then(|c| c.get(&q.id)).copied(), self.quests_again.contains(&q.id));
        self.quests_on =
            self.map.iter().flat_map(|m| m.quests.iter().chain(m.by_map.values().flatten())).filter(on).map(|q| q.id.clone()).collect();
    }

    /// A box ticked or not.
    pub(super) fn show_quest(&mut self, id: &str, on: bool) {
        let Some(quest) = self.map.as_ref().and_then(|m| m.quests.iter().find(|q| q.id == id)) else { return };
        if matches!(quest.state, QuestState::Done | QuestState::Closed) {
            if on {
                self.quests_again.insert(id.to_owned());
            } else {
                self.quests_again.remove(id);
            }
        } else {
            // What the tracker says already is not kept.
            let kept = on != shown(quest, None, false);
            let mode = self.source.mode.api_path();
            self.save(|m| {
                let chosen = m.quests.entry(mode.to_owned()).or_default();
                chosen.remove(id);
                if kept {
                    chosen.insert(id.to_owned(), on);
                }
            });
        }
        if on {
            self.turn_on(Layer::Quest);
        }
        self.choose_quests();
    }

    pub(super) fn turn_on(&mut self, layer: Layer) {
        if !self.layer_on(layer) {
            self.save(|m| m.layers.push(layer.id().to_owned()));
        }
    }

    /// Why a quest is not among those of the player.
    fn quest_note(&self, quest: &Quest) -> Option<String> {
        Some(match &quest.state {
            QuestState::Unknown | QuestState::Open if quest.is_left(&self.counts) => return None,
            QuestState::Unknown | QuestState::Open => self.t("quest_done_here").to_owned(),
            QuestState::Done => self.t("quest_done").to_owned(),
            QuestState::Closed => self.t("quest_closed").to_owned(),
            QuestState::Blocked { after, level, more } => {
                let mut parts = vec![self.t("quest_blocked").to_owned()];
                parts.extend(level.map(|l| self.t("quest_level").replace("{}", &l.to_string())));
                parts.extend(
                    more.as_ref().map(|(left, trader)| self.t("quest_more").replace("{n}", &left.to_string()).replace("{trader}", trader)),
                );
                if !after.is_empty() {
                    parts.push(self.t("quest_after").replace("{}", &after.join(", ")));
                }
                parts.join(" · ")
            }
        })
    }

    pub(super) fn quests_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let (mut hovered, mut clicked, mut goal, mut ticked) = (None, None, None, None);
        let mut search = std::mem::take(&mut self.quest_search);
        let (mut typing, mut emptied) = (false, false);
        let list = self.map.as_ref().map_or(&[][..], |m| &m.quests);
        Self::panel(ui, body, |ui| {
            let field = ui::field(&mut search).hint_text(self.t("quest_search")).desired_width(f32::INFINITY);
            typing = has_keyboard(&ui.add(field));
            let words = ts_core::text::normalize(&search);
            let hint = if self.source.progress.is_none() { "quests_need_token" } else { "quests_hint" };
            ui::caption(ui, self.t(hint));
            let (mine, others): (Vec<&Quest>, Vec<&Quest>) =
                list.iter().filter(|q| matches(q, &words)).partition(|q| q.state == QuestState::Open && q.is_left(&self.counts));
            if mine.is_empty() && others.is_empty() {
                let (text, clear) = if words.is_empty() { ("no_quest", None) } else { ("quest_not_found", Some(self.t("quest_clear"))) };
                emptied = ui::placeholder(ui, Tone::Neutral, self.t(text), clear);
            }
            let other_title = if self.source.progress.is_none() { "quests_all" } else { "quests_other" };
            for (title, part) in [("quests_mine", mine), (other_title, others)] {
                if part.is_empty() {
                    continue;
                }
                ui.add_space(space::S);
                ui.label(RichText::new(format!("{} ({})", self.t(title), part.len())).font(theme::strong()));
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.spacing_mut().interact_size.y = size::ROW;
                for q in part {
                    let chosen = self.quest_chosen.as_deref() == Some(&q.id);
                    let mut on = self.quests_on.contains(&q.id);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::XS;
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        if ui::checkbox(ui, &mut on, "").on_hover_text(self.t("quest_tick")).changed() {
                            ticked = Some((q.id.clone(), on));
                        }
                        let row = ui.add(Row::new(&q.name, chosen));
                        if row.hovered() {
                            hovered = Some(q.id.clone());
                        }
                        if row.clicked() {
                            clicked = Some((q.id.clone(), !chosen));
                        }
                    });
                    if let Some(note) = self.quest_note(q) {
                        ui.horizontal(|ui| {
                            ui.add_space(INDENT);
                            ui.add(egui::Label::new(RichText::new(note).font(theme::small()).color(color::TEXT_SECONDARY)).wrap());
                        });
                    }
                    // The others would push the rest of the list far away.
                    if !chosen {
                        continue;
                    }
                    for g in &q.goals {
                        let text = if g.text.is_empty() { self.layer_name(Layer::Quest) } else { &g.text };
                        let text = RichText::new(self.goal_text(text, g.optional)).font(theme::small()).color(color::TEXT_SECONDARY);
                        let text = if !q.is_over() && g.is_done(&self.counts) { text.strikethrough() } else { text };
                        let row = ui::text_row(ui, text, INDENT);
                        if row.hovered() {
                            hovered = Some(q.id.clone());
                        }
                        if row.clicked() {
                            goal = Some((q.id.clone(), g.places.clone()));
                        }
                    }
                }
            }
        });
        let all_places = |id: &str| -> Vec<usize> {
            list.iter().find(|q| q.id == id).map(|q| q.goals.iter().flat_map(|g| g.places.clone()).collect()).unwrap_or_default()
        };
        let go = match (clicked, goal) {
            (Some((id, true)), _) => {
                let places = all_places(&id);
                Some((Some(id), None, places))
            }
            (Some((_, false)), _) => Some((None, None, Vec::new())),
            (None, Some((id, places))) => Some((Some(id), places.first().copied(), places)),
            (None, None) => None,
        };
        if emptied {
            search.clear();
        }
        self.quest_search = search;
        self.typing |= typing;
        if hovered.is_some() || self.hover_from_panel {
            self.hover_from_panel = hovered.is_some();
            self.hover_quest(hovered);
        }
        if let Some((id, on)) = ticked {
            self.show_quest(&id, on);
        }
        if let Some((quest, pinned, places)) = go {
            (self.quest_chosen, self.pinned, self.group) = (quest, pinned, None);
            if !places.is_empty() {
                self.turn_on(Layer::Quest);
                self.go_to_markers(&places);
            }
        }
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
pub(super) const PANELS: [(Panel, &str); 4] =
    [(Panel::Layers, "layers"), (Panel::Quests, "quests"), (Panel::Plan, "plan"), (Panel::Squad, "squad")];

/// Room of a card beside `at`, on the side where there is some.
pub(super) fn card_rect(at: egui::Pos2, size: Vec2, screen: Rect) -> Rect {
    let x = if at.x + 14.0 + size.x < screen.right() { at.x + 14.0 } else { at.x - 14.0 - size.x };
    let y = (at.y + 10.0).min(screen.bottom() - size.y - 4.0).max(screen.top() + 2.0);
    Rect::from_min_size(egui::Pos2::new(x.max(screen.left() + 2.0), y), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quest(state: QuestState) -> Quest {
        Quest {
            id: "q".into(),
            name: "Q".into(),
            state,
            search: "livraison rapide fast delivery".into(),
            trader: String::new(),
            trader_name: String::new(),
            wiki_page: None,
            goals: Vec::new(),
        }
    }

    #[test]
    fn the_tracker_chooses_until_the_player_does() {
        let blocked = || QuestState::Blocked { after: Vec::new(), level: Some(9), more: None };
        let on = |state, chosen| shown(&quest(state), chosen, false);
        assert!(on(QuestState::Open, None) && !on(blocked(), None) && !on(QuestState::Unknown, None));
        assert!(!on(QuestState::Open, Some(false)) && on(blocked(), Some(true)) && on(QuestState::Unknown, Some(true)));
        assert!(!on(QuestState::Done, Some(true)), "ticked before it was done: it goes");
        assert!(shown(&quest(QuestState::Done), None, true));
    }

    #[test]
    fn a_quest_is_found_by_its_words() {
        let q = quest(QuestState::Open);
        assert!(["", "rapide", "del fast", "livr"].iter().all(|s| matches(&q, s)));
        assert!(!matches(&q, "fast slow"));
    }

    #[test]
    fn amounts_are_readable() {
        assert_eq!([grouped(5), grouped(150), grouped(2400), grouped(1_234_567)], ["5", "150", "2\u{A0}400", "1\u{A0}234\u{A0}567"]);
    }
}
