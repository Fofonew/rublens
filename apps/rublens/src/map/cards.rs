//! Cards with buttons over the map: a quest, and the list behind a number.

use super::details::card_rect;
use super::load::Loaded;
use super::paint::{BORDER, Hit, MUTED, TEXT};
use super::{MapApp, pins};
use crate::ui_kit::GOLD;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;
use ts_map::markers::{Goal, Quest, Task};
use ts_map::{Layer, Marker};

/// Nearly opaque: a card is read, not looked through.
const BACK: Color32 = Color32::from_rgba_premultiplied(18, 28, 34, 248);
const MARGIN: f32 = 10.0;
const PORTRAIT: f32 = 38.0;
const ITEM: f32 = 26.0;
const BUTTON: f32 = 25.0;
const ROW: f32 = 40.0;

/// What was asked on a card.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Close,
    Wiki(String),
    Hide(String),
    /// One more of an objective.
    Done(String),
    /// A marker chosen in a list.
    Show(usize),
}

/// File of the portrait of a trader, and of the picture of an item. `None` for
/// an identifier that is not one: it becomes a file name.
pub(super) fn picture_of(id: &str, item: bool) -> Option<String> {
    let safe = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric());
    safe.then(|| if item { format!("{id}-grid-image") } else { id.to_owned() })
}

impl MapApp {
    fn quest_of(map: &Loaded, marker: usize) -> Option<(&Quest, Option<&Goal>)> {
        let id = map.markers.get(marker)?.quest.as_ref()?;
        let quest = map.quests.iter().find(|q| q.id == *id)?;
        Some((quest, quest.goals.iter().find(|g| g.places.contains(&marker))))
    }

    /// A picture, or an empty frame until it is there. `wanted`: the missing
    /// ones, asked for after the drawing.
    pub(super) fn picture(&self, p: &egui::Painter, name: Option<String>, rect: Rect, round: bool, wanted: &mut Vec<String>) {
        let radius = if round { rect.width() / 2.0 } else { 3.0 };
        p.rect(rect, radius, super::GROUND, Stroke::new(1.0, BORDER), StrokeKind::Outside);
        let Some(name) = name else { return };
        match self.pictures.get(&name) {
            Some(Some(texture)) => {
                let [w, h] = texture.resolution().map(|v| v as f32);
                // Items keep their shape; portraits are square.
                let size = Vec2::new(w, h) * (rect.width() / w.max(h).max(1.0));
                let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let shape = egui::epaint::RectShape::filled(Rect::from_center_size(rect.center(), size), radius, Color32::WHITE);
                p.add(shape.with_texture(texture.id(), whole));
            }
            _ => wanted.push(name),
        }
    }

    /// Words of an objective, that say when the quest can do without it.
    pub(super) fn goal_text(&self, text: &str, optional: bool) -> String {
        if optional { format!("{} · {text}", self.t("optional")) } else { text.to_owned() }
    }

