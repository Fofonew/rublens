//! Panel that prepares the raid: what to take, then what to do, ticked as it
//! is done.

use super::cards::picture_of;
use super::icons::{self, Icon};
use super::load::Loaded;
use super::paint::{MUTED, TEXT};
use super::{MapApp, mtime_of};
use crate::ui_kit::{self, BORDER, GOLD, GREEN, WARNING};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::collections::{HashMap, HashSet};
use ts_core::Counts;
use ts_core::progress::Step;
use ts_data::steps::{self, Receipts};
use ts_data::{TrackerError, TrackerState};
use ts_map::Layer;
use ts_map::markers::{Goal, Need, Objective, Quest};
use ts_scan::Owned;

const PICTURE: f32 = 40.0;
/// Pictures side by side.
const COLUMNS: usize = 4;
const TILE: f32 = 70.0;

/// Height of the name of a quest.
const QUEST_ROW: f32 = 32.0;

/// Identifier of the row of a quest.
pub(super) fn quest_id(quest: &str) -> egui::Id {
    egui::Id::unique(("plan quest", quest))
}

/// New number of an objective, and whether it is done.
pub(super) type Said = (String, u32, bool);

/// Something to take, for all the quests that need it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Packed {
    pub need: Need,
    pub quests: Vec<String>,
}

/// What to take for these quests, one entry per item. The order only depends
/// on the names: nothing moves when the stash changes.
pub(super) fn pack<'a>(quests: impl Iterator<Item = &'a Quest>, counts: &Counts) -> Vec<Packed> {
    let mut all: Vec<Packed> = Vec::new();
    for q in quests {
        for need in q.bring(counts) {
            match all.iter_mut().find(|p| p.need.is_same(&need)) {
                Some(known) => {
                    // The same key opens for both quests.
                    known.need.count = if need.key { 1 } else { known.need.count + need.count };
                    known.need.places.extend(need.places);
                    known.quests.push(q.name.clone());
                }
                None => all.push(Packed { need, quests: vec![q.name.clone()] }),
            }
        }
    }
    all.sort_by(|a, b| (a.need.key, &a.need.name).cmp(&(b.need.key, &b.need.name)));
    all
}

/// What the panel shows: identifiers of quests, and things to take.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Layout {
    map: String,
    pub to_do: Vec<String>,
    pub done: Vec<String>,
    pub pack: Vec<Packed>,
}

/// How many of the items that do are in the stash.
pub(super) fn owned(need: &Need, stash: &HashMap<String, Owned>) -> u32 {
    need.items.iter().filter_map(|id| stash.get(id)).map(|o| o.total).sum()
}

/// Markers of what is done, or of quests with nothing left on the map.
pub(super) fn finished(map: &Loaded, counts: &Counts) -> HashSet<usize> {
    let over: HashSet<&str> = map.quests.iter().filter(|q| !q.is_over() && !q.is_left(counts)).map(|q| q.id.as_str()).collect();
    let done = |m: &ts_map::Marker| {
        m.objective.as_ref().is_some_and(|o| counts.done.contains(o)) || m.quest.as_deref().is_some_and(|q| over.contains(q))
    };
    map.markers.iter().enumerate().filter(|(_, m)| done(m)).map(|(i, _)| i).collect()
}

/// What to say when the player ticks a whole goal, or takes it back: only what
/// changes.
fn whole(goal: &Goal, counts: &Counts, done: bool) -> Vec<Said> {
    let to_say = |s: &&Objective| counts.state(&s.id) != (0, done);
    goal.steps.iter().filter(to_say).map(|s| (s.id.clone(), if done { s.count } else { 0 }, done)).collect()
}

/// One more or one less.
fn one(goal: &Goal, counts: &Counts, more: bool) -> Vec<Said> {
    goal.one(counts, more).map(|(s, n)| (s.id.clone(), n, n == s.count)).into_iter().collect()
}

impl MapApp {
    /// Quests ticked with something left to do on this map.
    pub(super) fn to_do(&self) -> impl Iterator<Item = &Quest> {
        let quests = self.map.iter().flat_map(|m| &m.quests);
        quests.filter(|q| self.quests_on.contains(&q.id) && q.is_left(&self.counts))
    }

    /// Reads again what the tracker, the player and the stash say, if one of
    /// their files changed. Whether one did.
    pub(super) fn follow_player(&mut self) -> bool {
        let mode = self.source.mode;
        let files = steps::files(&self.paths.cache_dir, mode).into_iter().chain([crate::app::stash_file(&self.paths, mode)]);
        let now = (mode, files.map(|f| mtime_of(&f)).collect::<Vec<_>>());
        if self.player_files.as_ref() == Some(&now) {
            return false;
        }
        self.player_files = Some(now);
        self.read_player();
        true
    }

