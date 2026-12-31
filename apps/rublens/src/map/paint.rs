//! Drawing of the map: image, markers, players.

use super::view::View;
use super::{CLOSEST, MapApp, map_area, pins};
use crate::map::load::{Loaded, Picture};
use crate::theme::{self, color, data, data::shape as ink, radius, size, space};
use crate::ui::{self, Icon, Row, Tone};
use eframe::egui::{self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureId, Vec2};
use std::ops::Range;
use std::sync::Arc;
use ts_config::MarkerStyle;
use ts_map::{Layer, Vec3};

/// Light left on the main floor under another one.
const UNDER: f32 = 0.35;
/// Opacity of the markers of the other floors.
pub const ELSEWHERE: f32 = 0.6;
/// Opacity of the other quests while one is brought out.
pub const ASIDE: f32 = 0.25;
/// Distance from the cursor to the marker it points at, in points.
pub const REACH: f32 = 13.0;
/// A position this old (seconds) is as faded as it gets.
const OLD: f32 = 600.0;

const FLOORS: f32 = 176.0;
const SMALLEST_NAME: f32 = 7.0;
const PLACE_NAME: std::ops::RangeInclusive<f32> = 12.0..=22.0;

type Shown = ((View, Rect, Option<usize>), Vec<Arc<Mesh>>);

/// What is kept from one image to the next.
#[derive(Default)]
pub struct Canvas {
    /// Area of the map in the window.
    pub screen: Option<Rect>,
    /// Triangles on screen, and what they were made for.
    shown: Option<Shown>,
    /// Bare positions, to check the projection.
    pub trail: Vec<Vec3>,
}

/// What the cursor points at.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    Marker(usize),
    /// Markers under one number.
    Group(Vec<usize>),
}

/// Name to write under a point: color of its marker, opacity.
pub type Name = (Pos2, String, Color32, f32);

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Square,
    Circle,
    Dot,
    Diamond,
    Up,
    Down,
}

/// Shape and color of a layer: no two layers share both.
fn style(layer: Layer) -> (Sign, Color32) {
    match layer {
        Layer::ExtractPmc => (Sign::Square, ink::PMC),
        Layer::ExtractScav => (Sign::Square, ink::SCAV),
        Layer::Transit => (Sign::Square, ink::TRANSIT),
        Layer::Quest => (Sign::Diamond, data::QUEST),
        Layer::SpawnPmc => (Sign::Dot, ink::PMC),
        Layer::SpawnScav => (Sign::Dot, ink::SCAV),
        Layer::Boss => (Sign::Diamond, ink::DANGER),
        Layer::Lock => (Sign::Circle, ink::LOCK),
        Layer::Switch => (Sign::Circle, ink::SWITCH),
        Layer::Hazard => (Sign::Up, ink::DANGER),
        Layer::Gun => (Sign::Down, ink::TRANSIT),
        Layer::Btr => (Sign::Down, ink::BTR),
        Layer::Container => (Sign::Dot, ink::CONTAINER),
    }
}

/// Symbol of a layer, centered on `at`, about `2 * r` wide.
pub fn sign(p: &Painter, layer: Layer, at: Pos2, r: f32, opacity: f32) {
    let (sign, color) = style(layer);
    let fill = color.gamma_multiply(opacity);
    let edge = Stroke::new(1.2, theme::outline(0.9 * opacity));
    let polygon = |points: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(points.iter().map(|&(x, y)| at + Vec2::new(x, y) * r).collect(), fill, edge));
    };
    match sign {
        Sign::Square => {
            p.rect(Rect::from_center_size(at, Vec2::splat(r * 1.75)), 2.0, fill, edge, StrokeKind::Middle);
        }
        Sign::Circle => {
            p.circle(at, r * 0.9, fill, edge);
        }
        Sign::Dot => {
            p.circle(at, r * 0.55, fill, edge);
        }
        Sign::Diamond => polygon(&[(0.0, -1.2), (1.2, 0.0), (0.0, 1.2), (-1.2, 0.0)]),
        Sign::Up => polygon(&[(0.0, -1.1), (1.1, 0.8), (-1.1, 0.8)]),
        Sign::Down => polygon(&[(-1.1, -0.8), (1.1, -0.8), (0.0, 1.1)]),
    }
}

