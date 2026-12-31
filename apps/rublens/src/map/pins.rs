//! Markers drawn as pins with an icon. Those that are close become one, with
//! their number. The icons are drawn here: no image, sharp at any size.

use super::MapApp;
use super::icons::{self, Icon};
use super::load::Loaded;
use super::paint::{ASIDE, ELSEWHERE, Hit, Name, REACH};
use super::view::View;
use crate::ui_kit::GOLD;
use eframe::egui::{self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use std::collections::HashSet;
use ts_map::markers::Task;
use ts_map::{Layer, Marker, Rule, Vec3};

/// Spawn points of one team are a few meters apart: closer than this (meters),
/// one pin stands for all. Measured on the data: 140 points on Woods, 28
/// places at 20 m, 27 at 50 m.
const SAME_SPAWN: f32 = 20.0;
/// Two floors of a building are two places.
const SAME_FLOOR: f32 = 5.0;
/// Radius of a pin, in points.
const RADIUS: f32 = 11.5;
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

/// Color of the extracts of both sides.
const SHARED: Color32 = Color32::from_rgb(0x40, 0xB5, 0xBF);
const LIGHT: Color32 = Color32::from_rgb(0xEB, 0xEB, 0xEB);
/// Icons of the conditions.
const CONDITION: Color32 = Color32::from_rgb(0xC9, 0x9A, 0x1C);

/// Icon, color, and is it a pin whose point shows the place? The colors are
/// those of the maps of TarkovTracker.org.
fn style(layer: Layer, task: Option<Task>) -> (Icon, Color32, bool) {
    let c = Color32::from_rgb;
    match layer {
        Layer::ExtractPmc => (Icon::Pmc, c(0x2B, 0xA8, 0x6A), true),
        Layer::ExtractScav => (Icon::Skull, c(0x3C, 0x9A, 0xDD), true),
        Layer::Transit => (Icon::Transfer, c(0xCF, 0x59, 0x59), true),
        Layer::Quest => {
            let icon = match task {
                None | Some(Task::Visit) => Icon::Eye,
                Some(Task::Find) => Icon::Magnify,
                Some(Task::Plant) => Icon::Tray,
                Some(Task::Mark) => Icon::Waves,
                Some(Task::Shoot) => Icon::Pistol,
                Some(Task::Act) => Icon::Press,
            };
            (icon, c(0xF5, 0x9E, 0x0B), false)
        }
        Layer::SpawnPmc => (Icon::Group, c(0x22, 0x80, 0xC3), true),
        Layer::SpawnScav => (Icon::Skull, c(0x6B, 0x7F, 0x8E), true),
        Layer::Boss => (Icon::Pirate, c(0xB2, 0x34, 0x34), true),
        Layer::Lock => (Icon::Key, c(0x9A, 0x74, 0x48), false),
        Layer::Switch => (Icon::Power, c(0x9C, 0x5F, 0xC4), false),
        Layer::Hazard => (Icon::Exclamation, c(0xD0, 0x4A, 0x3A), false),
        Layer::Gun => (Icon::Pistol, c(0xC8, 0x6A, 0x24), false),
        Layer::Btr => (Icon::Truck, c(0x5E, 0x6F, 0x7A), true),
        Layer::Container => (Icon::Cube, c(0x6F, 0x6A, 0x5E), false),
    }
}

/// The same for a marker: an extract of both sides has its own look.
fn style_of(m: &Marker) -> (Icon, Color32, bool) {
    if m.shared { (Icon::ExitRun, SHARED, true) } else { style(m.layer, m.task) }
}

/// Icon of a condition.
pub fn rule_icon(rule: &Rule) -> Icon {
    match rule {
        Rule::Pay { .. } => Icon::Money,
        Rule::Give { .. } => Icon::Cube,
        Rule::Carry(_) => Icon::Tools,
        Rule::Key(_) => Icon::Key,
        Rule::Coop => Icon::Pair,
        Rule::Flare => Icon::Flare,
        Rule::GreenFlares => Icon::Smoke,
        Rule::NoBackpack => Icon::NoBag,
        Rule::NoArmor => Icon::NoArmor,
        Rule::Train(..) | Rule::Window(..) => Icon::Train,
        Rule::After(_) => Icon::Timer,
        Rule::Skill(..) => Icon::Arm,
        Rule::Activate | Rule::Step(_) => Icon::Power,
        Rule::Vehicle | Rule::Chance(_) | Rule::Sometimes => Icon::Alert,
        Rule::Unclear | Rule::Unknown => Icon::Question,
    }
}

/// Icon of a condition on its dark ground.
pub fn condition(p: &Painter, icon: Icon, at: Pos2, size: f32) {
    p.circle(at, size * 0.8, Color32::from_black_alpha(217), Stroke::new(1.0, Color32::from_white_alpha(64)));
    icons::draw(p, icon, at, size, CONDITION);
}

/// Do the markers of this layer become a number when they are close?
fn gathers(layer: Layer) -> bool {
    matches!(layer, Layer::Quest | Layer::Lock | Layer::Switch | Layer::Hazard | Layer::Gun | Layer::Container)
}

/// Icon in a circle, centered on `at`: lists, cards and the panel of layers.
pub fn badge(p: &Painter, layer: Layer, task: Option<Task>, at: Pos2, r: f32, opacity: f32) {
    disc(p, style(layer, task), at, r, opacity, layer == Layer::Quest);
}

/// The badge of a marker.
pub fn badge_of(p: &Painter, m: &Marker, at: Pos2, r: f32) {
    disc(p, style_of(m), at, r, 1.0, m.layer == Layer::Quest);
}

fn disc(p: &Painter, (icon, color, _): (Icon, Color32, bool), at: Pos2, r: f32, opacity: f32, dark: bool) {
    p.circle(at, r, color.gamma_multiply(opacity), Stroke::new((r * 0.08).max(1.0), Color32::WHITE.gamma_multiply(opacity)));
    shine(p, at, r, opacity);
    // Dark on the light color of the quests.
    let ink = if dark { Color32::from_rgb(10, 10, 11) } else { LIGHT };
    icons::draw(p, icon, at, r * 1.2, ink.gamma_multiply(opacity));
}

/// Light from above on a disc, fading toward the bottom.
fn shine(p: &Painter, at: Pos2, r: f32, opacity: f32) {
    let source = Vec2::new(0.0, -0.5) * r;
    let reach = 1.15 * r;
    let light = |far: f32| Color32::from_white_alpha((140.0 * opacity * (1.0 - far / reach).max(0.0)) as u8);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(at + source, light(0.0));
    const SIDES: u32 = 28;
    for i in 0..SIDES {
        let turn = Vec2::angled(i as f32 * std::f32::consts::TAU / SIDES as f32);
        // Where this direction leaves the disc.
        let along = source.dot(turn);
        let rim = 0.94 * r;
        let far = (-along + (along * along - source.length_sq() + rim * rim).max(0.0).sqrt()).min(reach);
        mesh.colored_vertex(at + source + turn * far, light(far));
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % SIDES);
    }
    p.add(Shape::mesh(mesh));
}

