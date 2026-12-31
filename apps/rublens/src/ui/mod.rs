#![cfg_attr(not(debug_assertions), allow(dead_code, unused_imports))]

#[cfg(any(debug_assertions, test))]
pub mod gallery;
mod icon;
mod number;

pub use icon::{Icon, paint as paint_icon};
pub use number::{Slider, number};

use crate::theme::{self, color, motion, radius, size, space};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Margin, Pos2, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
    Widget, WidgetInfo,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
}

impl Look {
    pub fn of(ui: &Ui, r: &Response) -> Look {
        #[cfg(debug_assertions)]
        if let Some(forced) = gallery::forced(ui) {
            return forced;
        }
        if !ui.is_enabled() {
            return Look::default();
        }
        Look { hovered: r.hovered(), pressed: r.is_pointer_button_down_on(), focused: r.has_focus() }
    }
}

fn surface(ui: &Ui, r: &Response, look: Look, base: Color32) -> Color32 {
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), look.hovered, motion::FADE);
    base.blend(if look.pressed { color::PRESSED } else { color::HOVER.gamma_multiply(hover) })
}

fn focus_ring(ui: &Ui, rect: Rect, corner: f32, look: Look) {
    if look.focused {
        ui.painter().rect_stroke(rect.expand(1.0), corner + 1.0, Stroke::new(size::FOCUS, color::ACCENT), StrokeKind::Outside);
    }
}

fn line_of(ui: &Ui, text: &str, font: FontId, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

fn paint_line(ui: &Ui, galley: std::sync::Arc<egui::Galley>, left_center: Pos2, ink: Color32) {
    let at = left_center - Vec2::new(0.0, galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Quiet,
}

pub struct Button<'a> {
    width: Option<f32>,
    text: &'a str,
    kind: Kind,
    icon: Option<Icon>,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str) -> Self {
        Button { width: None, text, kind: Kind::Secondary, icon: None }
    }

    pub fn width(self, width: f32) -> Self {
        Button { width: Some(width), ..self }
    }

    pub fn kind(self, kind: Kind) -> Self {
        Button { kind, ..self }
    }

    pub fn icon(self, icon: Icon) -> Self {
        Button { icon: Some(icon), ..self }
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let kind = if self.kind == Kind::Primary && !ui.is_enabled() { Kind::Secondary } else { self.kind };
        let font = if kind == Kind::Primary { theme::strong() } else { theme::body() };
        let icon = self.icon.map_or(0.0, |_| size::ICON + space::XS);
        let room = self.width.map_or(f32::INFINITY, |w| w - icon - 2.0 * space::XS);
        let galley = line_of(ui, self.text, font, room);
        let content = icon + galley.size().x;
        let width = self.width.unwrap_or(content + 2.0 * space::M);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(width, size::CONTROL), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.text));
        let look = Look::of(ui, &r);
        let (base, stroke, ink) = match kind {
            Kind::Primary => (color::ACCENT, Stroke::NONE, color::ON_ACCENT),
            Kind::Secondary => (color::RAISED, theme::border(), color::TEXT),
            Kind::Quiet => (Color32::TRANSPARENT, Stroke::NONE, color::TEXT_SECONDARY),
        };
        let lit = kind == Kind::Quiet && (look.hovered || look.focused);
        let ink = if lit { color::TEXT } else { ink };
        ui.painter().rect(rect, radius::CONTROL, surface(ui, &r, look, base), stroke, StrokeKind::Inside);
        let left = rect.center().x - content / 2.0;
        if let Some(icon) = self.icon {
            icon::paint(ui.painter(), icon, Pos2::new(left + size::ICON / 2.0, rect.center().y), ink);
        }
        paint_line(ui, galley, Pos2::new(left + icon, rect.center().y), ink);
        focus_ring(ui, rect, radius::CONTROL, look);
        r
    }
}

pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text))
}

pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size::CONTROL), Sense::click());
    icon_face(ui, rect, r, icon, false, name)
}

pub fn icon_at(ui: &mut Ui, rect: Rect, id: egui::Id, icon: Icon, on: bool, name: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click());
    icon_face(ui, rect, r, icon, on, name)
}