/// Triangles `range` of the drawing as the view shows them.
fn part(drawing: &ts_map::Mesh, range: Range<u32>, view: &View, screen: Rect, light: f32) -> Mesh {
    let indices = &drawing.indices[range.start as usize..range.end as usize];
    let (Some(&first), Some(&last)) = (indices.iter().min(), indices.iter().max()) else { return Mesh::default() };
    let dim = |c: u8| (f32::from(c) * light) as u8;
    let vertices = drawing.vertices[first as usize..=last as usize]
        .iter()
        .map(|v| {
            let [r, g, b, a] = v.color;
            egui::epaint::Vertex {
                pos: view.to_screen(screen, v.pos),
                uv: egui::epaint::WHITE_UV,
                color: Color32::from_rgba_premultiplied(dim(r), dim(g), dim(b), a),
            }
        })
        .collect();
    Mesh { indices: indices.iter().map(|i| i - first).collect(), vertices, texture_id: TextureId::default() }
}

/// Main floor, then the chosen one over it.
fn parts(map: &Loaded, drawing: &ts_map::Mesh, floor: Option<usize>, view: &View, screen: Rect) -> Vec<Arc<Mesh>> {
    let floor = floor.and_then(|i| map.meta.floors.get(i)).and_then(|f| f.svg.as_deref()).and_then(|id| drawing.group(id));
    let is_floor = |id: &str| map.meta.floors.iter().any(|f| f.svg.as_deref() == Some(id));
    let light = if floor.is_some() { UNDER } else { 1.0 };
    let mut out: Vec<_> = drawing
        .groups
        .iter()
        .filter(|(id, _)| !is_floor(id))
        .map(|(_, range)| Arc::new(part(drawing, range.clone(), view, screen, light)))
        .collect();
    out.extend(floor.map(|range| Arc::new(part(drawing, range, view, screen, 1.0))));
    out
}

/// Names already written: another one does not cover them.
#[derive(Default)]
struct Written(Vec<Rect>);

impl Written {
    fn free(&mut self, rect: Rect) -> bool {
        let free = !self.0.iter().any(|r| r.intersects(rect));
        if free {
            self.0.push(rect);
        }
        free
    }
}

/// Text with a dark outline, readable on any ground.
fn outlined(p: &Painter, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    // Drawn four times: lighter for a faded text, which it would hide.
    let a = f32::from(color.a()) / 255.0;
    let dark = theme::outline(0.84 * a * a);
    for d in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        p.text(at + Vec2::from(d), align, text, FontId::proportional(size), dark);
    }
    p.text(at, align, text, FontId::proportional(size), color);
}

fn apart(ui: &egui::Ui, name: &str, rect: Rect) -> egui::Ui {
    let builder = egui::UiBuilder::new().layer_id(ui.layer_id()).max_rect(rect).style(ui.style().clone());
    egui::Ui::new(ui.ctx().clone(), ui.scope_id().with(name), builder)
}

fn banner(p: &Painter, top: Pos2, text: &str) {
    let text = p.layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
    let rect = Align2::CENTER_TOP.anchor_size(top, text.size() + Vec2::new(2.0 * space::M, 2.0 * space::S));
    p.rect(rect, radius::CONTROL, color::RAISED, theme::border(), StrokeKind::Inside);
    p.galley(rect.min + Vec2::new(space::M, space::S), text, color::TEXT);
}

fn text_size(p: &Painter, text: &str, size: f32) -> Vec2 {
    p.layout_no_wrap(text.to_owned(), FontId::proportional(size), color::TEXT).size()
}

/// Day and night share a map: compared by image, not by name.
fn same_image(key: &str, map: &Loaded) -> bool {
    ts_map::meta::by_key(key).is_some_and(|k| std::ptr::eq(k, map.meta))
}

/// `at`, or the closest point inside the border of `screen`.
fn at_the_edge(at: Pos2, screen: Rect) -> Pos2 {
    screen.shrink(16.0).clamp(at)
}

/// Opacity of a position read `age` seconds ago.
fn fade(age: f32) -> f32 {
    1.0 - 0.5 * (age / OLD).clamp(0.0, 1.0)
}