    fn task_name(&self, task: Option<Task>) -> &'static str {
        self.t(match task {
            None | Some(Task::Visit) => "task_visit",
            Some(Task::Find) => "task_find",
            Some(Task::Plant) => "task_plant",
            Some(Task::Mark) => "task_mark",
            Some(Task::Shoot) => "task_shoot",
            Some(Task::Act) => "task_act",
        })
    }

    /// Frame of a card that takes the mouse: the map behind does not move.
    fn frame_of(ui: &egui::Ui, name: &str, rect: Rect, pinned: bool) {
        ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag());
        ui.painter().rect(rect, 6.0, BACK, Stroke::new(1.0, if pinned { GOLD } else { BORDER }), StrokeKind::Inside);
    }

    /// Cross at the top right of a card.
    fn cross(ui: &egui::Ui, card: Rect, name: &str) -> bool {
        let at = card.right_top() + Vec2::new(-14.0, 14.0);
        let r = ui.interact(Rect::from_center_size(at, Vec2::splat(20.0)), ui.scope_id().with((name, "close")), Sense::click());
        let pen = Stroke::new(1.5, if r.hovered() { Color32::WHITE } else { MUTED });
        for x in [-4.0, 4.0] {
            ui.painter().line_segment([at + Vec2::new(x, -4.0), at + Vec2::new(-x, 4.0)], pen);
        }
        r.clicked()
    }

    /// Card of an objective beside its marker, at `at`. Gives its rectangle.
    pub(super) fn quest_card(
        &self,
        ui: &mut egui::Ui,
        map: &Loaded,
        marker: usize,
        at: Pos2,
        (screen, pinned): (Rect, bool),
        wanted: &mut Vec<String>,
    ) -> Option<(Rect, Option<Asked>)> {
        let m = map.markers.get(marker)?;
        let (quest, goal) = Self::quest_of(map, marker)?;
        let clear = self.clear(screen);
        let width = (clear.width() * 0.6).clamp(200.0, 300.0);
        let inner = width - 2.0 * MARGIN;
        let p = ui.painter().with_clip_rect(screen);
        let text = |text: &str, size: f32, color: Color32, width: f32| p.layout(text.to_owned(), FontId::proportional(size), color, width);
        let title = text(&quest.name, 15.0, GOLD, inner - PORTRAIT - 28.0);
        let trader = text(&quest.trader_name, 12.0, MUTED, inner - PORTRAIT - 8.0);
        let head = (title.size().y + trader.size().y + 2.0).max(PORTRAIT);
        // The buttons always fit: in a small window, the end of the text goes.
        let base = 2.0 * MARGIN + head + 30.0 + BUTTON + 4.0;
        let mut room = clear.height() - 6.0 - base;
        let mut detail = egui::text::LayoutJob::simple(m.detail.clone(), FontId::proportional(13.0), TEXT, inner);
        detail.wrap.max_rows = ((room / 18.0) as usize).max(1);
        let detail = p.layout_job(detail);
        let detail_height = if m.detail.is_empty() { 0.0 } else { detail.size().y + 6.0 };
        room -= detail_height;
        let (items, keys) = goal.map_or((&[][..], &[][..]), |g| (&g.items, &g.keys));
        let mut items: Vec<(&str, Arc<egui::Galley>)> =
            items.iter().map(|(id, name)| (id.as_str(), text(name, 12.5, TEXT, inner - ITEM - 8.0))).collect();
        let mut keys: Vec<_> = keys.iter().map(|k| text(&self.t("rule_key").replace("{}", k), 12.0, MUTED, inner)).collect();
        let item_height = |g: &Arc<egui::Galley>| g.size().y.max(ITEM) + 5.0;
        let whole = items.len() + keys.len();
        let mut used = 0.0;
        let mut fits = |h: f32| {
            let fits = used + h <= room;
            used += if fits { h } else { 0.0 };
            fits
        };
        items.retain(|(_, g)| fits(item_height(g)));
        keys.retain(|g| fits(g.size().y + 4.0));
        let cut = items.len() + keys.len() < whole;
        let height = base + detail_height + used;
        let card = card_rect(at, Vec2::new(width, height), clear);
        let name = if pinned { "quest_pinned" } else { "quest_hovered" };
        Self::frame_of(ui, name, card, pinned);
        let mut asked = (pinned && Self::cross(ui, card, name)).then_some(Asked::Close);

        let (left, mut y) = (card.left() + MARGIN, card.top() + MARGIN);
        let portrait = Rect::from_min_size(Pos2::new(left, y), Vec2::splat(PORTRAIT));
        self.picture(&p, picture_of(&quest.trader, false), portrait, true, wanted);
        let beside = left + PORTRAIT + 8.0;
        let below = y + title.size().y + 2.0;
        p.galley(Pos2::new(beside, y), title, GOLD);
        p.galley(Pos2::new(beside, below), trader, MUTED);
        y += head + 8.0;
        pins::badge_of(&p, m, Pos2::new(left + 8.0, y + 8.0), 8.0);
        let mut kind = self.task_name(m.task).to_uppercase();
        if m.optional {
            kind = format!("{kind} · {}", self.t("optional").to_uppercase());
        }
        p.text(Pos2::new(left + 22.0, y + 8.0), Align2::LEFT_CENTER, kind, FontId::proportional(11.0), MUTED);
        if cut {
            p.text(Pos2::new(card.right() - MARGIN, y + 8.0), Align2::RIGHT_CENTER, "…", FontId::proportional(13.0), MUTED);
        }
        y += 22.0;
        if !m.detail.is_empty() {
            let h = detail.size().y;
            p.galley(Pos2::new(left, y), detail, TEXT);
            y += h + 6.0;
        }
        for (id, name) in items {
            let h = item_height(&name) - 5.0;
            let icon = Rect::from_min_size(Pos2::new(left, y + (h - ITEM) / 2.0), Vec2::splat(ITEM));
            self.picture(&p, picture_of(id, true), icon, false, wanted);
            p.galley(Pos2::new(left + ITEM + 8.0, y + (h - name.size().y) / 2.0), name, TEXT);
            y += h + 5.0;
        }
        for key in keys {
            let h = key.size().y;
            p.galley(Pos2::new(left, y), key, MUTED);
            y += h + 4.0;
        }
        y += 4.0;
        let step = m.objective.as_ref().and_then(|o| quest.goals.iter().flat_map(|g| &g.steps).find(|s| s.id == *o));
        let columns = if step.is_some() { 3.0 } else { 2.0 };
        let column = (inner - 6.0 * (columns - 1.0)) / columns;
        // Apart from `ui`, which numbers its widgets: a card that comes or goes
        // would change those of the panels, and a field would lose the keyboard.
        let apart = egui::UiBuilder::new().layer_id(ui.layer_id()).max_rect(card).style(ui.style().clone());
        let ui = &mut egui::Ui::new(ui.ctx().clone(), ui.scope_id().with((name, "buttons")), apart);
        let mut x = left;
        let mut button = |ui: &mut egui::Ui, text: RichText, hint: &str| {
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(column, BUTTON));
            x += column + 6.0;
            ui.put(rect, egui::Button::new(text.size(12.5))).on_hover_text(self.t(hint)).clicked()
        };
        if let Some(step) = step {
            let so_far = step.count - self.counts.left(&step.id, step.count);
            let text = if step.count > 1 { format!("+1 ({so_far}/{})", step.count) } else { self.t("step_done").to_owned() };
            if button(ui, RichText::new(text).color(GOLD), "step_done_hint") {
                asked = Some(Asked::Done(step.id.clone()));
            }
        }
        if button(ui, RichText::new(self.t("quest_wiki")), "quest_wiki_hint") {
            asked = Some(Asked::Wiki(quest.id.clone()));
        }
        if button(ui, RichText::new(self.t("quest_hide")), "quest_hide_hint") {
            asked = Some(Asked::Hide(quest.id.clone()));
        }
        Some((card, asked))
    }

    /// Card of any other marker: its name, and what it asks for. Pinned, it
    /// has a cross; else it lets the mouse through.
    pub(super) fn place_card(&self, ui: &mut egui::Ui, m: &Marker, at: Pos2, screen: Rect, pinned: bool) -> Option<Asked> {
        let clear = self.clear(screen);
        let widest = (clear.width() * 0.6).clamp(180.0, 280.0) - 2.0 * MARGIN;
        let p = ui.painter().with_clip_rect(screen);
        let text = |text: &str, size: f32, color: Color32, width: f32| p.layout(text.to_owned(), FontId::proportional(size), color, width);
        let layer = if m.shared { self.t("layer_shared") } else { self.layer_name(m.layer) };
        let title = text(if m.name.is_empty() { layer } else { &m.name }, 14.5, Color32::WHITE, widest - 24.0);
        let kind = (!m.name.is_empty()).then(|| text(layer, 11.5, pins::accent(m), widest - 24.0));
        let (rules, remarks) = self.details(m);
        let rules: Vec<_> = rules.iter().map(|(icon, t)| (*icon, text(t, 13.0, TEXT, widest - 24.0))).collect();
        let remarks: Vec<_> = remarks.iter().map(|t| text(t, 12.0, MUTED, widest)).collect();
        let rule_height = |g: &Arc<egui::Galley>| g.size().y.max(18.0) + 4.0;

        let head = title.size().y + kind.as_ref().map_or(0.0, |k| k.size().y + 1.0);
        let body = rules.iter().map(|(_, g)| rule_height(g)).sum::<f32>() + remarks.iter().map(|g| g.size().y + 4.0).sum::<f32>();
        let gap = if body > 0.0 { 6.0 } else { 0.0 };
        let wide = [title.size().x + 24.0, kind.as_ref().map_or(0.0, |k| k.size().x)];
        let wide = wide.into_iter().chain(rules.iter().map(|(_, g)| g.size().x + 24.0)).chain(remarks.iter().map(|g| g.size().x));
        let size = Vec2::new(wide.fold(0.0, f32::max), head + gap + body) + Vec2::splat(2.0 * MARGIN);
        let card = card_rect(at, size, clear);
        let mut asked = None;
        if pinned {
            Self::frame_of(ui, "place", card, true);
            asked = Self::cross(ui, card, "place").then_some(Asked::Close);
        } else {
            p.rect(card, 6.0, BACK, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        }
        let (left, mut y) = (card.left() + MARGIN, card.top() + MARGIN);
        let write = |x: f32, y: f32, g: Arc<egui::Galley>| p.galley(Pos2::new(x, y), g, TEXT);
        write(left, y, title.clone());
        if let Some(kind) = kind {
            write(left, y + title.size().y + 1.0, kind);
        }
        y += head + gap;
        for (icon, line) in rules {
            let height = rule_height(&line);
            pins::condition(&p, icon, Pos2::new(left + 9.0, y + 9.0), 12.0);
            write(left + 24.0, y + (18.0 - line.size().y).max(0.0) / 2.0, line);
            y += height;
        }
        for line in remarks {
            let height = line.size().y + 4.0;
            write(left, y, line);
            y += height;
        }
        asked
    }

    /// What is behind a number, one line each.
    pub(super) fn group_card(
        &self,
        ui: &mut egui::Ui,
        map: &Loaded,
        group: &[usize],
        at: Pos2,
        screen: Rect,
        wanted: &mut Vec<String>,
    ) -> Option<Asked> {
        let of = |i: &usize| map.markers.get(*i);
        let layer = of(group.first()?)?.layer;
        let clear = self.clear(screen);
        let width = (clear.width() * 0.6).clamp(200.0, 310.0);
        // What does not fit is counted: a closer look splits the group.
        let room = (((clear.height() - 70.0) / ROW) as usize).clamp(1, 8);
        let shown = &group[..group.len().min(room)];
        let more = group.len() - shown.len();
        let height = 34.0 + shown.len() as f32 * ROW + if more > 0 { 20.0 } else { 0.0 } + 4.0;
        let card = card_rect(at, Vec2::new(width, height), clear);
        Self::frame_of(ui, "group", card, true);
        let mut asked = Self::cross(ui, card, "group").then_some(Asked::Close);
        let p = ui.painter().with_clip_rect(screen);
        let title = self.t(if layer == Layer::Quest { "objectives_here" } else { "markers_here" });
        let title = title.replace("{}", &group.len().to_string());
        p.text(card.left_top() + Vec2::new(MARGIN, 14.0), Align2::LEFT_CENTER, title, FontId::proportional(12.0), MUTED);
        let line = |text: &str, size: f32, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width - 62.0);
            p.layout_job(job)
        };
        for (n, i) in shown.iter().enumerate() {
            let Some(m) = of(i) else { continue };
            let row = Rect::from_min_size(card.left_top() + Vec2::new(4.0, 30.0 + n as f32 * ROW), Vec2::new(width - 8.0, ROW - 2.0));
            let r = ui.interact(row, ui.scope_id().with(("group", n)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.hovered() {
                p.rect_filled(row, 4.0, Color32::from_white_alpha(16));
            }
            if r.clicked() {
                asked = Some(Asked::Show(*i));
            }
            let icon = Pos2::new(row.left() + 20.0, row.center().y);
            match Self::quest_of(map, *i) {
                Some((quest, _)) => {
                    let portrait = Rect::from_center_size(icon, Vec2::splat(28.0));
                    self.picture(&p, picture_of(&quest.trader, false), portrait, true, wanted);
                    pins::badge_of(&p, m, icon + Vec2::splat(11.0), 8.0);
                }
                None => pins::badge_of(&p, m, icon, 11.0),
            }
            let (name, detail) = self.line_of(m);
            let x = row.left() + 42.0;
            let name = line(name, 13.0, TEXT);
            if detail.is_empty() {
                p.galley(Pos2::new(x, row.center().y - name.size().y / 2.0), name, TEXT);
            } else {
                p.galley(Pos2::new(x, row.top() + 3.0), name, TEXT);
                p.galley(Pos2::new(x, row.top() + 20.0), line(&self.goal_text(detail, m.optional), 11.5, MUTED), MUTED);
            }
        }
        if more > 0 {
            let text = self.t("more_here").replace("{}", &more.to_string());
            p.text(card.left_bottom() + Vec2::new(MARGIN, -12.0), Align2::LEFT_CENTER, text, FontId::proportional(11.5), MUTED);
        }
        asked
    }

    fn line_of<'a>(&self, m: &'a Marker) -> (&'a str, &'a str) {
        if m.name.is_empty() { (self.layer_name(m.layer), "") } else { (&m.name, &m.detail) }
    }

    /// Click on the map.
    pub(super) fn click(&mut self, hit: Option<Hit>) {
        match hit {
            Some(Hit::Group(g)) => {
                self.pick(None);
                self.group = (self.group.as_ref() != Some(&g)).then_some(g);
            }
            Some(Hit::Marker(i)) => {
                self.group = None;
                self.pick(Some(i));
            }
            None => {
                self.group = None;
                self.pick(None);
            }
        }
    }

    pub(super) fn answer(&mut self, asked: Asked) {
        match asked {
            Asked::Close => self.click(None),
            Asked::Show(i) => {
                self.group = None;
                if self.pinned != Some(i) {
                    self.pick(Some(i));
                }
            }
            Asked::Hide(id) => {
                // The card of another quest stays.
                if self.quest_chosen.as_ref() == Some(&id) {
                    self.pick(None);
                }
                self.hover_card = None;
                self.hover_quest(None);
                self.show_quest(&id, false);
            }
            Asked::Done(objective) => self.say_one(&objective),
            Asked::Wiki(id) => {
                let Some(quest) = self.map.as_ref().and_then(|m| m.quests.iter().find(|q| q.id == id)) else { return };
                let page = ts_core::needs::Quest { name: quest.name.clone(), wiki_page: quest.wiki_page.clone(), ..Default::default() };
                let interface = self.source.locale;
                let language = self.store.as_ref().map_or(interface, |s| s.get().wiki.quest_locale(interface));
                if let Some(url) = ts_core::wiki::quest_url(&page) {
                    crate::app::open_quest_page(url, language);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_name_stays_in_its_folder() {
        assert_eq!(picture_of("54cb50c76803fa8b248b4571", false).as_deref(), Some("54cb50c76803fa8b248b4571"));
        assert_eq!(picture_of("5a1", true).as_deref(), Some("5a1-grid-image"));
        assert_eq!((picture_of("../x", false), picture_of("", true)), (None, None));
    }
}