fn icon_face(ui: &Ui, rect: Rect, r: Response, icon: Icon, on: bool, name: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    let look = Look::of(ui, &r);
    ui.painter().rect_filled(rect, radius::CONTROL, surface(ui, &r, look, Color32::TRANSPARENT));
    let ink = match (on, look.hovered || look.focused) {
        (true, _) => color::ACCENT,
        (false, true) => color::TEXT,
        (false, false) => color::TEXT_SECONDARY,
    };
    icon::paint(ui.painter(), icon, rect.center(), ink);
    focus_ring(ui, rect, radius::CONTROL, look);
    tip(r, name)
}

pub fn disclosure(ui: &mut Ui, text: &str, open: bool, about: &str) -> Response {
    let around = size::ICON + space::XS + 2.0 * space::S;
    let galley = line_of(ui, text, theme::strong(), (ui.available_width() - around).max(0.0));
    let (rect, r) = ui.allocate_exact_size(Vec2::new(galley.size().x + around, ui.spacing().interact_size.y), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), open, text));
    row_ground(ui, rect, &r, false);
    paint_line(ui, galley, Pos2::new(rect.left() + space::S, rect.center().y), color::TEXT);
    let at = Pos2::new(rect.right() - space::S - size::ICON / 2.0, rect.center().y);
    icon::paint(ui.painter(), if open { Icon::ChevronUp } else { Icon::ChevronDown }, at, color::TEXT_SECONDARY);
    tip(r, about)
}

pub fn text_row(ui: &mut Ui, text: RichText, indent: f32) -> Response {
    let width = ui.available_width();
    let text = egui::WidgetText::from(text);
    let room = width - indent - space::S;
    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Wrap), room, theme::small());
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + space::S), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), galley.text()));
    row_ground(ui, rect, &r, false);
    paint_line(ui, galley.clone(), Pos2::new(rect.left() + indent, rect.center().y), color::TEXT_SECONDARY);
    r
}

pub fn mark(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size::ICON), Sense::hover());
    if let Some(shape) = tone.icon() {
        icon::paint(ui.painter(), shape, rect.center(), tone.color());
    }
    r.widget_info(|| WidgetInfo::labeled(Role::Image, true, text));
    r.on_hover_text(text)
}

pub fn tip(r: Response, text: &str) -> Response {
    if r.has_focus() {
        r.show_tooltip_text(text);
        r
    } else {
        r.on_hover_text(text)
    }
}

pub fn help(ui: &mut Ui, text: &str) -> Response {
    let r = help_mark(ui);
    tip(r, text)
}

pub fn help_mark(ui: &mut Ui) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(size::ICON, size::CONTROL), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), "?"));
    let look = Look::of(ui, &r);
    let mark = Rect::from_center_size(rect.center(), Vec2::splat(size::ICON));
    let ink = if look.hovered || look.focused { color::TEXT } else { color::TEXT_SECONDARY };
    ui.painter().rect(mark, size::ICON / 2.0, surface(ui, &r, look, Color32::TRANSPARENT), theme::border(), StrokeKind::Inside);
    ui.painter().text(mark.center(), Align2::CENTER_CENTER, "?", theme::small(), ink);
    focus_ring(ui, mark, size::ICON / 2.0, look);
    r
}

#[derive(Clone, Copy, PartialEq)]
enum Toggle {
    Switch,
    Check,
}

fn toggle(ui: &mut Ui, on: &mut bool, text: &str, shape: Toggle) -> Response {
    let mark = if shape == Toggle::Switch { size::SWITCH } else { Vec2::splat(size::ICON) };
    let gap = if text.is_empty() { 0.0 } else { space::S };
    let room = ui.available_width() - mark.x - gap;
    let width = if room < size::LABEL { f32::INFINITY } else { room };
    let galley = ui.painter().layout(text.to_owned(), theme::body(), Color32::PLACEHOLDER, width);
    let wanted = Vec2::new(mark.x + gap + galley.size().x, galley.size().y.max(ui.spacing().interact_size.y));
    let (rect, mut r) = ui.allocate_exact_size(wanted, Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let on = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), on, text));
    let look = Look::of(ui, &r);
    let slot = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - mark.y / 2.0), mark);
    let lit = ui.ctx().animate_bool_with_time(r.id.with("on"), on, motion::FADE);
    let edge = theme::mix(color::BORDER, color::ACCENT, lit);
    let corner = if shape == Toggle::Switch { mark.y / 2.0 } else { space::XS };
    let fill = surface(ui, &r, look, theme::mix(color::RAISED, color::RAISED.blend(color::SELECTION), lit));
    ui.painter().rect(slot, corner, fill, Stroke::new(size::BORDER, edge), StrokeKind::Inside);
    match shape {
        Toggle::Switch => {
            let x = if on { slot.right() - mark.y / 2.0 } else { slot.left() + mark.y / 2.0 };
            let knob = theme::mix(color::TEXT_SECONDARY, color::ACCENT, lit);
            ui.painter().circle_filled(Pos2::new(x, slot.center().y), mark.y / 2.0 - space::XS + size::BORDER, knob);
        }
        Toggle::Check if on => icon::paint(ui.painter(), Icon::Check, slot.center(), color::ACCENT),
        Toggle::Check => {}
    }
    paint_line(ui, galley, Pos2::new(slot.right() + gap, rect.center().y), color::TEXT);
    focus_ring(ui, slot, corner, look);
    r
}

pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    toggle(ui, on, text, Toggle::Switch)
}

pub fn switch_if(ui: &mut Ui, enabled: bool, on: &mut bool, text: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| switch(ui, on, text)).inner
}

pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    toggle(ui, on, text, Toggle::Check)
}

pub struct Segment<'a> {
    pub text: &'a str,
    pub selected: bool,
    pub automatic: bool,
    pub tip: Option<&'a str>,
    pub min_width: f32,
}

impl<'a> Segment<'a> {
    pub fn new(text: &'a str, selected: bool) -> Self {
        Segment { text, selected, automatic: false, tip: None, min_width: 0.0 }
    }

    pub fn tip(self, tip: &'a str) -> Self {
        Segment { tip: Some(tip), ..self }
    }

    pub fn automatic(self, min_width: f32) -> Self {
        Segment { automatic: true, min_width, ..self }
    }
}

pub fn segments(ui: &mut Ui, items: &[Segment]) -> Option<usize> {
    let mut clicked = None;
    let back = ui.painter().add(egui::Shape::Noop);
    let group = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            for (i, item) in items.iter().enumerate() {
                let r = segment(ui, item);
                let r = if let Some(text) = item.tip { tip(r, text) } else { r };
                if r.clicked() {
                    clicked = Some(i);
                }
            }
        });
    });
    let frame = egui::epaint::RectShape::new(group.response.rect, radius::CONTROL, color::PANEL, theme::border(), StrokeKind::Inside);
    ui.painter().set(back, frame);
    clicked
}

fn segment(ui: &mut Ui, item: &Segment) -> Response {
    let galley = line_of(ui, item.text, theme::body(), f32::INFINITY);
    let width = (galley.size().x + 2.0 * space::M).max(item.min_width);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, size::CONTROL), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), item.selected, item.text));
    let look = Look::of(ui, &r);
    let (base, ink) = match (item.selected, item.automatic) {
        (true, false) => (color::SELECTION, color::ACCENT),
        (true, true) => (color::RAISED, color::TEXT),
        (false, _) => (Color32::TRANSPARENT, color::TEXT_SECONDARY),
    };
    let ink = if !item.selected && (look.hovered || look.focused) { color::TEXT } else { ink };
    let edge = match (item.selected, item.automatic) {
        (true, false) => Stroke::new(size::BORDER, color::ACCENT),
        (true, true) => theme::border(),
        _ => Stroke::NONE,
    };
    ui.painter().rect(rect, radius::CONTROL, surface(ui, &r, look, base), edge, StrokeKind::Inside);
    paint_line(ui, galley.clone(), Pos2::new(rect.center().x - galley.size().x / 2.0, rect.center().y), ink);
    focus_ring(ui, rect.shrink(1.0), radius::CONTROL, look);
    r
}

pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> bool {
    let shown: Vec<_> = items.iter().map(|(v, text)| Segment::new(text, v == value)).collect();
    match segments(ui, &shown) {
        Some(i) if items[i].0 != *value => {
            *value = items[i].0;
            true
        }
        _ => false,
    }
}

pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (item, text) in items {
            if tab(ui, item == value, text, space::M).clicked() {
                *value = *item;
            }
        }
    });
}

pub fn tab(ui: &mut Ui, selected: bool, text: &str, margin: f32) -> Response {
    let galley = line_of(ui, text, theme::body(), f32::INFINITY);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(galley.size().x + 2.0 * margin, size::ROW), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Tab, ui.is_enabled(), selected, text));
    let look = Look::of(ui, &r);
    ui.painter().rect_filled(rect, radius::CONTROL, surface(ui, &r, look, Color32::TRANSPARENT));
    if selected {
        let line = Rect::from_min_max(Pos2::new(rect.left() + margin, rect.bottom() - size::MARK), rect.max - Vec2::X * margin);
        ui.painter().rect_filled(line, 0.0, color::ACCENT);
    }
    let ink = if selected || look.hovered || look.focused { color::TEXT } else { color::TEXT_SECONDARY };
    paint_line(ui, galley, Pos2::new(rect.left() + margin, rect.center().y), ink);
    focus_ring(ui, rect.shrink(size::MARK), radius::CONTROL, look);
    r
}