/// Arrow of a player looking toward `heading` (radians, 0 = up).
pub fn arrow(p: &Painter, at: Pos2, heading: f32, r: f32, color: Color32, opacity: f32) {
    let (sin, cos) = heading.sin_cos();
    let turn = |x: f32, y: f32| at + Vec2::new(x * cos - y * sin, x * sin + y * cos) * r;
    let (tip, right, back, left) = (turn(0.0, -1.35), turn(0.95, 1.0), turn(0.0, 0.5), turn(-0.95, 1.0));
    let fill = color.gamma_multiply(opacity);
    // Two halves: the whole arrow is not convex.
    p.add(Shape::convex_polygon(vec![tip, right, back], fill, Stroke::NONE));
    p.add(Shape::convex_polygon(vec![tip, back, left], fill, Stroke::NONE));
    let edge = Stroke::new(1.6, theme::outline(0.94 * opacity));
    p.add(Shape::closed_line(vec![tip, right, back, left], edge));
}

/// Floors from top to bottom, the main one (`None`) among them.
fn floor_order(floors: &[ts_map::Floor]) -> Vec<Option<usize>> {
    const BELOW: [&str; 5] = ["Underground", "Garage", "Tunnels", "Bunkers", "Technical"];
    let below = |i: &usize| BELOW.contains(&floors[*i].name.as_str()) || floors[*i].name.contains("(-");
    let height = |i: &usize| floors[*i].extents.iter().map(|e| e.height[0]).fold(f32::INFINITY, f32::min);
    let (mut under, mut over): (Vec<usize>, Vec<usize>) = (0..floors.len()).partition(below);
    for part in [&mut under, &mut over] {
        part.sort_by(|a, b| height(b).total_cmp(&height(a)));
    }
    let main = (!floors.is_empty()).then_some(None);
    over.into_iter().map(Some).chain(main).chain(under.into_iter().map(Some)).collect()
}

/// Place shown by a player: a ring around a dot.
pub fn target(p: &Painter, at: Pos2, r: f32, color: Color32) {
    for (width, c) in [(4.5, theme::outline(0.78)), (2.2, color)] {
        p.circle_stroke(at, r * 1.5, Stroke::new(width, c));
    }
    p.circle(at, r * 0.5, color, Stroke::new(1.2, theme::outline(0.9)));
}

impl MapApp {
    pub(super) fn canvas(&mut self, ui: &mut egui::Ui, screen: Rect) {
        let response = ui.interact(screen, ui.scope_id().with("canvas"), Sense::CLICK | Sense::DRAG);
        self.canvas.screen = Some(screen);
        let p = ui.painter().with_clip_rect(screen);
        p.rect_filled(screen, 0.0, color::WINDOW);
        let Some(map) = &self.map else {
            let (tone, text, action) = match self.loading {
                true => (Tone::Neutral, self.t("loading"), None),
                false => (Tone::Error, self.t("no_map"), Some(self.t("retry"))),
            };
            let room = Rect::from_min_max(Pos2::new(screen.left(), screen.center().y - 48.0), self.clear(screen).max);
            if ui::placeholder(&mut apart(ui, "no map", room), tone, text, action) {
                self.load_wanted();
            }
            return;
        };

        let area = map_area(map);
        let scale = map.projection.scale();
        let view = self.view.get_or_insert_with(|| View::fit(area, screen.size()));
        if response.dragged() {
            view.pan(response.drag_delta());
        }
        if let Some(at) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let factor = (scroll * 0.004).exp() * pinch;
            if factor != 1.0 {
                view.zoom_at(screen, at, factor);
            }
        }
        if response.double_clicked() {
            *view = View::fit(area, screen.size());
        }
        if view.animate(ui.input(|i| i.stable_dt)) {
            ui.ctx().request_repaint();
        }
        view.bound(area, screen.size(), CLOSEST / scale);
        let view = *view;

