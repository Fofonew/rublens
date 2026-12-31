//! Bar at the top of the map, and its panels: layers and squad.

use super::paint::{arrow, sign, target};
use super::{MapApp, Panel, has_keyboard};
use crate::theme::{self, color, data, radius, size, space};
use crate::ui::{self, Button, Icon, Kind, Tone};
use eframe::egui::{self, Align, Color32, Layout, Pos2, Rect, RichText, Sense, Vec2, WidgetInfo};
use std::time::{Duration, Instant};
use ts_config::MarkerStyle;
use ts_group::{InviteCode, Status};
use ts_map::Layer;

pub const HEADER: f32 = size::BAR;
const PANEL_WIDTH: f32 = 288.0;
const COPY: f32 = 72.0;
const MATE_ROW: f32 = 40.0;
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
        ui.painter().rect_filled(rect, 0.0, color::PANEL);
        ui.painter().hline(rect.x_range(), rect.bottom(), theme::border());
        let standard = self.standard_now;
        if !standard {
            let drag = ui.interact(rect, ui.scope_id().with("move"), Sense::CLICK | Sense::DRAG);
            self.grab(&drag, (false, false, false));
        }

        // From the right: close, minimize, always on top.
        let place = |n: f32| {
            let at = Pos2::new(rect.right() - 18.0 - size::ROW_DENSE * n, rect.center().y);
            Rect::from_center_size(at, Vec2::splat(size::ROW_DENSE))
        };
        let button = |ui: &mut egui::Ui, n: f32, icon: Icon, on: bool, name: &str, hint: &str| {
            let id = ui.scope_id().with(name);
            ui::icon_at(ui, place(n), id, icon, on, self.t(hint)).clicked()
        };
        let mut closed = false;
        if !standard {
            closed = button(ui, 0.0, Icon::Close, false, "close", "close_hint");
            if button(ui, 1.0, Icon::Minus, false, "minimize", "minimize_hint")
                && let Some(w) = self.window
            {
                w.minimize();
            }
        }
        let on_top = self.settings.on_top;
        let last = if standard { 0.0 } else { 2.0 };
        if button(ui, last, Icon::Pin, on_top, "on_top", if on_top { "on_top_hint" } else { "not_on_top_hint" }) {
            self.save(|m| m.on_top = !on_top);
        }

        let inner = Rect::from_min_max(rect.min + Vec2::new(space::XS, 0.0), Pos2::new(place(last).left() - space::XS, rect.bottom()));
        // The tabs take their room first; the name of the map has the rest.
        let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let left = {
            let ui = &mut tabs;
            // Numbers only when there is room.
            let wide = inner.width() > 420.0;
            let mates = self.roster.members().len();
            let squad =
                if self.code.is_some() && wide { format!("{} ({})", self.t("squad"), mates + 1) } else { self.t("squad").to_owned() };
            ui.spacing_mut().item_spacing.x = 0.0;
            let to_do = self.to_do().count();
            let margin = if wide { space::S } else { space::XS };
            if self.code.is_some() {
                let (tone, text) = self.squad_state();
                ui::mark(ui, tone, text);
            }
            for (panel, key) in super::details::PANELS.into_iter().rev() {
                let text = match (panel, to_do) {
                    (Panel::Squad, _) => squad.clone(),
                    (Panel::Plan, 1..) if wide => format!("{} ({to_do})", self.t(key)),
                    _ => self.t(key).to_owned(),
                };
                let open = self.panel == Some(panel);
                if ui::tab(ui, open, &text, margin).clicked() {
                    (self.panel, self.greeted) = ((!open).then_some(panel), false);
                }
            }
            ui.min_rect().left()
        };
        let rest = Rect::from_min_max(inner.min, Pos2::new(left - space::XS, inner.bottom()));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rest).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let title = self.map.as_ref().map_or_else(|| self.map_name(&self.wanted), |m| m.name.clone());
        ui.spacing_mut().interact_size.y = size::ROW_DENSE;
        if ui::disclosure(&mut ui, &title, self.overview, self.t("overview_hint")).clicked() {
            self.toggle_overview();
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
            let response = ui.interact(zone, ui.scope_id().with(name), Sense::DRAG).on_hover_and_drag_cursor(icon);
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

    /// Most a panel can cover.
    pub(super) fn panel_place(body: Rect) -> Rect {
        let width = PANEL_WIDTH.min(body.width() - 16.0);
        Rect::from_min_max(Pos2::new(body.right() - 8.0 - width, body.top() + 6.0), body.max - Vec2::splat(8.0))
    }

    pub(super) fn panel(ui: &mut egui::Ui, body: Rect, content: impl FnOnce(&mut egui::Ui)) {
        let rect = Self::panel_place(body);
        // The panel takes the mouse: the map behind neither zooms nor moves.
        let builder = egui::UiBuilder::new().max_rect(rect).id_salt("panel").sense(Sense::CLICK | Sense::DRAG);
        let mut ui = ui.new_child(builder);
        let back = ui.painter().add(egui::Shape::Noop);
        let shown = egui::Frame::new().inner_margin(space::M).show(&mut ui, |ui| {
            let max_height = rect.height() - 2.0 * space::M;
            egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                content(ui);
                ui::follow_focus(ui, "map panel");
            });
        });
        let frame = ui::floating().fill(color::PANEL).corner_radius(radius::PANEL);
        ui.painter().set(back, frame.paint(shown.response.rect));
    }

    pub(super) fn layers_panel(&mut self, ui: &mut egui::Ui, body: Rect) {
        let mut toggled = None;
        let before = (self.settings.follow, self.settings.zoom, self.settings.place_names, self.settings.path);
        let (mut follow, mut zoom, mut names, mut path) = before;
        let mut style = self.settings.marker_style;
        Self::panel(ui, body, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.label(self.t("marker_style"));
                ui::segmented(
                    ui,
                    &mut style,
                    &[(MarkerStyle::Shapes, self.t("style_shapes")), (MarkerStyle::Icons, self.t("style_icons"))],
                );
            });
            ui.add_space(space::S);
            ui.spacing_mut().interact_size.y = size::ROW_DENSE;
            for layer in Layer::ALL {
                let counted = |(i, k): &(usize, &ts_map::Marker)| k.layer == layer && self.is_listed(*i, k);
                let count = self.map.as_ref().map_or(0, |m| m.markers.iter().enumerate().filter(counted).count());
                let mut on = self.layer_on(layer);
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(size::ICON), Sense::hover());
                    let opacity = if count > 0 { 1.0 } else { 0.35 };
                    match style {
                        MarkerStyle::Shapes => sign(ui.painter(), layer, icon.center(), 5.5, opacity),
                        MarkerStyle::Icons => super::pins::badge(ui.painter(), layer, None, icon.center(), 7.5, opacity),
                    }
                    if ui::switch(ui, &mut on, self.layer_name(layer)).changed() {
                        toggled = Some((layer, on));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(count.to_string()).font(theme::mono()).color(color::TEXT_SECONDARY));
                    });
                });
            }
            if self.source.progress.is_none() && self.layer_on(Layer::Quest) {
                ui::caption(ui, self.t("quests_need_token"));
            }
            ui.add_space(space::S);
            ui::separator(ui);
            ui.add_space(space::S);
            ui::switch(ui, &mut names, self.t("place_names"));
            ui::switch(ui, &mut path, self.t("path"));
            ui::switch(ui, &mut follow, self.t("follow"));
            // The zoom comes with the centering.
            ui::switch_if(ui, follow, &mut zoom, self.t("zoom"));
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

    fn squad_state(&self) -> (Tone, &'static str) {
        if self.raid_missed {
            return (Tone::Warning, self.t("raid_missed"));
        }
        let tone = match self.status {
            Status::Connected => Tone::Success,
            Status::Connecting => Tone::Info,
            Status::Offline | Status::Limited => Tone::Warning,
        };
        (tone, self.status_text())
    }

    /// Where a mate is, in words. `drawn`: they are on the map shown.
    pub(super) fn where_is(&self, m: &ts_group::Member, drawn: bool) -> String {
        let now = ts_core::time::now_unix();
        let Some(place) = m.place_at(now) else { return self.t("not_in_raid").to_owned() };
        let raid = super::worker::raid_id(self.raid.as_ref());
        let more = if !drawn && m.is_elsewhere(&raid) {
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
            let wide = f32::INFINITY;
            let Some(code) = &self.code else {
                ui::hint(ui, self.t("squad_hint"));
                ui.add_space(space::S);
                ui.label(self.t("your_name"));
                let field = ui.add(ui::field(&mut name).hint_text(self.t("default_name")).desired_width(wide));
                typing |= has_keyboard(&field);
                ui.add_space(space::XS);
                if ui.add(Button::new(self.t("create")).kind(Kind::Primary).width(ui.available_width())).clicked() {
                    match InviteCode::random() {
                        Ok(code) => join = Some(code),
                        Err(e) => tracing::warn!("no invite code: {e}"),
                    }
                }
                ui.add_space(space::S);
                ui.label(self.t("have_a_code"));
                let field = ui.add(ui::field(&mut typed).font(theme::mono()).hint_text("XXXX-XXXX-XXXX").desired_width(wide));
                typing |= has_keyboard(&field);
                if field.changed() {
                    refused = false;
                }
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let clicked = ui.add_enabled(!typed.trim().is_empty(), Button::new(self.t("join")).width(ui.available_width())).clicked();
                if entered || clicked {
                    match InviteCode::parse(&typed) {
                        Some(code) => join = Some(code),
                        None => refused = true,
                    }
                }
                if refused {
                    ui::status(ui, Tone::Error, self.t("wrong_code"));
                }
                return;
            };
            ui.label(self.t("invite_code"));
            ui.horizontal(|ui| {
                ui.label(RichText::new(code.to_string()).font(theme::mono()).color(color::TEXT));
                let done = copied.is_some_and(|t: Instant| t.elapsed() < Duration::from_secs(2));
                // Same width in both states: the button stays in place.
                let text = self.t(if done { "copied" } else { "copy" });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new(text).width(COPY)).clicked() {
                        ui.ctx().copy_text(code.to_string());
                        copied = Some(Instant::now());
                        ui.ctx().request_repaint_after(Duration::from_secs(2));
                    }
                });
            });
            ui::caption(ui, self.t("code_hint"));
            let (tone, text) = self.squad_state();
            if self.raid_missed && self.status != Status::Connected {
                ui::status(ui, if self.status == Status::Connecting { Tone::Info } else { Tone::Warning }, self.status_text());
            }
            ui::status(ui, tone, text);
            ui::separator(ui);
            if self.roster.members().is_empty() {
                ui::hint(ui, self.t("nobody"));
            }
            for m in self.roster.members() {
                let here = self.map.as_ref().and_then(|map| self.position_here(m, map));
                let place = self.where_is(m, here.is_some());
                let ink = data::MATES[m.slot % data::MATES.len()];
                let show = self.t("show_mate");
                if ui.add_enabled_ui(here.is_some(), |ui| mate_row(ui, Glyph::Arrow, ink, &m.name, &place, show)).inner.clicked() {
                    look_at = here;
                }
                if let Some((at, date)) = self.map.as_ref().and_then(|map| self.mark_here(m, map)) {
                    let when = self.age(ts_core::time::now_unix() - date);
                    if mate_row(ui, Glyph::Target, ink, self.t("shows_a_place"), &when, show).clicked() {
                        look_at_mark = Some(at);
                    }
                }
            }
            ui::separator(ui);
            ui::caption(ui, self.t("mark_hint"));
            ui.add_space(space::XS);
            leave = ui::button(ui, self.t("leave")).clicked();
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

