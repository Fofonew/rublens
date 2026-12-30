//! Markers drawn as pins with an icon. Those that are close become one, with
//! their number. The icons are drawn here: no image, sharp at any size.

use super::MapApp;
use super::load::Loaded;
use super::paint::{ASIDE, ELSEWHERE, Hit, Name, REACH};
use super::view::View;
use crate::ui_kit::GOLD;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use std::collections::HashSet;
use ts_map::markers::Task;
use ts_map::{Layer, Marker, Vec3};

/// Spawn points of one team are a few meters apart: closer than this (meters),
/// one pin stands for all. Measured on the data: 140 points on Woods, 28
/// places at 20 m, 27 at 50 m.
const SAME_SPAWN: f32 = 20.0;
/// Two floors of a building are two places.
const SAME_FLOOR: f32 = 5.0;
/// Radius of a pin, in points.
const RADIUS: f32 = 9.0;
/// The last ones are drawn over the others.
const ORDER: [Layer; 13] = [
    Layer::Container,
    Layer::Btr,
    Layer::Gun,
    Layer::Hazard,
    Layer::Switch,
    Layer::Lock,
    Layer::SpawnScav,
    Layer::SpawnPmc,
    Layer::Transit,
    Layer::ExtractScav,
    Layer::ExtractPmc,
    Layer::Boss,
    Layer::Quest,
];
const DARK: Color32 = Color32::from_rgb(0x14, 0x17, 0x1A);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    People,
    Skull,
    Exit,
    Arrows,
    Key,
    Power,
    Warning,
    Crosshair,
    Truck,
    Crate,
    Look,
    Plant,
    Waves,
    Bolt,
}

/// Icon, color, and is it a pin whose point shows the place?
fn style(layer: Layer, task: Option<Task>) -> (Glyph, Color32, bool) {
    let c = Color32::from_rgb;
    match layer {
        Layer::ExtractPmc => (Glyph::Exit, c(0x2B, 0x9A, 0x5A), true),
        Layer::ExtractScav => (Glyph::Exit, c(0x2A, 0x8F, 0xA3), true),
        Layer::Transit => (Glyph::Arrows, c(0x82, 0x5A, 0xE0), true),
        Layer::Quest => {
            let glyph = match task {
                None | Some(Task::Look) => Glyph::Look,
                Some(Task::Plant) => Glyph::Plant,
                Some(Task::Mark) => Glyph::Waves,
                Some(Task::Shoot) => Glyph::Crosshair,
                Some(Task::Act) => Glyph::Bolt,
            };
            (glyph, c(0xF2, 0xA9, 0x35), false)
        }
        Layer::SpawnPmc => (Glyph::People, c(0x2E, 0x7F, 0xC6), true),
        Layer::SpawnScav => (Glyph::Skull, c(0x4B, 0x9F, 0xDD), true),
        Layer::Boss => (Glyph::Skull, c(0xC2, 0x3B, 0x3B), true),
        Layer::Lock => (Glyph::Key, c(0x9A, 0x74, 0x48), false),
        Layer::Switch => (Glyph::Power, c(0x9C, 0x5F, 0xC4), false),
        Layer::Hazard => (Glyph::Warning, c(0xD0, 0x4A, 0x3A), false),
        Layer::Gun => (Glyph::Crosshair, c(0xC8, 0x6A, 0x24), false),
        Layer::Btr => (Glyph::Truck, c(0x5E, 0x6F, 0x7A), true),
        Layer::Container => (Glyph::Crate, c(0x6F, 0x6A, 0x5E), false),
    }
}

/// Do the markers of this layer become a number when they are close?
fn gathers(layer: Layer) -> bool {
    matches!(layer, Layer::Quest | Layer::Lock | Layer::Switch | Layer::Hazard | Layer::Gun | Layer::Container)
}

/// Icon in a circle, centered on `at`: lists, cards and the panel of layers.
pub fn badge(p: &Painter, layer: Layer, task: Option<Task>, at: Pos2, r: f32, opacity: f32) {
    let (icon, color, _) = style(layer, task);
    let edge = Stroke::new((r * 0.13).max(1.0), Color32::from_white_alpha((215.0 * opacity) as u8));
    p.circle(at, r, color.gamma_multiply(opacity), edge);
    // Dark on the light color of the quests.
    let ink = if layer == Layer::Quest { DARK } else { Color32::WHITE };
    glyph(p, icon, at, r * 0.62, ink.gamma_multiply(opacity), color.gamma_multiply(opacity));
}

