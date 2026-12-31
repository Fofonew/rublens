//! Every map at a glance, above the map: a small picture, the quests with
//! something left there, and how many things they need.

use super::load::{self, Source};
use super::paint::{MUTED, TEXT};
use super::plan::{owned, pack};
use super::view::View;
use super::{MapApp, Panel, Ready, map_area};
use crate::ui_kit::{self, BAR, BORDER, GOLD, SELECTED};
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use ts_map::{Mesh, meta};

pub const HEIGHT: f32 = 104.0;
const ENTRY: Vec2 = Vec2::new(112.0, 92.0);
/// Pictures are made at this size, in pixels.
const PICTURE: [usize; 2] = [192, 96];
/// Points looked at along each side of a pixel, to smooth the edges.
const SAMPLES: usize = 3;
/// The panel only opens by itself beside a map this wide.
const ROOM: f32 = 760.0;

/// Small picture of a drawing, without its other floors.
pub fn small(drawing: &Mesh, floors: &[&str]) -> ColorImage {
    let [w, h] = PICTURE.map(|v| v * SAMPLES);
    let scale = (w as f32 / drawing.size[0].max(1.0)).min(h as f32 / drawing.size[1].max(1.0));
    let corner = [(w as f32 - drawing.size[0] * scale) / 2.0, (h as f32 - drawing.size[1] * scale) / 2.0];
    let mut fine = vec![[0.0f32; 4]; w * h];
    let indices = drawing.groups.iter().filter(|(id, _)| !floors.contains(&id.as_str())).flat_map(|(_, r)| r.clone());
    let indices: Vec<u32> = indices.map(|i| drawing.indices[i as usize]).collect();
    for t in indices.as_chunks::<3>().0 {
        let v = t.map(|i| drawing.vertices[i as usize]);
        let [a, b, c] = v.map(|v| [v.pos[0] * scale + corner[0], v.pos[1] * scale + corner[1]]);
        // The shapes have one color each.
        let color = v[0].color.map(|c| f32::from(c) / 255.0);
        let span = |k: usize, size: usize| {
            let (low, high) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
            (low.floor().max(0.0) as usize)..(high.ceil().max(0.0) as usize).min(size)
        };
        let side = |p: [f32; 2], q: [f32; 2], at: [f32; 2]| (q[0] - p[0]) * (at[1] - p[1]) - (q[1] - p[1]) * (at[0] - p[0]);
        for y in span(1, h) {
            for x in span(0, w) {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let turns = [side(a, b, at), side(b, c, at), side(c, a, at)];
                if turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0) {
                    let under = &mut fine[y * w + x];
                    *under = std::array::from_fn(|k| color[k] + under[k] * (1.0 - color[3]));
                }
            }
        }
    }
    average(&fine, w, SAMPLES)
}

/// One pixel for each square of `side`.
fn average(fine: &[[f32; 4]], width: usize, side: usize) -> ColorImage {
    let (w, h) = (width / side, fine.len() / width / side);
    let pixel = |i: usize| {
        let (x, y) = (i % w * side, i / w * side);
        let square = (y..y + side).flat_map(|y| &fine[y * width + x..y * width + x + side]);
        let sum = square.fold([0.0; 4], |s, p| std::array::from_fn(|k| s[k] + p[k]));
        let [r, g, b, a] = sum.map(|v| (v * 255.0 / (side * side) as f32 + 0.5) as u8);
        Color32::from_rgba_premultiplied(r, g, b, a)
    };
    ColorImage::new([w, h], (0..w * h).map(pixel).collect())
}