/// Size of a marker beside the others: smaller when the quest can do
/// without it.
pub fn weight(m: &Marker) -> f32 {
    if m.optional { 0.72 } else { 1.0 }
}

/// Center of the icon of a marker placed at `at`.
fn head(layer: Layer, at: Pos2, r: f32) -> Pos2 {
    if style(layer, None).2 { at - Vec2::new(0.0, r * std::f32::consts::SQRT_2) } else { at }
}

fn pin(p: &Painter, m: &Marker, at: Pos2, r: f32, opacity: f32) {
    let look = style_of(m);
    let center = head(m.layer, at, r);
    if look.2 {
        p.add(egui::epaint::EllipseShape::filled(at, Vec2::new(0.5, 0.18) * r, Color32::from_black_alpha((140.0 * opacity) as u8)));
        // A drop: the disc, and the tip where its sides meet at a right angle.
        let arc = (0..=24).map(|i| center + Vec2::angled((135.0 + 270.0 * i as f32 / 24.0).to_radians()) * r);
        let edge = Stroke::new((r * 0.08).max(1.0), Color32::WHITE.gamma_multiply(opacity));
        p.add(Shape::convex_polygon(arc.chain([at]).collect(), look.1.gamma_multiply(opacity), edge));
        shine(p, center, r, opacity);
        icons::draw(p, look.0, center, r * 1.2, LIGHT.gamma_multiply(opacity));
    } else {
        disc(p, look, center, r, opacity, m.layer == Layer::Quest);
    }
    // What it asks for, at a glance.
    let mut asks: Vec<Icon> = Vec::new();
    for icon in m.rules.iter().map(rule_icon) {
        if !asks.contains(&icon) {
            asks.push(icon);
        }
    }
    if !asks.is_empty() {
        let (size, step) = (r * 0.8, r * 0.9);
        let width = step * asks.len() as f32 + r * 0.35;
        let pill = Rect::from_min_size(center + Vec2::new(r * 0.55, -r * 1.35), Vec2::new(width, r * 1.15));
        let edge = Stroke::new(1.0, Color32::from_white_alpha((64.0 * opacity) as u8));
        p.rect(pill, pill.height() / 2.0, Color32::from_black_alpha((217.0 * opacity) as u8), edge, StrokeKind::Outside);
        for (i, icon) in asks.into_iter().enumerate() {
            let at = Pos2::new(pill.left() + r * 0.175 + step * (i as f32 + 0.5), pill.center().y);
            icons::draw(p, icon, at, size, CONDITION.gamma_multiply(opacity));
        }
    }
}