        self.image(&p, view, screen);
        // Its number split, or is no longer on the map.
        if !self.group_stands(view.zoom) {
            self.group = None;
        }
        let Some(map) = &self.map else { return };
        self.path(&p, map, view, screen);
        let mut written = Written::default();
        // Under the icons, whose names have a frame.
        let icons = self.settings.marker_style == MarkerStyle::Icons;
        if icons && self.settings.place_names {
            self.place_names(&p, map, view, screen, &mut Written::default());
        }
        let hovered = self.markers(&p, map, view, screen, response.hover_pos(), &mut written);
        if !icons && self.settings.place_names {
            self.place_names(&p, map, view, screen, &mut written);
        }
        for v in &self.canvas.trail {
            p.circle_filled(view.to_screen(screen, map.projection.to_map(*v)), 2.5, color::ERROR);
        }
        self.marks(&p, map, view, screen);
        // The card of a quest has buttons: it stays while the cursor is on it.
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let place = |i: usize| map.markers.get(i).map(|m| view.to_screen(screen, map.projection.to_map(m.position)));
        let on_card = self.hover_card.filter(|(_, r)| pointer.is_some_and(|at| r.contains(at))).map(|(i, _)| i);
        // Nor does it close on the way from the marker to the card.
        let on_the_way = || {
            let ((i, r), at) = (self.hover_card?, pointer?);
            let marker = place(i)?;
            Rect::from_two_pos(marker, r.clamp(marker)).expand(6.0).contains(at).then_some(i)
        };
        let pointed = match (&hovered, on_card) {
            (_, Some(i)) => Some(i),
            (Some(Hit::Marker(i)), None) => Some(*i),
            (Some(Hit::Group(_)), None) => None,
            (None, None) => on_the_way(),
        };
        let credit = self.t("credit").replace("{}", &map.meta.author);
        let right = self.clear(screen).right() - space::S;
        let room = right - (screen.left() + FLOORS + 2.0 * space::S);
        let credit = match credit.rsplit_once(" · ") {
            Some((source, license)) if text_size(&p, &credit, 12.0).x > room => format!("{source}\n{license}"),
            _ => credit,
        };
        outlined(
            &p,
            self.clear(screen).right_bottom() - Vec2::new(space::S, space::XS),
            Align2::RIGHT_BOTTOM,
            &credit,
            12.0,
            color::TEXT_SECONDARY,
        );
        let (floor, center) = self.controls(ui, map, screen);
        let (mut asked, mut wanted, mut hover_card) = (None, Vec::new(), None);
        // One card at a time: the one that was opened, else the one pointed at.
        let pinned = self.pinned.and_then(|i| Some((i, place(i)?))).filter(|(_, at)| screen.contains(*at));
        let group = self.group.as_ref().map(|g| (g, view.to_screen(screen, pins::middle(map, g)))).filter(|(_, at)| screen.contains(*at));
        let open = pinned.is_some() || group.is_some();
        if let Some(i) = pointed.filter(|i| icons && self.pinned != Some(*i))
            && let Some(at) = place(i)
            && (open || map.markers[i].quest.is_none())
        {
            self.name_pointed(&p, &map.markers[i], at);
        }
        let pointed = pointed.filter(|_| !open);
        if let Some((i, at)) = pinned {
            asked = match self.quest_card(ui, map, i, at, (screen, true), &mut wanted) {
                Some((_, asked)) => asked,
                // Below its name.
                None => self.place_card(ui, &map.markers[i], at + Vec2::new(0.0, if icons { 16.0 } else { 0.0 }), screen, true),
            };
        } else if let Some((group, at)) = group {
            asked = self.group_card(ui, map, group, at, screen, &mut wanted);
        } else if let Some((i, at)) = pointed.and_then(|i| Some((i, place(i)?))) {
            if let Some((rect, a)) = self.quest_card(ui, map, i, at, (screen, false), &mut wanted) {
                hover_card = Some((i, rect));
                asked = a;
            } else if !icons {
                self.place_card(ui, &map.markers[i], at, screen, false);
            }
        }
        let quest = pointed.and_then(|i| map.markers[i].quest.clone());

        let notice = match (&map.picture, map.no_data) {
            (Err(e), _) if self.tiles.is_empty() => {
                tracing::debug!("no image: {e}");
                Some(self.t("no_image"))
            }
            (_, true) => Some(self.t("no_data")),
            _ => None,
        };
        let notice = if self.loading { Some(self.t("loading")) } else { notice };
        if let Some(text) = notice {
            banner(&p, self.clear(screen).center_top() + Vec2::new(0.0, space::S), text);
        }
        let closed = self.hover_card.is_some() && hover_card.is_none();
        self.hover_card = hover_card;
        self.want_pictures(wanted);
        if let Some(floor) = floor {
            self.show_floor(floor);
        }
        if center {
            self.floor_of_me();
            self.center_on_me();
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // A card can close with the cursor already on a panel.
        if response.hovered() || closed {
            self.hover_quest(quest);
        }
        if response.clicked() {
            self.click(hovered);
        }
        if let Some(asked) = asked {
            self.answer(asked);
        }
        if let Some(at) = response.interact_pointer_pos().filter(|_| response.secondary_clicked()) {
            self.toggle_place(view, screen, at);
        }
    }