/// Smaller image of the `area` (left, top, right, bottom, in pixels) of a map
/// made of tiles.
pub fn smaller(image: &ColorImage, area: [f32; 4]) -> ColorImage {
    let [w, h] = PICTURE.map(|v| v * SAMPLES);
    let size = [(area[2] - area[0]).max(1.0), (area[3] - area[1]).max(1.0)];
    let scale = (size[0] / w as f32).max(size[1] / h as f32);
    let corner = [area[0] - (w as f32 * scale - size[0]) / 2.0, area[1] - (h as f32 * scale - size[1]) / 2.0];
    let point = |i: usize| {
        let at = [corner[0] + ((i % w) as f32 + 0.5) * scale, corner[1] + ((i / w) as f32 + 0.5) * scale];
        let inside = at[0] >= area[0].max(0.0) && at[1] >= area[1].max(0.0) && at[0] < area[2] && at[1] < area[3];
        let [x, y] = at.map(|v| v.max(0.0) as usize);
        let found =
            (inside && x < image.resolution()[0] && y < image.resolution()[1]).then(|| image.pixels()[y * image.resolution()[0] + x]);
        found.map_or([0.0; 4], |c| c.to_array().map(|v| f32::from(v) / 255.0))
    };
    average(&(0..w * h).map(point).collect::<Vec<_>>(), w, SAMPLES)
}

impl MapApp {
    /// Out of a raid, the overview is there if the settings say so. In a raid,
    /// the map has all the room.
    pub(super) fn follow_overview(&mut self) {
        self.set_overview(self.settings.overview && self.raid.is_none());
        self.greet = self.overview;
        if !self.overview && std::mem::take(&mut self.greeted) && self.panel == Some(Panel::Plan) {
            self.panel = None;
        }
    }

    /// Opens the panel that goes with the overview, once the width is known.
    pub(super) fn open_plan(&mut self, width: f32) {
        if std::mem::take(&mut self.greet) && self.panel.is_none() && width >= ROOM {
            (self.panel, self.greeted) = (Some(Panel::Plan), true);
        }
    }

    pub(super) fn set_overview(&mut self, on: bool) {
        if on && !self.overview {
            self.order.clear();
        }
        self.overview = on;
        self.sort_maps();
        self.want_small();
    }

    /// Click on the name of the map. In a raid, the choice is not kept.
    pub(super) fn toggle_overview(&mut self) {
        let on = !self.overview;
        self.set_overview(on);
        if self.raid.is_none() {
            self.save(|m| m.overview = on);
        }
    }

    /// Quests with something left on a map, and things to take there that the
    /// stash is not known to hold.
    pub(super) fn waiting(&self, key: &str) -> (usize, usize) {
        let quests = self.map.as_ref().and_then(|m| m.by_map.get(key)).map_or(&[][..], Vec::as_slice);
        let left = || quests.iter().filter(|q| self.quests_on.contains(&q.id) && q.is_left(&self.counts));
        let missing = pack(left(), &self.counts).iter().filter(|p| owned(&p.need, &self.stash) < p.need.count).count();
        (left().count(), missing)
    }

    /// The maps with the most to do first. The order stays while the overview
    /// is open: what is read does not move.
    pub(super) fn sort_maps(&mut self) {
        if !self.overview || !self.order.is_empty() || self.map.as_ref().is_none_or(|m| m.by_map.is_empty()) {
            return;
        }
        let mut maps: Vec<_> = meta::all().iter().map(|m| (self.waiting(&m.key).0, self.map_name(&m.key), m.key.clone())).collect();
        maps.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        self.order = maps.into_iter().map(|(.., key)| key).collect();
    }