pub fn focus_mark(ui: &Ui, rect: Rect, r: &Response) {
    focus_ring(ui, rect.shrink(size::MARK), radius::CONTROL, Look::of(ui, r));
}

pub fn row_ground(ui: &Ui, rect: Rect, r: &Response, selected: bool) {
    let look = Look::of(ui, r);
    let base = if selected { color::SELECTION } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, radius::CONTROL, surface(ui, r, look, base));
    if selected {
        let corner = radius::CONTROL.min(rect.height() / 4.0);
        let line = Vec2::new(size::MARK, rect.height() - 2.0 * corner);
        ui.painter().rect_filled(Rect::from_min_size(rect.left_top() + Vec2::new(0.0, corner), line), 0.0, color::ACCENT);
    }
    focus_ring(ui, rect.shrink(size::MARK), radius::CONTROL, look);
}

pub struct Row<'a> {
    text: &'a str,
    icon: Option<Icon>,
    value: Option<&'a str>,
    selected: bool,
    role: Role,
    height: f32,
}

impl<'a> Row<'a> {
    pub fn new(text: &'a str, selected: bool) -> Self {
        Row { text, icon: None, value: None, selected, role: Role::Button, height: size::ROW }
    }

    pub fn icon(self, icon: Icon) -> Self {
        Row { icon: Some(icon), ..self }
    }

    pub fn value(self, value: &'a str) -> Self {
        Row { value: Some(value), ..self }
    }

    pub fn role(self, role: Role) -> Self {
        Row { role, ..self }
    }

    pub fn dense(self) -> Self {
        Row { height: size::ROW_DENSE, ..self }
    }
}

impl Widget for Row<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let value = self.value.map(|v| line_of(ui, v, theme::mono(), f32::INFINITY));
        let taken = value.as_ref().map_or(0.0, |v| v.size().x + space::S);
        let icon = self.icon.map_or(0.0, |_| size::ICON + space::S);
        let around = 2.0 * space::M + icon + taken;
        let extend = ui.wrap_mode() == egui::TextWrapMode::Extend;
        let room = if extend { f32::INFINITY } else { (ui.available_width() - around).max(0.0) };
        let galley = line_of(ui, self.text, theme::body(), room);
        let width = ui.available_width().max(galley.size().x + around);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(width, self.height), Sense::click());
        r.widget_info(|| WidgetInfo::selected(self.role, ui.is_enabled(), self.selected, self.text));
        row_ground(ui, rect, &r, self.selected);
        let mut x = rect.left() + space::M;
        if let Some(shape) = self.icon {
            let ink = if self.selected { color::ACCENT } else { color::TEXT_SECONDARY };
            icon::paint(ui.painter(), shape, Pos2::new(x + size::ICON / 2.0, rect.center().y), ink);
            x += icon;
        }
        let cut = galley.elided;
        paint_line(ui, galley, Pos2::new(x, rect.center().y), color::TEXT);
        if let Some(value) = value {
            let left = rect.right() - space::M - value.size().x;
            paint_line(ui, value, Pos2::new(left, rect.center().y), color::TEXT_SECONDARY);
        }
        if cut { tip(r, self.text) } else { r }
    }
}

pub fn select(ui: &mut Ui, id: &str, current: &str, options: impl FnOnce(&mut Ui)) -> Response {
    let name = ui.make_persistent_id(id);
    let before = egui::ComboBox::is_open(ui.ctx(), name);
    let shown = egui::ComboBox::from_id_salt(id)
        .width(size::FIELD)
        .selected_text(current)
        .icon(|ui, rect, visuals, _| icon::paint(ui.painter(), Icon::ChevronDown, rect.center(), visuals.fg_stroke.color))
        .show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            options(ui);
        });
    if before && !egui::ComboBox::is_open(ui.ctx(), name) && ui.ctx().memory(|m| m.focused_via().is_some()) {
        shown.response.request_focus();
    }
    shown.response
}

