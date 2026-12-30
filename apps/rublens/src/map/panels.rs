//! Bar at the top of the map, and its panels: layers and squad.

use super::paint::{MATES, MUTED, TEXT, sign};
use super::{MapApp, Panel, has_keyboard};
use crate::ui_kit::{self, BAR, GOLD, GREEN, WARNING};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};
use ts_config::MarkerStyle;
use ts_group::{InviteCode, Status};
use ts_map::{Layer, meta};

pub const HEADER: f32 = 32.0;
const PANEL_WIDTH: f32 = 252.0;
/// Thickness of the edges that resize the window.
const EDGE: f32 = 5.0;

impl MapApp {
    pub(super) fn layer_name(&self, layer: Layer) -> &'static str {
        self.t(&format!("layer_{}", layer.id()))
    }

    pub(super) fn floor_name<'a>(&self, english: &'a str) -> &'a str {
        let key = match english {
            "2nd Floor" | "Second Level" => "floor_2",
            "3rd Floor" => "floor_3",
            "4th Floor" => "floor_4",
            "5th Floor" => "floor_5",
            "Underground" => "underground",
            "Garage" => "garage",
            "Tunnels" => "tunnels",
            "Bunkers" => "bunkers",
            "Technical" => "technical",
            other => return other,
        };
        self.t(key)
    }

    /// "now", "3 min", "2 h".
    pub(super) fn age(&self, secs: i64) -> String {
        match secs {
            ..=29 => self.t("now").to_owned(),
            30..=3599 => format!("{} min", ((secs + 30) / 60).max(1)),
            _ => format!("{} h", secs / 3600),
        }
    }

    pub(super) fn map_name(&self, key: &str) -> String {
        let known = self.map.as_ref().and_then(|m| m.all_names.get(key));
        known.cloned().unwrap_or_else(|| {
            // Without the data: the name in the address.
            // It may come from a mate: anything but a map, or empty words.
            let words = key.split('-').map(|w| match w.chars().next() {
                Some(c) if w != "of" => format!("{}{}", c.to_uppercase(), &w[c.len_utf8()..]),
                _ => w.to_owned(),
            });
            words.collect::<Vec<_>>().join(" ")
        })
    }

    /// Bar that moves the window; `true` when its cross is clicked. A standard
    /// window has the bar of Windows for that: only the pin is left here.
    pub(super) fn header(&mut self, ui: &mut egui::Ui, rect: Rect) -> bool {
        ui.painter().rect_filled(rect, 0.0, BAR);
        let standard = self.standard_now;
        if !standard {
            let drag = ui.interact(rect, ui.scope_id().with("move"), Sense::click_and_drag());
            self.grab(&drag, (false, false, false));
        }

        // From the right: close, minimize, always on top.
        let button = |ui: &mut egui::Ui, place: f32, name: &str, hint: &str| {
            let at = Pos2::new(rect.right() - 18.0 - 24.0 * place, rect.center().y);
            ui.interact(Rect::from_center_size(at, Vec2::splat(24.0)), ui.scope_id().with(name), Sense::click()).on_hover_text(hint)
        };
        let lines = |ui: &egui::Ui, r: &egui::Response, color: Color32, lines: &[[(f32, f32); 2]]| {
            let color = if r.hovered() { Color32::WHITE } else { color };
            for line in lines {
                ui.painter().line_segment(line.map(|(x, y)| r.rect.center() + Vec2::new(x, y)), Stroke::new(1.5, color));
            }
        };
        let mut closed = false;
        if !standard {
            let close = button(ui, 0.0, "close", self.t("close_hint"));
            lines(ui, &close, MUTED, &[[(-4.5, -4.5), (4.5, 4.5)], [(4.5, -4.5), (-4.5, 4.5)]]);
            closed = close.clicked();
            let minimize = button(ui, 1.0, "minimize", self.t("minimize_hint"));
            lines(ui, &minimize, MUTED, &[[(-4.5, 4.0), (4.5, 4.0)]]);
            if minimize.clicked()
                && let Some(w) = self.window
            {
                w.minimize();
            }
        }
        let on_top = self.settings.on_top;
        let pin = button(ui, if standard { 0.0 } else { 2.0 }, "on_top", self.t(if on_top { "on_top_hint" } else { "not_on_top_hint" }));
        // A drawing pin: head, body, collar, needle.
        let drawing = [
            [(-3.0, -5.5), (3.0, -5.5)],
            [(-2.0, -5.5), (-2.0, 0.0)],
            [(2.0, -5.5), (2.0, 0.0)],
            [(-4.5, 0.5), (4.5, 0.5)],
            [(0.0, 0.5), (0.0, 6.0)],
        ];
        lines(ui, &pin, if on_top { GOLD } else { MUTED }, &drawing);
        if pin.clicked() {
            self.save(|m| m.on_top = !on_top);
        }

        let inner = Rect::from_min_max(rect.min + Vec2::new(8.0, 0.0), Pos2::new(pin.rect.left() - 4.0, rect.bottom()));
        // The tabs take their room first; the name of the map has the rest.
        let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let left = {
            let ui = &mut tabs;
            // Numbers only when there is room.
            let wide = inner.width() > 420.0;
            let mates = self.roster.members().len();
            let squad =
                if self.code.is_some() && wide { format!("{} ({})", self.t("squad"), mates + 1) } else { self.t("squad").to_owned() };
            ui.spacing_mut().item_spacing.x = 2.0;
            for (panel, key) in super::details::PANELS.into_iter().rev() {
                let text = match (panel, self.bring_count()) {
                    (Panel::Squad, _) => squad.clone(),
                    (Panel::Bring, 1..) if wide => format!("{} ({})", self.t(key), self.bring_count()),
                    _ => self.t(key).to_owned(),
                };
                let open = self.panel == Some(panel);
                if ui_kit::tab(ui, open, &text, 13.5, HEADER).clicked() {
                    self.panel = (!open).then_some(panel);
                }
            }
            if self.code.is_some() {
                let color = match self.status {
                    _ if self.raid_missed => WARNING,
                    Status::Connected => GREEN,
                    Status::Connecting => MUTED,
                    Status::Offline | Status::Limited => WARNING,
                };
                let (dot, r) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, color);
                r.on_hover_text(if self.raid_missed { self.t("raid_missed") } else { self.status_text() });
            }
            ui.min_rect().left()
        };
        let rest = Rect::from_min_max(inner.min, Pos2::new(left - 6.0, inner.bottom()));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let mut chosen = None;
        let title = self.map.as_ref().map_or_else(|| self.map_name(&self.wanted), |m| m.name.clone());
        let name = RichText::new(format!("{title} ⏷")).font(ui_kit::display(15.0)).color(GOLD);
        egui::containers::menu::MenuButton::from_button(egui::Button::new(name).truncate()).ui(&mut ui, |ui| {
            for m in meta::all() {
                if ui.selectable_label(self.wanted == m.key, self.map_name(&m.key)).clicked() {
                    chosen = Some(m.key.clone());
                    ui.close();
                }
            }
        });
        if let Some(key) = chosen {
            self.show_map(&key);
        }
        closed
    }

    /// Left, right and bottom edges, and the lower corners.
    pub(super) fn edges(&mut self, ui: &mut egui::Ui, full: Rect) {
        use egui::CursorIcon::{ResizeHorizontal, ResizeNeSw, ResizeNwSe, ResizeVertical};
        let top = full.top() + HEADER;
        let (l, r, b) = (full.left(), full.right(), full.bottom());
        let corner = EDGE * 2.5;
        let zones = [
            ("left", Rect::from_min_max(Pos2::new(l, top), Pos2::new(l + EDGE, b - corner)), (true, false, false), ResizeHorizontal),
            ("right", Rect::from_min_max(Pos2::new(r - EDGE, top), Pos2::new(r, b - corner)), (false, true, false), ResizeHorizontal),
            ("bottom", Rect::from_min_max(Pos2::new(l + corner, b - EDGE), Pos2::new(r - corner, b)), (false, false, true), ResizeVertical),
            ("bottom_left", Rect::from_min_max(Pos2::new(l, b - corner), Pos2::new(l + corner, b)), (true, false, true), ResizeNeSw),
            ("bottom_right", Rect::from_min_max(Pos2::new(r - corner, b - corner), Pos2::new(r, b)), (false, true, true), ResizeNwSe),
        ];
        for (name, zone, edges, icon) in zones {
            let response = ui.interact(zone, ui.scope_id().with(name), Sense::drag()).on_hover_and_drag_cursor(icon);
            self.grab(&response, edges);
        }
    }

    /// Part of the map that the open panel leaves free; all of it when the
    /// window is too small to spare any.
    pub(super) fn clear(&self, screen: Rect) -> Rect {
        let right = screen.right() - PANEL_WIDTH - 16.0;
        let covered = self.panel.is_some() && right - screen.left() > 200.0;
        Rect::from_min_max(screen.min, Pos2::new(if covered { right } else { screen.right() }, screen.bottom()))
    }

    pub(super) fn panel(ui: &mut egui::Ui, body: Rect, content: impl FnOnce(&mut egui::Ui)) {
        let width = PANEL_WIDTH.min(body.width() - 16.0);
        let rect = Rect::from_min_max(Pos2::new(body.right() - 8.0 - width, body.top() + 6.0), body.max - Vec2::splat(8.0));
        // The panel takes the mouse: the map behind neither zooms nor moves.
        let builder = egui::UiBuilder::new().max_rect(rect).id_salt("panel").sense(Sense::click_and_drag());
        let mut ui = ui.new_child(builder);
        let back = ui.painter().add(egui::Shape::Noop);
        let shown = egui::Frame::new().inner_margin(12.0).show(&mut ui, |ui| {
            let max_height = rect.height() - 24.0;
            egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, content);
        });
        ui.painter().set(back, ui_kit::panel_shape(shown.response.rect, GOLD));
    }

    pub(super) fn layers_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let mut toggled = None;
        let before = (self.settings.follow, self.settings.zoom, self.settings.place_names, self.settings.path);
        let (mut follow, mut zoom, mut names, mut path) = before;
        let mut style = self.settings.marker_style;
        Self::panel(ui, body, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.label(self.t("marker_style"));
                for (choice, key) in [(MarkerStyle::Shapes, "style_shapes"), (MarkerStyle::Icons, "style_icons")] {
                    ui.selectable_value(&mut style, choice, self.t(key));
                }
            });
            ui.add_space(3.0);
            for layer in Layer::ALL {
                let counted = |(i, k): &(usize, &ts_map::Marker)| k.layer == layer && self.is_listed(*i, k);
                let count = self.map.as_ref().map_or(0, |m| m.markers.iter().enumerate().filter(counted).count());
                let mut on = self.layer_on(layer);
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                    let opacity = if count > 0 { 1.0 } else { 0.35 };
                    match style {
                        MarkerStyle::Shapes => sign(ui.painter(), layer, icon.center(), 5.5, opacity),
                        MarkerStyle::Icons => super::pins::badge(ui.painter(), layer, None, icon.center(), 7.5, opacity),
                    }
                    let color = if count > 0 { TEXT } else { MUTED };
                    if ui_kit::switch(ui, &mut on, RichText::new(self.layer_name(layer)).color(color)).changed() {
                        toggled = Some((layer, on));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(count.to_string()).color(MUTED).size(11.0));
                    });
                });
            }
            if self.source.progress.is_none() && self.layer_on(Layer::Quest) {
                ui.label(RichText::new(self.t("quests_need_token")).color(MUTED).size(11.5));
            }
            ui.separator();
            ui_kit::switch(ui, &mut names, self.t("place_names"));
            ui_kit::switch(ui, &mut path, self.t("path"));
            ui_kit::switch(ui, &mut follow, self.t("follow"));
            // The zoom comes with the centering.
            ui.add_enabled(follow, ui_kit::Switch::new(&mut zoom, self.t("zoom")));
        });
        if let Some((layer, on)) = toggled {
            self.save(|m| {
                m.layers.retain(|l| l != layer.id());
                if on {
                    m.layers.push(layer.id().to_owned());
                }
            });
        }
        if style != self.settings.marker_style {
            self.group = None;
            self.save(|m| m.marker_style = style);
        }
        if (follow, zoom, names, path) != before {
            self.save(|m| (m.follow, m.zoom, m.place_names, m.path) = (follow, zoom, names, path));
        }
    }

    fn status_text(&self) -> &'static str {
        self.t(match self.status {
            Status::Connecting => "connecting",
            Status::Connected => "connected",
            Status::Offline => "offline",
            Status::Limited => "limited",
        })
    }

    /// Where a mate is, in words. `drawn`: they are on the map shown.
    pub(super) fn where_is(&self, m: &ts_group::Member, drawn: bool) -> String {
        let now = ts_core::time::now_unix();
        let Some(place) = m.place_at(now) else { return self.t("not_in_raid").to_owned() };
        let raid = self.raid.as_ref().and_then(|r| r.id.as_deref());
        let more = if !drawn && m.is_elsewhere(raid) {
            self.t("other_raid").to_owned()
        } else if place.at.is_some() {
            self.age(now - m.seen)
        } else {
            self.t("no_screenshot").to_owned()
        };
        format!("{} · {more}", self.map_name(&place.map))
    }

    pub(super) fn squad_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let mut join = None;
        let mut leave = false;
        let mut look_at = None;
        let mut look_at_mark = None;
        let mut typing = false;
        let (mut name, mut typed) = (std::mem::take(&mut self.name_edit), std::mem::take(&mut self.code_edit));
        let mut refused = self.code_refused;
        let mut copied = self.copied;
        Self::panel(ui, body, |ui| {
            let Some(code) = &self.code else {
                ui.label(RichText::new(self.t("squad_hint")).color(MUTED).size(12.0));
                ui.add_space(6.0);
                ui.label(self.t("your_name"));
                let field = ui.add(egui::TextEdit::singleline(&mut name).hint_text(self.t("default_name")).desired_width(f32::INFINITY));
                typing |= has_keyboard(&field);
                ui.add_space(6.0);
                if ui.add(egui::Button::new(self.t("create")).min_size(Vec2::new(ui.available_width(), 26.0))).clicked() {
                    match InviteCode::random() {
                        Ok(code) => join = Some(code),
                        Err(e) => tracing::warn!("no invite code: {e}"),
                    }
                }
                ui.add_space(8.0);
                ui.label(self.t("have_a_code"));
                let field = ui.add(egui::TextEdit::singleline(&mut typed).hint_text("XXXX-XXXX-XXXX").desired_width(f32::INFINITY));
                typing |= has_keyboard(&field);
                if field.changed() {
                    refused = false;
                }
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let clicked = ui.add_enabled(!typed.trim().is_empty(), egui::Button::new(self.t("join"))).clicked();
                if entered || clicked {
                    match InviteCode::parse(&typed) {
                        Some(code) => join = Some(code),
                        None => refused = true,
                    }
                }
                if refused {
                    ui.label(RichText::new(self.t("wrong_code")).color(WARNING));
                }
                return;
            };
            ui.label(self.t("invite_code"));
            ui.horizontal(|ui| {
                ui.label(RichText::new(code.to_string()).monospace().size(15.0).color(GOLD));
                let done = copied.is_some_and(|t: Instant| t.elapsed() < Duration::from_secs(2));
                // Same width in both states: the button stays in place.
                let copy = egui::Button::new(self.t(if done { "copied" } else { "copy" })).min_size(Vec2::new(66.0, 0.0));
                if ui.add(copy).clicked() {
                    ui.ctx().copy_text(code.to_string());
                    copied = Some(Instant::now());
                    ui.ctx().request_repaint_after(Duration::from_secs(2));
                }
            });
            ui.label(RichText::new(self.t("code_hint")).color(MUTED).size(11.5));
            if self.status != Status::Connected {
                let color = if self.status == Status::Connecting { MUTED } else { WARNING };
                ui.label(RichText::new(self.status_text()).color(color).size(12.0));
            }
            if self.raid_missed {
                ui.label(RichText::new(self.t("raid_missed")).color(WARNING).size(12.0));
            }
            ui.separator();
            if self.roster.members().is_empty() {
                ui.label(RichText::new(self.t("nobody")).color(MUTED));
            }
            for m in self.roster.members() {
                let here = self.map.as_ref().and_then(|map| self.position_here(m, map));
                let place = self.where_is(m, here.is_some());
                let text = RichText::new(&m.name).color(MATES[m.slot % MATES.len()]).strong();
                let row = ui.add_enabled(here.is_some(), egui::Button::new(text).frame(false));
                if row.on_hover_text(self.t("show_mate")).clicked() {
                    look_at = here;
                }
                ui.label(RichText::new(place).color(MUTED).size(11.5));
                if let Some((at, date)) = self.map.as_ref().and_then(|map| self.mark_here(m, map)) {
                    let text = format!("{} · {}", self.t("shows_a_place"), self.age(ts_core::time::now_unix() - date));
                    let row = ui.add(egui::Button::new(RichText::new(text).size(11.5)).frame(false));
                    if row.on_hover_text(self.t("show_mate")).clicked() {
                        look_at_mark = Some(at);
                    }
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new(self.t("mark_hint")).color(MUTED).size(11.5));
            ui.separator();
            leave = ui.button(self.t("leave")).clicked();
        });
        (self.name_edit, self.code_edit, self.code_refused, self.copied) = (name, typed, refused, copied);
        self.typing |= typing;
        if let Some(code) = join {
            self.code_edit.clear();
            self.join(code);
        }
        if leave {
            self.leave();
        }
        if let Some(([x, y, z], _)) = look_at {
            let position = ts_map::Vec3::new(x, y, z);
            let floor = self.map.as_ref().and_then(|m| m.meta.floor_at(position));
            self.show_floor(floor);
            self.center_on(position);
        }
        if let Some([x, z]) = look_at_mark {
            self.center_on(ts_map::Vec3::new(x, 0.0, z));
        }
    }
}