    /// Asks for the small pictures, once if they all come, one after the other.
    fn want_small(&mut self) {
        // Neither in the tests nor in the images of the documentation.
        if !self.overview || self.worker.is_none() || std::mem::replace(&mut self.small_asked, true) {
            return;
        }
        let (source, tx, ctx): (Source, _, _) = (self.source.clone(), self.ready.0.clone(), self.ctx.clone());
        load::spawn(
            move || {
                for m in meta::all() {
                    if tx.send(Ready::Small(m.key.clone(), source.small(m))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            },
            |()| {},
        );
    }

    /// A map shown whole stays whole when its room changes.
    pub(super) fn keep_whole(&mut self, room: Vec2) {
        let (Some(map), Some(view), Some(before)) = (&self.map, self.view, self.canvas.screen) else { return };
        if before.size() != room && View::fit(map_area(map), before.size()).goal() == view.goal() {
            self.view = None;
        }
    }

    pub(super) fn overview_strip(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0.0, BAR);
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
        let mut chosen = None;
        let shown = meta::by_key(&self.wanted).map(|m| m.key.as_str());
        let inner = rect.shrink2(Vec2::new(8.0, 4.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt("overview"));
        // The wheel goes along the maps: there is no other way to go.
        ui.style_mut().always_scroll_the_only_direction = true;
        ui.spacing_mut().item_spacing.x = 4.0;
        egui::ScrollArea::horizontal().auto_shrink(false).show(&mut ui, |ui| {
            ui.horizontal(|ui| {
                // Their order is about to be known: nothing to click by mistake.
                if self.order.is_empty() && self.loading {
                    return;
                }
                let maps: Vec<&str> = if self.order.is_empty() {
                    meta::all().iter().map(|m| m.key.as_str()).collect()
                } else {
                    self.order.iter().map(String::as_str).collect()
                };
                for key in maps {
                    if self.overview_entry(ui, key, shown == Some(key)).clicked() {
                        chosen = Some(key.to_owned());
                    }
                }
            });
        });
        if let Some(key) = chosen {
            self.show_map(&key);
            if self.raid.is_some() {
                self.set_overview(false);
            }
        }
    }

    fn overview_entry(&self, ui: &mut egui::Ui, key: &str, open: bool) -> egui::Response {
        let (rect, r) = ui.allocate_exact_size(ENTRY, Sense::click());
        let name = self.map_name(key);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &name));
        let (quests, missing) = self.waiting(key);
        let p = ui.painter();
        if open {
            p.rect(rect, 5.0, SELECTED, Stroke::new(1.0, GOLD), StrokeKind::Inside);
        } else if r.hovered() {
            p.rect_filled(rect, 5.0, Color32::from_white_alpha(12));
        }
        let light = if open || r.hovered() || quests > 0 { 1.0 } else { 0.4 };
        if let Some(texture) = self.small.get(key) {
            let [w, h] = PICTURE.map(|v| v as f32);
            let size = Vec2::new(w, h) * (44.0 / h);
            let place = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 26.0), size);
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            p.image(texture.id(), place, whole, Color32::WHITE.gamma_multiply(light));
        }
        let line = |y: f32, text: String, font: FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 8.0);
            let text = p.layout_job(job);
            p.galley(Align2::CENTER_CENTER.anchor_size(Pos2::new(rect.center().x, rect.top() + y), text.size()).min, text, color);
        };
        line(56.0, name, ui_kit::display(12.5), if quests > 0 || open { TEXT } else { MUTED });
        if quests > 0 {
            line(71.0, self.t("quest_count").replace("{}", &quests.to_string()), FontId::proportional(11.5), GOLD);
        }
        if missing > 0 {
            line(
                84.0,
                self.t(if self.stash.is_empty() { "bring_count" } else { "missing_count" }).replace("{}", &missing.to_string()),
                FontId::proportional(10.5),
                MUTED,
            );
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_keeps_the_shape_and_leaves_the_other_floors() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g id="Ground"><path fill="#ff0000" d="M0 0h100v50h-100z"/></g><g id="Up"><path fill="#00ff00" d="M0 0h100v100h-100z"/></g></svg>"##;
        let image = small(&Mesh::from_svg(svg).unwrap(), &["Up"]);
        assert_eq!(image.resolution(), PICTURE);
        let at = |x: usize, y: usize| image.pixels()[y * PICTURE[0] + x];
        assert_eq!((at(96, 20), at(96, 80), at(5, 20)), (Color32::RED, Color32::TRANSPARENT, Color32::TRANSPARENT));
        let tiles = smaller(&ColorImage::filled([200, 200], Color32::BLUE), [0.0, 0.0, 100.0, 100.0]);
        assert_eq!((tiles.pixels()[40 * PICTURE[0] + 96], tiles.pixels()[0]), (Color32::BLUE, Color32::TRANSPARENT));
    }
}