/// Center of the icon of a marker placed at `at`.
fn head(layer: Layer, at: Pos2, r: f32) -> Pos2 {
    if style(layer, None).2 { at - Vec2::new(0.0, r * 1.6) } else { at }
}

fn pin(p: &Painter, m: &Marker, at: Pos2, r: f32, opacity: f32) {
    let (_, color, pointed) = style(m.layer, m.task);
    let center = head(m.layer, at, r);
    if pointed {
        // The tip, under the circle that covers its top.
        let side = Vec2::new(r * 0.78, r * 0.62);
        let tip = vec![center + side, at, center + Vec2::new(-side.x, side.y)];
        let edge = Stroke::new((r * 0.26).max(1.6), Color32::from_white_alpha((215.0 * opacity) as u8));
        p.add(Shape::convex_polygon(tip, color.gamma_multiply(opacity), edge));
    }
    badge(p, m.layer, m.task, center, r, opacity);
}

/// Number of the markers gathered at `at`.
fn number(p: &Painter, layer: Layer, count: usize, at: Pos2, r: f32, opacity: f32, lit: bool) {
    let edge = if lit { Stroke::new(2.0, GOLD) } else { Stroke::new(1.4, style(layer, None).1.gamma_multiply(opacity)) };
    p.circle(at, r, DARK.gamma_multiply(opacity), edge);
    let text = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let size = if text.len() > 2 { r * 0.9 } else { r * 1.25 };
    p.text(at, Align2::CENTER_CENTER, text, FontId::proportional(size), Color32::WHITE.gamma_multiply(opacity));
}

/// `s`: half of the size. `back`: color behind, for the holes.
fn glyph(p: &Painter, glyph: Glyph, c: Pos2, s: f32, ink: Color32, back: Color32) {
    let at = |x: f32, y: f32| c + Vec2::new(x, y) * s;
    let pen = Stroke::new((s * 0.3).max(1.0), ink);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(points.iter().map(|&(x, y)| at(x, y)).collect(), pen));
    };
    let fill = |points: &[(f32, f32)], color: Color32| {
        p.add(Shape::convex_polygon(points.iter().map(|&(x, y)| at(x, y)).collect(), color, Stroke::NONE));
    };
    let dot = |x: f32, y: f32, r: f32, color: Color32| {
        p.circle_filled(at(x, y), r * s, color);
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        let point = |i: i32| {
            let a = (from + (to - from) * i as f32 / 10.0).to_radians();
            (x + r * a.cos(), y + r * a.sin())
        };
        line(&(0..=10).map(point).collect::<Vec<_>>());
    };
    match glyph {
        Glyph::People => {
            for x in [-0.72, 0.72] {
                dot(x, -0.3, 0.26, ink);
                fill(&[(x - 0.36, 0.55), (x - 0.26, 0.12), (x + 0.26, 0.12), (x + 0.36, 0.55)], ink);
            }
            dot(0.0, -0.5, 0.46, back);
            dot(0.0, -0.45, 0.36, ink);
            fill(&[(-0.52, 0.8), (-0.4, 0.12), (0.4, 0.12), (0.52, 0.8)], ink);
        }
        Glyph::Skull => {
            dot(0.0, -0.22, 0.78, ink);
            fill(&[(-0.42, 0.3), (0.42, 0.3), (0.38, 0.9), (-0.38, 0.9)], ink);
            for x in [-0.3, 0.3] {
                dot(x, -0.12, 0.2, back);
            }
            p.line_segment([at(0.0, 0.58), at(0.0, 0.92)], Stroke::new(s * 0.16, back));
        }
        Glyph::Exit => {
            line(&[(0.1, -0.8), (-0.75, -0.8), (-0.75, 0.8), (0.1, 0.8)]);
            line(&[(-0.25, 0.0), (0.85, 0.0)]);
            line(&[(0.42, -0.42), (0.85, 0.0), (0.42, 0.42)]);
        }
        Glyph::Arrows => {
            for x in [-0.65, 0.1] {
                line(&[(x, -0.6), (x + 0.6, 0.0), (x, 0.6)]);
            }
        }
        Glyph::Key => {
            p.circle_stroke(at(-0.45, 0.0), s * 0.36, pen);
            line(&[(-0.08, 0.0), (0.9, 0.0), (0.9, 0.4)]);
            line(&[(0.5, 0.0), (0.5, 0.32)]);
        }
        Glyph::Power => {
            arc(0.0, 0.1, 0.72, -50.0, 230.0);
            line(&[(0.0, -0.85), (0.0, 0.05)]);
        }
        Glyph::Warning => {
            line(&[(0.0, -0.8), (0.0, 0.25)]);
            dot(0.0, 0.7, 0.2, ink);
        }
        Glyph::Crosshair => {
            p.circle_stroke(c, s * 0.58, pen);
            for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                line(&[(x * 0.35, y * 0.35), (x, y)]);
            }
        }
        Glyph::Truck => {
            fill(&[(-0.95, -0.5), (0.25, -0.5), (0.25, 0.4), (-0.95, 0.4)], ink);
            fill(&[(0.35, -0.2), (0.72, -0.2), (0.95, 0.1), (0.95, 0.4), (0.35, 0.4)], ink);
            for x in [-0.5, 0.55] {
                dot(x, 0.45, 0.32, back);
                dot(x, 0.45, 0.2, ink);
            }
        }
        Glyph::Crate => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::new(1.6, 1.3) * s), 1.0, pen, StrokeKind::Middle);
            line(&[(-0.8, -0.15), (0.8, -0.15)]);
        }
        Glyph::Look => {
            p.circle_stroke(at(-0.2, -0.2), s * 0.55, pen);
            line(&[(0.22, 0.22), (0.85, 0.85)]);
        }
        Glyph::Plant => {
            line(&[(-0.85, 0.2), (-0.85, 0.8), (0.85, 0.8), (0.85, 0.2)]);
            line(&[(0.0, -0.9), (0.0, 0.3)]);
            line(&[(-0.42, -0.1), (0.0, 0.32), (0.42, -0.1)]);
        }
        Glyph::Waves => {
            dot(0.0, 0.0, 0.24, ink);
            for r in [0.55, 0.98] {
                arc(0.0, 0.0, r, -45.0, 45.0);
                arc(0.0, 0.0, r, 135.0, 225.0);
            }
        }
        Glyph::Bolt => {
            fill(&[(0.25, -1.0), (0.1, 0.12), (-0.6, 0.12)], ink);
            fill(&[(-0.25, 1.0), (-0.1, -0.12), (0.6, -0.12)], ink);
        }
    }
}