/// Number of the markers gathered at `at`.
fn number(p: &Painter, layer: Layer, count: usize, at: Pos2, r: f32, opacity: f32, lit: bool) {
    let edge = if lit { Stroke::new(2.0, GOLD) } else { Stroke::new(1.2, style(layer, None).1.gamma_multiply(opacity)) };
    p.circle(at, r, DARK.gamma_multiply(opacity), edge);
    let text = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let size = if text.len() > 2 { r * 0.85 } else { r * 1.15 };
    p.text(at, Align2::CENTER_CENTER, text, FontId::proportional(size), Color32::WHITE.gamma_multiply(opacity));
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

/// Place of a number on the map. On one of its markers, it would pass for that
/// one and hide where the others are.
pub(super) fn middle(map: &Loaded, group: &[usize]) -> [f32; 2] {
    let places = group.iter().filter_map(|i| map.markers.get(*i)).map(|m| map.projection.to_map(m.position));
    let [x, y] = places.fold([0.0, 0.0], |[x, y], p| [x + p[0], y + p[1]]);
    let count = group.len().max(1) as f32;
    [x / count, y / count]
}

/// Points closer than `reach` to the first one of a group join it. The place
/// of the window on the map plays no part: a group does not change while the
/// map is dragged.
/// Drawn in the middle of their points, two groups may come to touch: they
/// make one.
fn gather(points: &[Pos2], reach: f32) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, at) in points.iter().enumerate() {
        match groups.iter_mut().find(|g| points[g[0]].distance(*at) < reach) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    let center = |g: &[usize]| (g.iter().fold(Vec2::ZERO, |sum, i| sum + points[*i].to_vec2()) / g.len() as f32).to_pos2();
    let mut centers: Vec<Pos2> = groups.iter().map(|g| center(g)).collect();
    let touching = |c: &[Pos2]| (0..c.len()).find_map(|b| Some(((0..b).find(|a| c[*a].distance(c[b]) < reach)?, b)));
    while let Some((a, b)) = touching(&centers) {
        let joined = groups.remove(b);
        centers.remove(b);
        groups[a].extend(joined);
        centers[a] = center(&groups[a]);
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
        m.quest.as_ref().is_none_or(|q| self.quests_on.contains(q))
            && !self.finished.contains(&i)
            && !(icons && self.spare_spawns.contains(&i))
    }

    /// An extract of both sides is drawn once.
    pub(super) fn is_drawn(&self, i: usize, m: &Marker) -> bool {
        self.is_listed(i, m) && !(m.shared && m.layer == Layer::ExtractScav && self.layer_on(Layer::ExtractPmc))
    }

    /// Markers of `layer` to draw at their own place, whatever number counts
    /// them: the chosen one and those of the quest brought out. A lit number
    /// that is already there is left in sight, to open its list.
    pub(super) fn apart(&self, map: &Loaded, layer: Layer, zoom: f32) -> Vec<usize> {
        if !gathers(layer) {
            return Vec::new();
        }
        let quest = self.quest_shown();
        let of_quest = |m: &Marker| quest.is_some() && m.quest.as_deref() == quest;
        let own =
            map.markers.iter().enumerate().filter(|(i, m)| m.layer == layer && of_quest(m) && !self.finished.contains(i)).map(|(i, _)| i);
        let mut apart: Vec<usize> = self.gathered(map, layer, zoom, own.collect()).into_iter().flatten().collect();
        let chosen = self.pinned.filter(|i| map.markers.get(*i).is_some_and(|m| m.layer == layer));
        // The chosen one last, over the others.
        let place = |i: usize| Pos2::from(map.projection.to_map(map.markers[i].position));
        let near = 0.5 * RADIUS * self.settings.marker_size / zoom;
        let mut numbers = self.groups(map, layer, zoom);
        numbers.retain(|g| g.len() > 1 && g.iter().any(|i| of_quest(&map.markers[*i])));
        let numbers: Vec<Pos2> = numbers.iter().map(|g| middle(map, g).into()).collect();
        apart.retain(|i| Some(*i) != chosen && numbers.iter().all(|n| n.distance(place(*i)) > near));
        apart.extend(chosen);
        apart
    }

    /// Markers of a layer on the map, those that share a number together.
    pub(super) fn groups(&self, map: &Loaded, layer: Layer, zoom: f32) -> Vec<Vec<usize>> {
        let listed = map.markers.iter().enumerate().filter(|(i, m)| m.layer == layer && self.is_drawn(*i, m));
        self.gathered(map, layer, zoom, listed.map(|(i, _)| i).collect())
    }

    fn gathered(&self, map: &Loaded, layer: Layer, zoom: f32, listed: Vec<usize>) -> Vec<Vec<usize>> {
        let places: Vec<Pos2> = listed.iter().map(|i| Pos2::from(map.projection.to_map(map.markers[*i].position))).collect();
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

    /// Name of the marker under the cursor, over all the others.
    pub(super) fn name_pointed(&self, p: &Painter, m: &Marker, at: Pos2) {
        let name = if m.name.is_empty() { self.layer_name(m.layer) } else { &m.name };
        let size = 12.0 * self.settings.marker_size;
        let text = p.layout_no_wrap(name.to_owned(), FontId::proportional(size), Color32::WHITE).size();
        let below = if style(m.layer, None).2 { 3.0 } else { RADIUS * self.settings.marker_size + 2.0 };
        let rect = Align2::CENTER_TOP.anchor_size(at + Vec2::new(0.0, below), text + Vec2::new(12.0, 3.0));
        label(p, rect, name, size, style_of(m).1, 1.0);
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
            if self.finished.contains(&i) || !self.is_drawn(i, m) && !brought_out(m) {
                continue;
            }
            let line: Vec<Pos2> = corners.iter().map(|c| on_screen(*c)).collect();
            if Rect::from_points(&line).intersects(screen) {
                let color = style_of(m).1;
                ground(p, &line, color.gamma_multiply(0.22 * opacity(m)));
                let width = if brought_out(m) { 2.5 } else { 1.5 };
                p.add(Shape::closed_line(line, Stroke::new(width, color.gamma_multiply(0.85 * opacity(m)))));
            }
        }
        for layer in on {
            for group in self.groups(map, layer, view.zoom) {
                let first = &map.markers[group[0]];
                let at = view.to_screen(screen, middle(map, &group));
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
                let r = weight(first) * r;
                let r = if brought_out(first) || self.pinned == Some(group[0]) { r * 1.25 } else { r };
                pin(p, first, at, r, opacity(first));
                point(head(layer, at, r), r, Hit::Marker(group[0]));
                if matches!(layer, Layer::ExtractPmc | Layer::ExtractScav | Layer::Transit | Layer::Boss) {
                    names.push((at + Vec2::new(0.0, 3.0), first.name.clone(), style_of(first).1, opacity(first)));
                }
            }
            // Over the numbers: the one chosen in a list, and the quest brought
            // out, each at its own place.
            for i in self.apart(map, layer, view.zoom) {
                let m = &map.markers[i];
                let at = on_screen(m.position);
                if screen.expand(r * 3.0).contains(at) {
                    pin(p, m, at, weight(m) * r * 1.25, 1.0);
                    point(head(layer, at, r), r, Hit::Marker(i));
                }
            }
        }
        hit.map(|(_, h)| h)
    }
}

/// Color of a marker in a text on a dark ground.
pub fn accent(m: &Marker) -> Color32 {
    style_of(m).1.lerp_to_gamma(Color32::WHITE, 0.25)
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
            objective: None,
            shared: false,
            defined: false,
            optional: false,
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
        let tasks = [Task::Visit, Task::Find, Task::Plant, Task::Mark, Task::Shoot, Task::Act].map(|t| style(Layer::Quest, Some(t)).0);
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
        // Middles at 4.5 and 11: the numbers would cover each other.
        assert_eq!(gather(&[at(0.0), at(9.0), at(11.0)], 10.0), [vec![0, 1, 2]]);
        let of =
            |quest: &str, detail: &str| Marker { quest: Some(quest.into()), detail: detail.into(), ..marker(Layer::Quest, 0.0, 0.0, 0.0) };
        let markers = [of("a", "find"), of("a", "find"), of("a", "leave"), of("b", "find")];
        assert_eq!(distinct(&markers, &[0, 1, 2, 3]), [0, 2, 3]);
        let locks = [marker(Layer::Lock, 0.0, 0.0, 0.0), marker(Layer::Lock, 1.0, 0.0, 0.0)];
        assert_eq!(distinct(&locks, &[0, 1]), [0, 1]);
    }
}