pub fn choices<T: Clone + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, items: &[(T, &str)]) {
    let current = items.iter().find(|(v, _)| v == value).map_or("", |(_, text)| *text);
    let mut picked = None;
    select(ui, id, current, |ui| {
        for (v, text) in items {
            if ui.add(Row::new(text, v == value).role(Role::RadioButton)).clicked() {
                picked = Some(v.clone());
            }
        }
    });
    if let Some(v) = picked {
        *value = v;
    }
}

pub fn field(text: &mut String) -> egui::TextEdit<'_> {
    let margin = Margin::symmetric(space::S as i8, 0);
    egui::TextEdit::singleline(text)
        .margin(margin)
        .desired_width(size::FIELD)
        .min_size(Vec2::new(0.0, size::CONTROL))
        .align(Align2::LEFT_CENTER)
}

pub fn hint(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(theme::body()).color(color::TEXT_SECONDARY))
}

pub fn caption(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(theme::small()).color(color::TEXT_SECONDARY))
}

pub fn title(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(theme::title()).color(color::TEXT))
}

pub fn section(ui: &mut Ui, text: &str) {
    if ui.cursor().top() > ui.min_rect().top() + space::XS {
        ui.add_space(space::M);
        separator(ui);
        ui.add_space(space::M);
    }
    title(ui, text);
}

pub fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size::BORDER), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color::BORDER);
}

pub fn stack<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        content(ui)
    })
    .inner
}

pub fn row<L, R>(ui: &mut Ui, name: impl FnOnce(&mut Ui) -> L, control: impl FnOnce(&mut Ui, L) -> R) -> R {
    let line = Vec2::new(ui.available_width(), size::ROW);
    ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(size::ROW);
        let named = ui
            .allocate_ui_with_layout(Vec2::new(size::LABEL, size::ROW), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(size::LABEL);
                name(ui)
            })
            .inner;
        control(ui, named)
    })
    .inner
}

pub fn setting<R>(ui: &mut Ui, name: &str, about: Option<&str>, control: impl FnOnce(&mut Ui) -> R) -> R {
    let label = |ui: &mut Ui| {
        let taken = about.map_or(0.0, |_| size::ICON + space::S);
        let galley = ui.painter().layout(name.to_owned(), theme::body(), Color32::PLACEHOLDER, size::LABEL - taken);
        let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
        paint_line(ui, galley, rect.left_center(), color::TEXT);
        if let Some(about) = about {
            help(ui, about);
        }
    };
    row(ui, label, |ui, ()| control(ui))
}

pub fn option(ui: &mut Ui, on: &mut bool, text: &str, about: Option<&str>) -> Response {
    let line = Vec2::new(ui.available_width(), size::ROW);
    ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(size::ROW);
        let taken = about.map_or(0.0, |_| size::ICON + space::S);
        let r = ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - taken);
            switch(ui, on, text)
        });
        if let Some(about) = about {
            help(ui, about);
        }
        r.inner
    })
    .inner
}

pub fn keycap(ui: &mut Ui, key: &str) -> Response {
    let galley = line_of(ui, key, theme::mono(), f32::INFINITY);
    let width = (galley.size().x + 2.0 * space::XS).max(size::KEYCAP);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, size::KEYCAP), Sense::hover());
    ui.painter().rect(rect, space::XS, color::RAISED, theme::border(), StrokeKind::Inside);
    paint_line(ui, galley.clone(), Pos2::new(rect.center().x - galley.size().x / 2.0, rect.center().y), color::TEXT_SECONDARY);
    r
}

pub fn key_field(ui: &mut Ui, text: &str, waiting: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(size::FIELD, size::CONTROL), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    let look = Look::of(ui, &r);
    let (edge, ink) = if waiting { (Stroke::new(size::BORDER, color::ACCENT), color::ACCENT) } else { (theme::border(), color::TEXT) };
    ui.painter().rect(rect, radius::CONTROL, surface(ui, &r, look, color::RAISED), edge, StrokeKind::Inside);
    let galley = line_of(ui, text, if waiting { theme::body() } else { theme::mono() }, rect.width() - 2.0 * space::S);
    paint_line(ui, galley.clone(), Pos2::new(rect.center().x - galley.size().x / 2.0, rect.center().y), ink);
    focus_ring(ui, rect, radius::CONTROL, look);
    r
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Success,
    Info,
    Warning,
    Error,
}