    /// Right click: shows a place to the squad; on the place shown, takes it
    /// back.
    pub(super) fn toggle_place(&mut self, view: View, screen: Rect, at: Pos2) {
        let Some(map) = &self.map else { return };
        let on_it = self.own_mark(map).is_some_and(|[x, z]| {
            let shown = view.to_screen(screen, map.projection.to_map(Vec3::new(x, 0.0, z)));
            at_the_edge(shown, self.clear(screen)).distance(at) < REACH
        });
        let ground = map.projection.to_ground(view.to_map(screen, at).into());
        self.show_place((!on_it).then_some(ground));
    }

    fn own_mark(&self, map: &Loaded) -> Option<[f32; 2]> {
        self.mark.as_ref().filter(|m| same_image(&m.map, map)).map(|m| m.at)
    }

    /// Place shown by a mate on this map, and its date.
    pub(super) fn mark_here(&self, m: &ts_group::Member, map: &Loaded) -> Option<([f32; 2], i64)> {
        let raid = super::worker::raid_id(self.raid.as_ref().filter(|_| self.on_raid_map()));
        m.mark_in(&raid).filter(|(mark, _)| same_image(&mark.map, map)).map(|(mark, date)| (mark.at, date))
    }

    /// Places shown by the squad. Out of sight, they stay at the edge of the
    /// map, on the side where they are.
    fn marks(&self, p: &Painter, map: &Loaded, view: View, screen: Rect) {
        let size = self.settings.marker_size;
        let now = ts_core::time::now_unix();
        let mates = self.roster.members().iter().filter_map(|m| {
            let (at, date) = self.mark_here(m, map)?;
            Some((at, data::MATES[m.slot % data::MATES.len()], format!("{} · {}", m.name, self.age((now - date).max(0)))))
        });
        let own = self.own_mark(map).map(|at| (at, color::ACCENT, self.t("your_mark").to_owned()));
        for ([x, z], color, text) in mates.chain(own) {
            let real = view.to_screen(screen, map.projection.to_map(Vec3::new(x, 0.0, z)));
            let at = at_the_edge(real, self.clear(screen));
            target(p, at, 6.5 * size, color);
            let half = text_size(p, &text, 12.0 * size) / 2.0;
            // The name stays whole at the edges.
            let below = at + Vec2::new(0.0, 12.0 * size + half.y);
            let y = if below.y + half.y > screen.bottom() { at.y - 12.0 * size - half.y } else { below.y };
            let (left, right) = (screen.left() + half.x + 4.0, self.clear(screen).right() - half.x - 4.0);
            let x = at.x.min(right).max(left);
            outlined(p, Pos2::new(x, y), Align2::CENTER_CENTER, &text, 12.0 * size, color);
        }
    }

    /// Line between the screenshots of the raid.
    fn path(&self, p: &Painter, map: &Loaded, view: View, screen: Rect) {
        if !self.settings.path || !self.on_raid_map() {
            return;
        }
        let points: Vec<Pos2> = self.path.iter().map(|(v, _)| view.to_screen(screen, map.projection.to_map(*v))).collect();
        if points.len() < 2 {
            return;
        }
        for (width, color) in [(3.5, theme::outline(0.59)), (1.6, color::ACCENT.gamma_multiply(0.8))] {
            p.extend(Shape::dashed_line(&points, Stroke::new(width, color), 7.0, 5.0));
        }
        for at in &points[..points.len() - 1] {
            p.circle(*at, 2.6, color::ACCENT, Stroke::new(1.0, theme::outline(0.86)));
        }
    }