/// Spawn points another one stands for: the closest to the middle of a group
/// is kept.
pub fn spare_spawns(markers: &[Marker]) -> HashSet<usize> {
    let mut spare = HashSet::new();
    for layer in [Layer::SpawnPmc, Layer::SpawnScav] {
        let mut left: Vec<usize> = (0..markers.len()).filter(|i| markers[*i].layer == layer).collect();
        while let Some(first) = left.pop() {
            // Everyone within reach of someone of the group.
            let (mut group, mut next) = (vec![first], 0);
            while next < group.len() {
                let at = markers[group[next]].position;
                next += 1;
                left.retain(|i| {
                    let b = markers[*i].position;
                    let near = (at.x - b.x).hypot(at.z - b.z) < SAME_SPAWN && (at.y - b.y).abs() < SAME_FLOOR;
                    if near {
                        group.push(*i);
                    }
                    !near
                });
            }
            let n = group.len() as f32;
            let (x, z) = group.iter().map(|i| markers[*i].position).fold((0.0, 0.0), |(x, z), p| (x + p.x / n, z + p.z / n));
            let far = |i: &usize| (markers[*i].position.x - x).hypot(markers[*i].position.z - z);
            let kept = group.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b)));
            spare.extend(group.into_iter().filter(|i| Some(*i) != kept));
        }
    }
    spare
}

/// Points closer than `reach` to the first one of a group join it. The place
/// of the window on the map plays no part: a group does not change while the
/// map is dragged.
fn gather(points: &[Pos2], reach: f32) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, at) in points.iter().enumerate() {
        match groups.iter_mut().find(|g| points[g[0]].distance(*at) < reach) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    groups
}

/// One marker of each objective: an item can be at several places.
fn distinct(markers: &[Marker], group: &[usize]) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::new();
    for &i in group {
        let same =
            |k: &usize| markers[i].quest.is_some() && (&markers[*k].quest, &markers[*k].detail) == (&markers[i].quest, &markers[i].detail);
        if !kept.iter().any(same) {
            kept.push(i);
        }
    }
    kept
}

/// Fills an area, unless its shape has a hollow, which would be drawn wrong.
fn ground(p: &Painter, corners: &[Pos2], color: Color32) {
    let turns = (0..corners.len()).map(|i| {
        let [a, b, c] = [0, 1, 2].map(|k| corners[(i + k) % corners.len()]);
        (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x)
    });
    let (mut left, mut right) = (false, false);
    for t in turns {
        left |= t > 0.0;
        right |= t < 0.0;
    }
    if !(left && right) {
        p.add(Shape::convex_polygon(corners.to_vec(), color, Stroke::NONE));
    }
}