impl Tone {
    pub fn color(self) -> Color32 {
        match self {
            Tone::Neutral => color::TEXT_SECONDARY,
            Tone::Success => color::SUCCESS,
            Tone::Info => color::INFO,
            Tone::Warning => color::WARNING,
            Tone::Error => color::ERROR,
        }
    }

    fn icon(self) -> Option<Icon> {
        match self {
            Tone::Neutral => None,
            Tone::Success => Some(Icon::Check),
            Tone::Info => Some(Icon::Info),
            Tone::Warning => Some(Icon::Warning),
            Tone::Error => Some(Icon::Error),
        }
    }
}

pub fn status(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        if let Some(shape) = tone.icon() {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size::ICON), Sense::hover());
            icon::paint(ui.painter(), shape, rect.center(), tone.color());
        }
        let ink = if matches!(tone, Tone::Neutral) { color::TEXT_SECONDARY } else { color::TEXT };
        ui.add(egui::Label::new(RichText::new(text).font(theme::body()).color(ink)).wrap());
    })
    .response
}

pub fn notice(ui: &mut Ui, tone: Tone, text: &str, action: Option<&str>) -> bool {
    let frame = egui::Frame::new()
        .fill(color::PANEL)
        .stroke(theme::border())
        .corner_radius(radius::CONTROL)
        .inner_margin(Margin::symmetric(space::M as i8, space::S as i8));
    let mut clicked = false;
    frame.show(ui, |ui| {
        let button_width = action.map_or(0.0, |a| line_of(ui, a, theme::body(), f32::INFINITY).size().x + 2.0 * space::M + space::S);
        let room = ui.available_width() - button_width;
        let text_width = room - size::ICON - space::XS;
        let height = ui.painter().layout(text.to_owned(), theme::body(), color::TEXT, text_width).size().y.max(size::CONTROL);
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), height), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(height);
            ui.allocate_ui_with_layout(Vec2::new(room, height), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(room - space::S);
                status(ui, tone, text);
            });
            if let Some(action) = action {
                clicked = button(ui, action).clicked();
            }
        });
    });
    clicked
}

pub fn placeholder(ui: &mut Ui, tone: Tone, text: &str, action: Option<&str>) -> bool {
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(space::L);
        if let Some(shape) = tone.icon() {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size::ICON), Sense::hover());
            icon::paint(ui.painter(), shape, rect.center(), tone.color());
        }
        hint(ui, text);
        if let Some(action) = action {
            clicked = button(ui, action).clicked();
        }
        ui.add_space(space::L);
    });
    clicked
}

pub fn panel(content: Margin) -> egui::Frame {
    egui::Frame::new().fill(color::PANEL).inner_margin(content)
}

pub fn floating() -> egui::Frame {
    egui::Frame::new().fill(color::RAISED).stroke(theme::border()).shadow(theme::shadow())
}

pub fn dialog<R>(ctx: &egui::Context, id: &str, name: &str, content: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let frame = floating().corner_radius(radius::DIALOG).inner_margin(Margin::same(space::L as i8));
    let shown = egui::Modal::new(egui::Id::unique(id)).frame(frame).backdrop_color(color::BACKDROP).show(ctx, |ui| {
        ui.set_width(size::DIALOG);
        title(ui, name);
        content(ui)
    });
    let close = shown.should_close();
    (shown.inner, close)
}

pub fn toast(ctx: &egui::Context, tone: Tone, text: &str) {
    egui::Area::new(egui::Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, Vec2::splat(-space::L)).order(egui::Order::Foreground).show(
        ctx,
        |ui| {
            floating()
                .corner_radius(radius::PANEL)
                .inner_margin(Margin::symmetric(space::M as i8, space::S as i8))
                .show(ui, |ui| status(ui, tone, text));
        },
    );
}

pub fn follow_focus(ui: &Ui, area: &str) {
    let last = egui::Id::unique(("followed focus", area));
    let focused = ui.memory(|m| m.focused());
    if ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<Option<egui::Id>>(last), focused)) == focused {
        return;
    }
    let by_keyboard = ui.memory(|m| m.focused_via().is_some_and(|d| d != egui::FocusDirection::None));
    if let Some(r) = focused.filter(|_| by_keyboard).and_then(|id| ui.ctx().read_response(id))
        && ui.min_rect().contains_rect(r.rect)
        && (!r.interact_rect.is_positive() || ui.clip_rect().intersects(r.interact_rect))
        && !ui.clip_rect().shrink(space::XL).contains_rect(r.rect)
    {
        ui.scroll_to_rect(r.rect.expand(space::XL), None);
    }
}