    fn image(&mut self, p: &Painter, view: View, screen: Rect) {
        let Some(map) = &self.map else { return };
        if let Ok(Picture::Drawing(drawing)) = &map.picture {
            // Remade only when it moves.
            let made_for = (view, screen, self.floor);
            if self.canvas.shown.as_ref().is_none_or(|(f, _)| *f != made_for) {
                self.canvas.shown = Some((made_for, parts(map, drawing, self.floor, &view, screen)));
            }
            for mesh in self.canvas.shown.iter().flat_map(|(_, m)| m) {
                p.add(Shape::Mesh(mesh.clone()));
            }
            return;
        }
        let floor = self.floor.filter(|f| self.tiles.iter().any(|(t, ..)| *t == Some(*f)));
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        for (_, texture, [l, t, r, b]) in self.tiles.iter().filter(|(t, ..)| t.is_none() || *t == floor) {
            let under = floor.is_some() && self.tiles.first().is_some_and(|(_, first, _)| first.id() == texture.id());
            let tint = if under { Color32::from_gray((255.0 * UNDER) as u8) } else { Color32::WHITE };
            let rect = Rect::from_min_max(view.to_screen(screen, [*l, *t]), view.to_screen(screen, [*r, *b]));
            p.image(texture.id(), rect, whole, tint);
        }
    }

    fn place_names(&self, p: &Painter, map: &Loaded, view: View, screen: Rect, written: &mut Written) {
        let floor = self.floor.and_then(|i| map.meta.floors.get(i));
        for l in &map.meta.labels {
            let shown = match (l.heights, floor) {
                (None, _) => true,
                (Some([a, b]), Some(f)) => f.extents.iter().any(|e| e.height[0] < a.max(b) && e.height[1] > a.min(b)),
                (Some(_), None) => false,
            };
            let at = view.to_screen(screen, map.projection.to_map(Vec3::new(l.position[0], 0.0, l.position[1])));
            // Written at the scale of the map, within readable sizes.
            let size = l.size / 100.0 * view.zoom * map.projection.scale() * 16.0;
            if !shown || size < SMALLEST_NAME || !screen.expand(80.0).contains(at) {
                continue;
            }
            let text = self.texts.find(&format!("places.{}", l.text)).unwrap_or(&l.text);
            let font = FontId::proportional(size.clamp(*PLACE_NAME.start(), *PLACE_NAME.end()));
            let angle = l.rotation.to_radians();
            let turn = egui::emath::Rot2::from_angle(angle);
            let flat = Rect::from_center_size(Pos2::ZERO, p.layout_no_wrap(text.to_owned(), font.clone(), color::TEXT).size());
            if !written.free(flat.rotate_bb(turn).translate(at.to_vec2())) {
                continue;
            }
            for (d, color) in [(1.0, theme::outline(0.67)), (0.0, color::TEXT.gamma_multiply(0.6))] {
                let galley = p.layout_no_wrap(text.to_owned(), font.clone(), color);
                let half = galley.size() / 2.0;
                let corner = at - turn * half + Vec2::splat(d);
                p.add(egui::epaint::TextShape::new(corner, galley, color).with_angle(angle));
            }
        }
    }