/// Name in a dark frame of the color of its marker.
pub fn label(p: &Painter, rect: Rect, text: &str, size: f32, color: Color32, opacity: f32) {
    let edge = Stroke::new(1.0, color.gamma_multiply(opacity));
    p.rect(rect, rect.height() / 2.0, DARK.gamma_multiply(0.92 * opacity), edge, StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(size), Color32::WHITE.gamma_multiply(opacity));
}

impl MapApp {
    /// Is a marker on the map, whatever its layer?
    pub(super) fn is_listed(&self, i: usize, m: &Marker) -> bool {
        let icons = self.settings.marker_style == ts_config::MarkerStyle::Icons;
        m.quest.as_ref().is_none_or(|q| self.quests_on.contains(q)) && !(icons && self.spare_spawns.contains(&i))
    }

    /// Markers of a layer on the map, those that share a number together.
    pub(super) fn groups(&self, map: &Loaded, layer: Layer, zoom: f32) -> Vec<Vec<usize>> {
        let listed = map.markers.iter().enumerate().filter(|(i, m)| m.layer == layer && self.is_listed(*i, m));
        let (listed, places): (Vec<usize>, Vec<Pos2>) = listed.map(|(i, m)| (i, Pos2::from(map.projection.to_map(m.position)))).unzip();
        let reach = if gathers(layer) { 2.1 * RADIUS * self.settings.marker_size / zoom } else { 0.0 };
        let of_markers = |group: Vec<usize>| distinct(&map.markers, &group.into_iter().map(|k| listed[k]).collect::<Vec<_>>());
        gather(&places, reach).into_iter().map(of_markers).collect()
    }

    /// Is the number whose list is open still on the map? Yes without a list.
    pub(super) fn group_stands(&self, zoom: f32) -> bool {
        let (Some(group), Some(map)) = (&self.group, &self.map) else { return true };
        let layer = group.first().and_then(|i| map.markers.get(*i)).map(|m| m.layer);
        let icons = self.settings.marker_style == ts_config::MarkerStyle::Icons;
        icons && layer.is_some_and(|l| self.layer_on(l) && self.groups(map, l, zoom).contains(group))
    }

    /// Draws the pins. Gives what is under the
    /// cursor, and adds the names to write.
    pub(super) fn pins(
        &self,
        p: &Painter,
        map: &Loaded,
        view: View,
        screen: Rect,
        cursor: Option<Pos2>,
        names: &mut Vec<Name>,
    ) -> Option<Hit> {
        let r = RADIUS * self.settings.marker_size;
        let on_screen = |v: Vec3| view.to_screen(screen, map.projection.to_map(v));
        let quest = self.quest_shown();
        let mut hit: Option<(f32, Hit)> = None;
        let mut point = |at: Pos2, r: f32, what: Hit| {
            if let Some(d) = cursor.map(|c| c.distance(at)).filter(|d| *d < REACH.max(r))
                && hit.as_ref().is_none_or(|(best, _)| d <= *best)
            {
                hit = Some((d, what));
            }
        };
        let brought_out = |m: &Marker| quest.is_some() && m.quest.as_deref() == quest;
        let opacity = |m: &Marker| match quest {
            Some(_) if brought_out(m) => 1.0,
            Some(_) if m.quest.is_some() => ASIDE,
            _ if map.meta.floor_at(m.position) == self.floor => 1.0,
            _ => ELSEWHERE,
        };
        let on: Vec<Layer> = ORDER.into_iter().filter(|l| self.layer_on(*l)).collect();
        // The areas first: they would dull the pins.
        for (i, m) in map.markers.iter().enumerate().filter(|(_, m)| on.contains(&m.layer)) {
            let ts_map::Shape::Area(corners) = &m.shape else { continue };
            if !self.is_listed(i, m) && !brought_out(m) {
                continue;
            }
            let line: Vec<Pos2> = corners.iter().map(|c| on_screen(*c)).collect();
            if Rect::from_points(&line).intersects(screen) {
                let color = style(m.layer, m.task).1;
                ground(p, &line, color.gamma_multiply(0.22 * opacity(m)));
                let width = if brought_out(m) { 2.5 } else { 1.5 };
                p.add(Shape::closed_line(line, Stroke::new(width, color.gamma_multiply(0.85 * opacity(m)))));
            }
        }
        for layer in on {
            for group in self.groups(map, layer, view.zoom) {
                let first = &map.markers[group[0]];
                let at = on_screen(first.position);
                if !screen.expand(r * 3.0).contains(at) {
                    continue;
                }
                if group.len() > 1 {
                    let strongest = group.iter().map(|i| opacity(&map.markers[*i])).fold(0.0, f32::max);
                    let lit = group.iter().any(|i| brought_out(&map.markers[*i])) || self.group.as_ref() == Some(&group);
                    number(p, layer, group.len(), at, r, strongest, lit);
                    point(at, r, Hit::Group(group));
                    continue;
                }
                let r = if brought_out(first) || self.pinned == Some(group[0]) { r * 1.25 } else { r };
                pin(p, first, at, r, opacity(first));
                point(head(layer, at, r), r, Hit::Marker(group[0]));
                if matches!(layer, Layer::ExtractPmc | Layer::ExtractScav | Layer::Transit | Layer::Boss) {
                    names.push((at + Vec2::new(0.0, 3.0), self.caption(first), style(layer, None).1, opacity(first)));
                }
            }
            // Over the numbers: the one chosen in a list, and the quests shown
            // only for now.
            let alone = |(i, m): &(usize, &Marker)| self.pinned == Some(*i) || (brought_out(m) && !self.is_listed(*i, m));
            let of_layer = map.markers.iter().enumerate().filter(|(_, m)| m.layer == layer && gathers(layer));
            for (i, m) in of_layer.filter(alone) {
                let at = on_screen(m.position);
                if screen.expand(r * 3.0).contains(at) {
                    pin(p, m, at, r * 1.25, 1.0);
                    point(head(layer, at, r), r, Hit::Marker(i));
                }
            }
        }
        hit.map(|(_, h)| h)
    }
}