#[derive(Clone, Copy)]
enum Glyph {
    Arrow,
    Target,
}

fn mate_row(ui: &mut egui::Ui, glyph: Glyph, ink: Color32, name: &str, place: &str, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), MATE_ROW), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("{name}, {place}")));
    if ui.is_enabled() {
        ui::row_ground(ui, rect, &r, false);
    }
    let at = Pos2::new(rect.left() + space::L, rect.center().y);
    match glyph {
        Glyph::Arrow => arrow(ui.painter(), at, 0.0, 6.0, ink, 1.0),
        Glyph::Target => target(ui.painter(), at, 5.0, ink),
    }
    let left = rect.left() + space::XL + space::S;
    let line = |text: &str, font: egui::FontId, ink: Color32, y: f32| -> bool {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - space::S - left);
        let text = ui.painter().layout_job(job);
        let cut = text.elided;
        ui.painter().galley(Pos2::new(left, y - text.size().y / 2.0), text, ink);
        cut
    };
    let cut = line(name, theme::strong(), color::TEXT, rect.top() + 12.0);
    let cut = line(place, theme::small(), color::TEXT_SECONDARY, rect.top() + 28.0) || cut;
    let r = r.on_hover_text(tip);
    if cut {
        let whole = format!("{name}\n{place}");
        r.on_hover_text(&whole).on_disabled_hover_text(whole)
    } else {
        r
    }
}