    /// Markers, then players over them. Returns the index of the marker under
    /// the cursor.
    fn markers(&self, p: &Painter, map: &Loaded, view: View, screen: Rect, cursor: Option<Pos2>, written: &mut Written) -> Option<Hit> {
        let size = self.settings.marker_size;
        let r = 6.5 * size;
        let font = 12.0 * size;
        let on: Vec<Layer> = Layer::ALL.into_iter().filter(|l| self.layer_on(*l)).collect();
        let mut hovered: Option<(f32, usize)> = None;
        let quest = self.quest_shown();

        // The players first: their names have the priority.
        let players = self.players(map, view, screen);
        for (at, _, _, text, _) in &players {
            let half = text_size(p, text, font).x / 2.0;
            written.0.push(Rect::from_min_max(*at - Vec2::new(half, r * 1.6), *at + Vec2::new(half, r * 2.0 + font * 1.3)));
        }

        let mut names: Vec<Name> = Vec::new();
        let icons = self.settings.marker_style == MarkerStyle::Icons;
        let pinned = if icons { self.pins(p, map, view, screen, cursor, &mut names) } else { None };
        // The most useful layers are drawn last, over the others.
        for &layer in on.iter().rev().filter(|_| !icons) {
            for (i, m) in map.markers.iter().enumerate().filter(|(_, m)| m.layer == layer) {
                let at = view.to_screen(screen, map.projection.to_map(m.position));
                let here = map.meta.floor_at(m.position) == self.floor;
                // One quest brought out: the others step back.
                let chosen = quest.is_some() && m.quest.as_deref() == quest;
                if self.finished.contains(&i) || !chosen && !self.is_drawn(i, m) {
                    continue;
                }
                let opacity = match quest {
                    Some(_) if chosen => 1.0,
                    Some(_) if m.quest.is_some() => ASIDE,
                    _ if here => 1.0,
                    _ => ELSEWHERE,
                };
                let r = pins::weight(m) * r;
                let r = if chosen || self.pinned == Some(i) { r * 1.35 } else { r };
                let (_, color) = style(layer);
                if let ts_map::Shape::Area(corners) = &m.shape {
                    let line: Vec<Pos2> = corners.iter().map(|c| view.to_screen(screen, map.projection.to_map(*c))).collect();
                    if Rect::from_points(&line).intersects(screen) {
                        if chosen {
                            for w in line.windows(2).chain([[line[line.len() - 1], line[0]].as_slice()]) {
                                p.line_segment([w[0], w[1]], Stroke::new(3.0, color));
                            }
                        }
                        p.add(Shape::closed_line(line, Stroke::new(1.3, color.gamma_multiply(0.7 * opacity))));
                    }
                }
                if !screen.expand(r).contains(at) {
                    continue;
                }
                sign(p, layer, at, r, opacity);
                if let Some(d) = cursor.map(|c| c.distance(at)).filter(|d| *d < REACH.max(r))
                    && hovered.is_none_or(|(best, _)| d <= best)
                {
                    hovered = Some((d, i));
                }
                // The names of the quests set aside would hide the chosen one.
                let aside = quest.is_some() && m.quest.is_some() && !chosen;
                if !aside && matches!(layer, Layer::ExtractPmc | Layer::ExtractScav | Layer::Transit | Layer::Boss | Layer::Quest) {
                    names.push((at + Vec2::new(0.0, r + 1.0), self.caption(m), color, opacity));
                }
            }
        }
        for (at, name, color, opacity) in names.into_iter().rev().filter(|n| !n.1.is_empty()) {
            let size = text_size(p, &name, font);
            let size = if icons { size + Vec2::new(12.0, 3.0) } else { size };
            let rect = Align2::CENTER_TOP.anchor_size(at, size);
            if icons && written.free(rect) {
                pins::label(p, rect, &name, font, color, opacity);
            } else if !icons && written.free(rect) {
                outlined(p, at, Align2::CENTER_TOP, &name, font, color.gamma_multiply(opacity));
            }
        }
        for (at, heading, color, text, opacity) in players {
            arrow(p, at, heading, r * 1.35, color, opacity);
            outlined(p, at + Vec2::new(0.0, r * 1.7), Align2::CENTER_TOP, &text, font, color.gamma_multiply(opacity));
        }
        pinned.or(hovered.map(|(_, i)| Hit::Marker(i)))
    }

    /// Everyone placed on this map, the player last: position, direction,
    /// color, name with age, opacity.
    fn players(&self, map: &Loaded, view: View, screen: Rect) -> Vec<(Pos2, f32, Color32, String, f32)> {
        let place = |[x, y, z]: [f32; 3], heading: f32| {
            (view.to_screen(screen, map.projection.to_map(Vec3::new(x, y, z))), map.projection.heading_on_map(heading))
        };
        let now = ts_core::time::now_unix();
        let mut out: Vec<_> = self
            .roster
            .members()
            .iter()
            .filter_map(|m| {
                let (position, heading) = self.position_here(m, map)?;
                let (at, heading) = place(position, heading);
                let age = (now - m.seen).max(0);
                let text = format!("{} · {}", m.name, self.age(age));
                Some((at, heading, data::MATES[m.slot % data::MATES.len()], text, fade(age as f32)))
            })
            .collect();
        if let Some(me) = self.me.as_ref().filter(|_| self.on_raid_map()) {
            let (at, heading) = place([me.position.x, me.position.y, me.position.z], me.heading);
            let age = me.at.elapsed().unwrap_or_default().as_secs();
            let text = format!("{} · {}", self.t("you"), self.age(age as i64));
            out.push((at, heading, color::ACCENT, text, fade(age as f32)));
        }
        out
    }

    /// Position of a mate, if they are in this raid and on this map.
    pub(super) fn position_here(&self, m: &ts_group::Member, map: &Loaded) -> Option<([f32; 3], f32)> {
        let now = ts_core::time::now_unix();
        let theirs = m.place_at(now)?;
        let same_map = same_image(&theirs.map, map);
        let raid = super::worker::raid_id(self.raid.as_ref().filter(|_| self.on_raid_map()));
        same_map.then(|| m.position_on(&theirs.map, &raid, now)).flatten()
    }