    pub(super) fn read_player(&mut self) {
        let Some(store) = &self.store else { return };
        let (mode, cache) = (self.source.mode, &self.paths.cache_dir);
        let said = steps::unsettled(cache, mode);
        let settings = store.get();
        let sends = settings.progress.send_objectives;
        let token = settings.progress.mode(mode).token.token_for(mode).map(str::to_owned);
        self.told = TrackerState::load(cache, mode, token.as_deref()).progress.map(|p| p.objectives).unwrap_or_default();
        let mut counts = self.told.clone();
        counts.correct(&said);
        self.send_error = Receipts::load(cache, mode).error.filter(|_| sends && token.is_some());
        self.stash = crate::app::stash_owned(&self.paths, mode);
        self.use_counts(counts);
    }

    fn use_counts(&mut self, counts: Counts) {
        self.counts = counts;
        self.hide_finished();
    }

    /// What is done leaves the map, with its card.
    pub(super) fn hide_finished(&mut self) {
        self.finished = self.map.as_ref().map(|m| finished(m, &self.counts)).unwrap_or_default();
        if self.pinned.is_some_and(|i| self.finished.contains(&i)) {
            self.pick(None);
        }
        if self.hover_card.is_some_and(|(i, _)| self.finished.contains(&i)) {
            self.hover_card = None;
            self.hover_quest(None);
        }
    }

    /// The player says how far they are: it counts at once here, then in the
    /// application, which tells the tracker.
    pub(super) fn say_done(&mut self, said: &[Said]) {
        let mut counts = self.counts.clone();
        for (id, count, done) in said {
            counts.set(id, *count, *done);
        }
        self.use_counts(counts);
        if self.store.is_none() {
            return;
        }
        let (mode, cache) = (self.source.mode, &self.paths.cache_dir);
        let mut all = steps::read(cache, mode).unwrap_or_default();
        for (id, count, done) in said {
            let step = Step::new(*count, *done, ts_core::time::now_unix_ms(), all.get(id), self.told.state(id));
            all.insert(id.clone(), step);
        }
        let written = steps::write(cache, mode, &mut all);
        self.not_saved = written.is_err();
        if let Err(e) = written {
            tracing::warn!("objectives not saved: {e}");
        }
        if self.worker.is_some() {
            ts_overlay::notify_running(ts_overlay::external::STEPS_CHANGED);
        }
    }

    /// One more of the objective of a marker.
    pub(super) fn say_one(&mut self, objective: &str) {
        let steps = self.map.iter().flat_map(|m| &m.quests).flat_map(|q| &q.goals).flat_map(|g| &g.steps);
        let Some(step) = steps.into_iter().find(|s| s.id == objective) else { return };
        let left = self.counts.left(&step.id, step.count).saturating_sub(1);
        self.say_done(&[(step.id.clone(), step.count - left, left == 0)]);
    }