/// Color of the name of a layer on a dark ground.
pub fn accent(layer: Layer) -> Color32 {
    style(layer, None).1.lerp_to_gamma(Color32::WHITE, 0.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(layer: Layer, x: f32, y: f32, z: f32) -> Marker {
        Marker {
            layer,
            position: Vec3::new(x, y, z),
            shape: Default::default(),
            name: String::new(),
            detail: String::new(),
            rules: Vec::new(),
            quest: None,
            task: None,
        }
    }

    #[test]
    fn icons_can_be_told_apart() {
        assert!(Layer::ALL.iter().all(|l| ORDER.contains(l)));
        for (i, a) in Layer::ALL.iter().enumerate() {
            for b in &Layer::ALL[i + 1..] {
                assert!(style(*a, None) != style(*b, None), "{a:?} and {b:?}");
            }
        }
        let tasks = [Task::Look, Task::Plant, Task::Mark, Task::Shoot, Task::Act].map(|t| style(Layer::Quest, Some(t)).0);
        assert!(tasks.iter().enumerate().all(|(i, a)| !tasks[i + 1..].contains(a)));
    }

    #[test]
    fn one_pin_for_the_spawns_of_a_team() {
        use Layer::{SpawnPmc, SpawnScav};
        let markers = [
            marker(SpawnPmc, 0.0, 0.0, 0.0),
            marker(SpawnPmc, 12.0, 0.0, 0.0),
            // Within reach of the second one only.
            marker(SpawnPmc, 24.0, 0.0, 0.0),
            marker(SpawnPmc, 100.0, 0.0, 0.0),
            marker(SpawnPmc, 12.0, 9.0, 0.0),
            marker(SpawnScav, 1.0, 0.0, 0.0),
            marker(Layer::Boss, 2.0, 0.0, 0.0),
        ];
        assert_eq!(spare_spawns(&markers), HashSet::from([0, 2]), "the middle one stays, and other places, floors, sides");
    }

    #[test]
    fn close_markers_are_gathered_and_objectives_counted_once() {
        let at = |x: f32| Pos2::new(x, 0.0);
        assert_eq!(gather(&[at(0.0), at(50.0), at(8.0), at(55.0)], 10.0), [vec![0, 2], vec![1, 3]]);
        assert_eq!(gather(&[at(0.0), at(0.0)], 0.0).len(), 2, "never gathered");
        let of =
            |quest: &str, detail: &str| Marker { quest: Some(quest.into()), detail: detail.into(), ..marker(Layer::Quest, 0.0, 0.0, 0.0) };
        let markers = [of("a", "find"), of("a", "find"), of("a", "leave"), of("b", "find")];
        assert_eq!(distinct(&markers, &[0, 1, 2, 3]), [0, 2, 3]);
        let locks = [marker(Layer::Lock, 0.0, 0.0, 0.0), marker(Layer::Lock, 1.0, 0.0, 0.0)];
        assert_eq!(distinct(&locks, &[0, 1]), [0, 1]);
    }
}