    /// Floors, and the way back to the player, over the map.
    fn controls(&self, ui: &mut egui::Ui, map: &Loaded, screen: Rect) -> (Option<Option<usize>>, bool) {
        let (mut chosen, mut center) = (None, false);
        let me = self.me.is_some() && self.on_raid_map();
        let floors = floor_order(&map.meta.floors);
        let rows = floors.len() + usize::from(me);
        if rows == 0 {
            return (None, false);
        }
        let around = 2.0 * space::XS;
        let height = (rows as f32 * size::ROW_DENSE + around).min(screen.height() - 2.0 * space::L);
        let corner = screen.left_bottom() + Vec2::new(space::S, -space::S);
        let rect = Rect::from_min_max(Pos2::new(corner.x, corner.y - height), Pos2::new(corner.x + FLOORS, corner.y));
        ui.interact(rect, ui.scope_id().with("floors ground"), Sense::CLICK | Sense::DRAG);
        ui.painter().rect(rect, radius::PANEL, color::PANEL, theme::border(), StrokeKind::Inside);
        let mut ui = apart(ui, "floors", rect.shrink(space::XS));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            if me {
                center = ui.add(Row::new(self.t("center_on_me"), false).icon(Icon::Target).dense()).clicked();
            }
            for i in floors {
                let name = i.map_or_else(|| self.t("main_floor"), |i| self.floor_name(&map.meta.floors[i].name));
                if ui.add(Row::new(name, self.floor == i).dense()).clicked() {
                    chosen = Some(i);
                }
            }
            ui::follow_focus(ui, "floors");
        });
        (chosen, center)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_can_be_told_apart() {
        for (i, a) in Layer::ALL.iter().enumerate() {
            for b in &Layer::ALL[i + 1..] {
                assert!(style(*a) != style(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn floors_go_from_top_to_bottom() {
        for map in ts_map::meta::all() {
            let order = floor_order(&map.floors);
            assert_eq!(order.len(), map.floors.len() + usize::from(!map.floors.is_empty()));
            let names: Vec<_> = order.iter().map(|i| i.map_or("main", |i| map.floors[i].name.as_str())).collect();
            match map.key.as_str() {
                "customs" => assert_eq!(names, ["3rd Floor", "2nd Floor", "main", "Underground"]),
                "the-lab" => assert_eq!(names, ["Second Level", "main", "Technical"]),
                "icebreaker" => {
                    assert_eq!(names[..2], ["Bridge Roof (9)", "Bridge (8)"]);
                    assert_eq!(names[9..], ["main", "Storage/Security (-1)", "Fuel Pumps (-2)", "Engine Room (-3)"]);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn names_do_not_cover_each_other() {
        let mut w = Written::default();
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(50.0, 12.0));
        assert!(w.free(r));
        assert!(!w.free(r.translate(Vec2::new(20.0, 5.0))));
        assert!(w.free(r.translate(Vec2::new(0.0, 20.0))));
    }

    #[test]
    fn a_position_fades_without_vanishing() {
        assert_eq!(fade(0.0), 1.0);
        assert!(fade(120.0) > fade(300.0));
        assert_eq!(fade(1e9), 0.5);
    }

    #[test]
    fn only_the_wanted_triangles_are_kept() {
        let vertex = |x: f32| ts_map::Vertex { pos: [x, 0.0], color: [200, 100, 50, 255] };
        let drawing = ts_map::Mesh {
            size: [10.0, 10.0],
            vertices: (0..6).map(|i| vertex(i as f32)).collect(),
            indices: vec![0, 1, 2, 3, 4, 5],
            groups: vec![("a".into(), 0..3), ("b".into(), 3..6)],
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0));
        let view = View::fit(screen, screen.size());
        let mesh = part(&drawing, 3..6, &view, screen, 0.5);
        assert_eq!((mesh.indices.as_slice(), mesh.vertices.len()), (&[0, 1, 2][..], 3));
        assert_eq!(mesh.vertices[0].pos, Pos2::new(3.0, 0.0));
        assert_eq!(mesh.vertices[0].color.to_array(), [100, 50, 25, 255]);
    }
}