    pub(super) fn plan_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let (mut wanted, mut go, mut said, mut hovered) = (Vec::new(), None, Vec::new(), None);
        let mut turned: Vec<String> = Vec::new();
        let pointed = ui.input(|i| i.pointer.latest_pos()).is_some_and(|at| Self::panel_place(body).contains(at));
        let layout = self.plan_layout(pointed);
        Self::panel(ui, body, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let title = |ui: &mut egui::Ui, text: String| ui.label(RichText::new(text).color(GOLD).font(ui_kit::display(13.5)));
            let quest = |id: &String| self.map.iter().flat_map(|m| &m.quests).find(|q| q.id == *id);
            let to_do: Vec<&Quest> = layout.to_do.iter().filter_map(quest).collect();
            if to_do.is_empty() {
                title(ui, self.t("plan").to_owned());
                let hint = if self.source.progress.is_none() { "quests_need_token" } else { "plan_none" };
                ui.label(RichText::new(self.t(hint)).color(MUTED).size(12.0));
            }
            if let Some(e) = self.send_error {
                let (key, color) = if e == TrackerError::Token { ("steps_no_right", WARNING) } else { ("steps_later", MUTED) };
                ui.label(RichText::new(self.t(key)).color(color).size(11.5));
            }
            if self.not_saved {
                ui.label(RichText::new(self.t("steps_not_saved")).color(WARNING).size(11.5));
            }
            if !layout.pack.is_empty() {
                title(ui, self.t("bring_title").to_owned());
                ui.add_space(2.0);
                for line in layout.pack.chunks(COLUMNS) {
                    let width = ui.available_width();
                    let (row, _) = ui.allocate_exact_size(Vec2::new(width, TILE), Sense::hover());
                    for (i, packed) in line.iter().enumerate() {
                        let size = Vec2::new(width / COLUMNS as f32, TILE);
                        let tile = Rect::from_min_size(row.min + Vec2::new(i as f32 * size.x, 0.0), size);
                        if self.tile(ui, tile, packed, &mut wanted).clicked() && !packed.need.places.is_empty() {
                            go = Some((None, packed.need.places.clone()));
                        }
                    }
                }
                ui.add_space(6.0);
            }
            if !to_do.is_empty() {
                ui.horizontal(|ui| {
                    title(ui, self.t("plan_steps").replace("{}", &self.to_do().count().to_string()));
                    let all = to_do.iter().all(|q| self.plan_open.contains(&q.id));
                    let text = RichText::new(self.t(if all { "plan_fold" } else { "plan_unfold" })).color(MUTED).size(11.5);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                            turned = to_do.iter().filter(|q| self.plan_open.contains(&q.id) == all).map(|q| q.id.clone()).collect();
                        }
                    });
                });
                ui.add_space(2.0);
            }
            let done: Vec<&Quest> = layout.done.iter().filter_map(quest).collect();
            let count = to_do.len();
            for (n, q) in to_do.into_iter().chain(done).enumerate() {
                if n == count {
                    ui.add_space(10.0);
                    title(ui, self.t("plan_done").to_owned());
                    ui.add_space(2.0);
                }
                let open = self.plan_open.contains(&q.id);
                let block = egui::Frame::new().fill(Color32::from_white_alpha(if open { 12 } else { 6 })).corner_radius(5.0);
                let block = block.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if self.quest_row(ui, q, open, &mut wanted).clicked() {
                        turned.push(q.id.clone());
                    }
                    if !open {
                        return;
                    }
                    for (i, goal) in q.goals.iter().enumerate().filter(|(_, g)| !g.steps.is_empty()) {
                        if self.goal_row(ui, ui.scope_id().with((&q.id, i)), goal, &mut said) {
                            go = Some((Some(q.id.clone()), goal.places.clone()));
                        }
                    }
                    ui.add_space(6.0);
                });
                if block.response.contains_pointer() {
                    hovered = Some(q.id.clone());
                }
                ui.add_space(2.0);
            }
        });
        self.want_pictures(wanted);
        if hovered.is_some() || self.hover_from_panel {
            self.hover_from_panel = hovered.is_some();
            self.hover_quest(hovered);
        }
        for id in turned {
            if !self.plan_open.remove(&id) {
                self.plan_open.insert(id);
            }
        }
        if !said.is_empty() {
            self.say_done(&said);
        }
        if let Some((quest, places)) = go {
            self.show_places(quest, &places);
        }
    }

    /// What the panel shows, and where. Under the cursor, nothing moves: what
    /// was just done goes away once the cursor leaves.
    pub(super) fn plan_layout(&mut self, pointed: bool) -> Layout {
        let mut now = Layout { map: self.wanted.clone(), ..Layout::default() };
        now.to_do = self.to_do().map(|q| q.id.clone()).collect();
        now.pack = pack(self.to_do(), &self.counts);
        let done_here = |q: &&Quest| {
            self.quests_on.contains(&q.id) && !q.is_over() && !q.is_left(&self.counts) && q.goals.iter().any(|g| !g.steps.is_empty())
        };
        now.done = self.map.iter().flat_map(|m| &m.quests).filter(done_here).map(|q| q.id.clone()).collect();
        if let Some(mut kept) = self.plan_kept.take().filter(|k| pointed && k.map == now.map) {
            for old in &mut kept.pack {
                match now.pack.iter().find(|p| p.need.is_same(&old.need)) {
                    Some(p) => old.clone_from(p),
                    None => old.need.count = 0,
                }
            }
            now = kept;
        }
        self.plan_kept = Some(now.clone());
        now
    }

    /// Picture of something to take, how many are in the stash out of those
    /// needed, and its name.
    fn tile(&self, ui: &mut egui::Ui, rect: Rect, packed: &Packed, wanted: &mut Vec<String>) -> egui::Response {
        let need = &packed.need;
        let r = ui.interact(rect.shrink(1.0), ui.scope_id().with(("tile", need.key, &need.items)), Sense::click());
        let p = ui.painter();
        if r.hovered() {
            p.rect_filled(rect.shrink(1.0), 4.0, Color32::from_white_alpha(14));
        }
        let picture = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 4.0 + PICTURE / 2.0), Vec2::splat(PICTURE));
        self.picture(p, need.items.first().and_then(|id| picture_of(id, true)), picture, false, wanted);
        let have = owned(need, &self.stash);
        let ready = have >= need.count;
        if ready {
            p.rect_stroke(picture, 3.0, Stroke::new(1.5, GREEN), StrokeKind::Outside);
        }
        // Without a look at the stash, nothing is known to be missing.
        let count = match (self.stash.is_empty(), need.key) {
            _ if need.count == 0 => None,
            (true, true) => None,
            (true, false) => Some(format!("×{}", need.count)),
            (false, _) => Some(format!("{}/{}", have.min(need.count), need.count)),
        };
        if let Some(count) = count {
            let color = if ready { GREEN } else { GOLD };
            let galley = p.layout_no_wrap(count, FontId::proportional(11.5), color);
            let back = Align2::RIGHT_BOTTOM.anchor_size(picture.right_bottom() + Vec2::splat(2.0), galley.size() + Vec2::new(5.0, 1.0));
            p.rect_filled(back, 3.0, ui_kit::FIELD);
            p.galley(back.min + Vec2::new(2.5, 0.5), galley, color);
        }
        if need.key {
            icons::draw(p, Icon::Key, picture.left_top() + Vec2::splat(6.0), 12.0, TEXT);
        }
        let mut name = egui::text::LayoutJob::simple_singleline(need.name.clone(), FontId::proportional(10.5), MUTED);
        name.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 4.0);
        let name = p.layout_job(name);
        p.galley(Pos2::new(rect.center().x - name.size().x / 2.0, picture.bottom() + 5.0), name, MUTED);
        r.on_hover_ui(|ui| {
            let mut title = need.name.clone();
            if need.others > 0 {
                title = format!("{title} {}", self.t("bring_others").replace("{}", &need.others.to_string()));
            }
            ui.label(RichText::new(title).strong());
            if !self.stash.is_empty() {
                let text = self.t("in_stash").replace("{have}", &have.to_string()).replace("{need}", &need.count.to_string());
                ui.label(RichText::new(text).color(if ready { GREEN } else { GOLD }).size(12.0));
            }
            for quest in &packed.quests {
                ui.label(RichText::new(quest).color(MUTED).size(12.0));
            }
        })
    }

    /// Name of a quest, and how many of its steps are done here. A click shows
    /// or hides them.
    fn quest_row(&self, ui: &mut egui::Ui, q: &Quest, open: bool, wanted: &mut Vec<String>) -> egui::Response {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), QUEST_ROW), Sense::hover());
        let r = ui.interact(rect, quest_id(&q.id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &q.name));
        let p = ui.painter();
        if r.hovered() {
            p.rect_filled(rect, 5.0, Color32::from_white_alpha(14));
        }
        let y = rect.center().y;
        let portrait = Rect::from_center_size(Pos2::new(rect.left() + 19.0, y), Vec2::splat(22.0));
        self.picture(p, picture_of(&q.trader, false), portrait, true, wanted);
        let arrow = Pos2::new(rect.right() - 13.0, y);
        let tips = if open { [(-4.0, -2.0), (0.0, 2.0), (4.0, -2.0)] } else { [(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)] };
        let color = if r.hovered() { TEXT } else { MUTED };
        p.line(tips.map(|(x, y)| arrow + Vec2::new(x, y)).to_vec(), Stroke::new(1.5, color));
        let steps = || q.goals.iter().filter(|g| !g.steps.is_empty());
        let (done, all) = match steps().next() {
            // A single number says more than one step out of one.
            Some(only) if steps().count() == 1 => (only.so_far(&self.counts), only.needed()),
            _ => (steps().filter(|g| g.is_done(&self.counts)).count() as u32, steps().count() as u32),
        };
        let color = if done == all {
            GREEN
        } else if done > 0 {
            GOLD
        } else {
            MUTED
        };
        let number = p.text(
            rect.right_center() - Vec2::new(25.0, 0.0),
            Align2::RIGHT_CENTER,
            format!("{done}/{all}"),
            FontId::proportional(11.5),
            color,
        );
        let left = portrait.right() + 8.0;
        let mut name = egui::text::LayoutJob::simple_singleline(q.name.clone(), FontId::proportional(13.0), TEXT);
        name.wrap = egui::text::TextWrapping::truncate_at_width(number.left() - 8.0 - left);
        let name = p.layout_job(name);
        let cut = name.elided;
        p.galley(Pos2::new(left, y - name.size().y / 2.0), name, TEXT);
        if cut { r.on_hover_text(&q.name) } else { r }
    }

    /// A step: its box, its text over the whole width, and under it the number
    /// when it takes several. Whether the player wants to see where it is.
    fn goal_row(&self, ui: &mut egui::Ui, id: egui::Id, goal: &Goal, said: &mut Vec<Said>) -> bool {
        const LEFT: f32 = 38.0;
        const COUNTER: f32 = 22.0;
        let done = goal.is_done(&self.counts);
        let text = if goal.text.is_empty() { self.layer_name(Layer::Quest) } else { &goal.text };
        let mut job = egui::text::LayoutJob::default();
        let color = if done { MUTED } else { TEXT };
        let strike = if done { Stroke::new(1.0, MUTED) } else { Stroke::NONE };
        let format = egui::TextFormat { font_id: FontId::proportional(12.0), color, strikethrough: strike, ..Default::default() };
        job.append(&self.goal_text(text, goal.optional), 0.0, format);
        let width = ui.available_width();
        job.wrap.max_width = width - LEFT - 30.0;
        let text = ui.painter().layout_job(job);
        let several = goal.needed() > 1;
        let height = 5.0 + text.size().y.max(16.0) + if several { 5.0 + COUNTER } else { 0.0 } + 5.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        // Under the box and the buttons, which come later.
        let placed = goal.places.iter().any(|i| !self.finished.contains(i));
        let r = ui.interact(rect, id, if placed { Sense::click() } else { Sense::hover() });
        let line = rect.top() + 5.0 + text.size().y.min(16.0) / 2.0;
        if placed {
            if r.hovered() {
                ui.painter().rect_filled(rect.shrink2(Vec2::new(3.0, 0.0)), 4.0, Color32::from_white_alpha(12));
            }
            let (at, color) = (Pos2::new(rect.right() - 13.0, line), if r.hovered() { GOLD } else { MUTED });
            let stroke = Stroke::new(1.2, color);
            ui.painter().circle_stroke(at, 4.0, stroke);
            for way in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                ui.painter().line_segment([at + way * 2.5, at + way * 6.5], stroke);
            }
        }
        ui.painter().galley(Pos2::new(rect.left() + LEFT, rect.top() + 5.0), text, color);
        // Apart: what is put in it must not move the next step.
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
        let ui = &mut inside;
        ui.spacing_mut().button_padding = Vec2::ZERO;
        let mut ticked = done;
        let tick = Rect::from_center_size(Pos2::new(rect.left() + 19.0, line), Vec2::splat(18.0));
        if ui.put(tick, egui::Checkbox::without_text(&mut ticked)).on_hover_text(self.t("step_tick")).changed() {
            *said = whole(goal, &self.counts, ticked);
        }
        if several {
            let row = Rect::from_min_size(Pos2::new(rect.left() + LEFT, rect.bottom() - 5.0 - COUNTER), Vec2::new(98.0, COUNTER));
            let ends = [Rect::from_min_size(row.min, Vec2::splat(COUNTER)), Rect::from_min_max(row.max - Vec2::splat(COUNTER), row.max)];
            for ((sign, more), place) in [("−", false), ("+", true)].into_iter().zip(ends) {
                let next = one(goal, &self.counts, more);
                let button = egui::Button::new(RichText::new(sign).size(14.0)).stroke(Stroke::new(1.0, BORDER));
                if ui.add_enabled_ui(!next.is_empty(), |ui| ui.put(place, button)).inner.clicked() {
                    *said = next;
                }
            }
            let (so_far, needed) = (goal.so_far(&self.counts), goal.needed());
            let color = if done {
                GREEN
            } else if so_far > 0 {
                GOLD
            } else {
                MUTED
            };
            let p = ui.painter();
            p.text(row.center(), Align2::CENTER_CENTER, format!("{so_far}/{needed}"), FontId::proportional(12.0), color);
            let bar = Rect::from_min_max(
                Pos2::new(row.right() + 10.0, row.center().y - 2.0),
                Pos2::new(rect.right() - 30.0, row.center().y + 2.0),
            );
            p.rect_filled(bar, 2.0, ui_kit::FIELD);
            if so_far > 0 {
                let filled = bar.width() * so_far as f32 / needed as f32;
                p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(filled.max(4.0), bar.height())), 2.0, color);
            }
        }
        r.on_hover_text(self.t("step_where")).clicked()
    }

    /// Brings out a quest, and moves to some of its places.
    pub(super) fn show_places(&mut self, quest: Option<String>, places: &[usize]) {
        (self.quest_chosen, self.pinned, self.group) = (quest, None, None);
        if !places.is_empty() {
            self.turn_on(Layer::Quest);
            self.go_to_markers(places);
        }
    }
}
