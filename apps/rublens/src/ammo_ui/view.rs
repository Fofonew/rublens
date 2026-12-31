use super::{AmmoApp, Axes, Column, MAX_NAMED, Placed, Round, armor_class, damage, percent, ticks, writes_text};
use crate::theme::{self, color, data, radius, size, space};
use crate::ui::{self, Icon, Tone};
use crate::window::event_hotkey;
use eframe::egui::{
    self, Align, Align2, Color32, Layout, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};
use ts_core::ammo::{self, MAX_ARMOR_CLASS, PENETRATION_PER_CLASS};

const CALIBERS: f32 = 176.0;
const TABLE: f32 = 416.0;
const ROW: f32 = size::ROW_DENSE;
const LOWEST_ROW: f32 = 18.0;
const REACH: f32 = 14.0;
const SEARCH_LENGTH: usize = 40;

impl AmmoApp {
    pub(super) fn draw(&mut self, ui: &mut Ui) -> bool {
        let field = ui.scope_id().with("search");
        let writing = self.toggle.as_ref().is_some_and(writes_text) && ui.memory(|m| m.has_focus(field));
        let (escape, toggled) = ui.input(|i| {
            let escape = i.events.iter().any(|ev| matches!(ev, egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }));
            (escape, self.toggle.is_some() && !writing && i.events.iter().any(|ev| event_hotkey(ev) == self.toggle))
        });
        let mut close = toggled || (escape && self.search.is_empty());
        if escape && !close {
            self.set_search(String::new());
        }
        let full = ui.max_rect();
        let (header, rest) = full.split_top_bottom_at_y(full.top() + size::TOOLBAR);
        let (body, status) = rest.split_top_bottom_at_y(full.bottom() - size::CONTROL);
        ui.painter().rect_filled(full, 0.0, color::WINDOW);
        close |= self.header(ui, header, field);
        self.status(ui, status);
        if self.rounds.is_empty() {
            let texts = (self.t("no_data"), self.t("close"));
            ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
                close |= ui::placeholder(ui, Tone::Error, texts.0, Some(texts.1));
            });
        } else {
            self.body(ui, body);
        }
        let p = ui.painter();
        p.hline(full.x_range(), header.bottom(), theme::border());
        p.hline(full.x_range(), status.top(), theme::border());
        p.rect_stroke(full, 0.0, theme::border(), StrokeKind::Inside);
        close
    }

    fn body(&mut self, ui: &mut Ui, body: Rect) {
        let (calibers, rest) = body.split_left_right_at_x(body.left() + CALIBERS);
        let (chart, table) = rest.split_left_right_at_x(body.right() - TABLE);
        for side in [calibers, table] {
            ui.painter().rect_filled(side, 0.0, color::PANEL);
        }
        for x in [calibers.right(), table.left()] {
            ui.painter().vline(x, body.y_range(), theme::border());
        }
        let hovered = self.hovered.take();
        let mut clicked = None;
        self.caliber_list(ui, calibers.shrink2(Vec2::new(space::S, space::XS)), &mut clicked);
        self.chart(ui, chart.shrink2(Vec2::new(space::L, space::M)), hovered, &mut clicked);
        self.table(ui, table.shrink2(Vec2::new(space::S, space::XS)), hovered);
        if self.hovered != hovered {
            ui.ctx().request_repaint();
        }
        if let Some(code) = clicked {
            self.set_search(String::new());
            self.select(code.as_deref());
        }
    }

    fn header(&mut self, ui: &mut Ui, rect: Rect, field: egui::Id) -> bool {
        let drag = ui.interact(rect, ui.scope_id().with("drag"), Sense::drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        ui.painter().rect_filled(rect, 0.0, color::PANEL);
        let inside = UiBuilder::new().max_rect(rect.shrink2(Vec2::new(space::L, 0.0))).layout(Layout::right_to_left(Align::Center));
        let mut close = false;
        ui.scope_builder(inside, |ui| {
            close = ui::icon_button(ui, Icon::Close, self.t("close")).clicked();
            if !self.rounds.is_empty() {
                self.search_field(ui, field);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui::title(ui, self.t("title")));
        });
        close
    }

    fn status(&self, ui: &mut Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0.0, color::PANEL);
        let inside = UiBuilder::new().max_rect(rect.shrink2(Vec2::new(space::L, 0.0))).layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(inside, |ui| {
            ui::caption(ui, self.t("closes"));
            ui::keycap(ui, self.t("escape"));
            if let Some(key) = &self.toggle {
                ui::keycap(ui, &self.labels.key(key));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui::caption(ui, self.t("hint")));
        });
    }

    fn search_field(&mut self, ui: &mut Ui, id: egui::Id) {
        let mut search = self.search.clone();
        let clearable = !search.is_empty();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(size::FIELD, size::CONTROL), Sense::hover());
        let margin =
            egui::Margin { left: space::S as i8, right: if clearable { size::CONTROL as i8 } else { space::S as i8 }, top: 0, bottom: 0 };
        let input = ui::field(&mut search).id(id).hint_text(self.t("search")).margin(margin).char_limit(SEARCH_LENGTH);
        let field = ui.put(rect, input);
        if !self.toggle.as_ref().is_some_and(writes_text) && ui.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
        if clearable {
            let end = Rect::from_min_max(Pos2::new(rect.right() - size::CONTROL, rect.top()), rect.max);
            let clear = ui.scope_builder(UiBuilder::new().max_rect(end), |ui| ui::icon_button(ui, Icon::Close, self.t("clear"))).inner;
            if clear.clicked() {
                search.clear();
            }
        }
        if search != self.search {
            self.set_search(search);
            ui.ctx().request_repaint();
        }
    }

    fn caliber_list(&self, ui: &mut Ui, rect: Rect, clicked: &mut Option<Option<String>>) {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("calibers"));
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = self.calibers.len() + 1;
        let height = (rect.height() / rows as f32).clamp(LOWEST_ROW, ROW);
        egui::ScrollArea::vertical().id_salt("calibers_scroll").auto_shrink(false).show(&mut ui, |ui| {
            let all = CaliberRow { label: self.t("all_calibers"), rounds: None, slot: None };
            if all.show(ui, height, self.found.is_none() && self.selected.0.is_empty()).clicked() {
                *clicked = Some(None);
            }
            for c in &self.calibers {
                let slot = self.selected.slot(&c.code);
                let row = CaliberRow { label: &c.label, rounds: Some(self.rounds_found(c)), slot };
                if row.show(ui, height, slot.is_some()).clicked() {
                    *clicked = Some(Some(c.code.clone()));
                }
            }
            ui::follow_focus(ui, "calibers");
        });
    }

    fn chart(&mut self, ui: &mut Ui, rect: Rect, highlighted: Option<usize>, clicked: &mut Option<Option<String>>) {
        let plot =
            Rect::from_min_max(rect.min + Vec2::new(space::XL + space::S, space::XL), rect.max - Vec2::new(space::M, space::XL + space::L));
        let shown = self.shown();
        let scaled = |i: &usize| self.found.is_some() || self.is_shown(*i);
        let axes = Axes::new(plot, (0..self.rounds.len()).filter(scaled).map(|i| &self.rounds[i].stats));
        let painter = ui.painter().with_clip_rect(rect);
        self.grid(&painter, rect, &axes);

        let back = painter.with_clip_rect(plot.expand(space::XS));
        for i in (0..self.rounds.len()).filter(|&i| !self.is_shown(i)) {
            back.circle_filled(axes.pos(&self.rounds[i].stats), size::MARK, data::BACKGROUND);
        }
        let points: Vec<Pos2> = shown.iter().map(|&i| axes.pos(&self.rounds[i].stats)).collect();
        for (&i, &p) in shown.iter().zip(&points) {
            marker(&painter, p, self.selected.slot(&self.rounds[i].caliber));
        }
        let named = if self.found.is_some() { shown.len() <= MAX_NAMED } else { !self.selected.0.is_empty() };
        if named {
            let mut placed = Placed::new(rect, &points);
            for (&i, &p) in shown.iter().zip(&points) {
                let galley = painter.layout_no_wrap(self.rounds[i].short_name.clone(), theme::small(), color::TEXT);
                if let Some(at) = placed.label(p, galley.size()) {
                    painter.galley(at.min, galley, color::TEXT);
                }
            }
        }

        let response = ui.interact(rect, ui.scope_id().with("chart"), Sense::CLICK);
        if let Some(cursor) = response.hover_pos() {
            let nearest = shown
                .iter()
                .zip(&points)
                .map(|(&i, p)| (i, p.distance(cursor)))
                .filter(|(_, d)| *d <= REACH)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = nearest {
                self.hovered = Some(i);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    *clicked = Some(Some(self.rounds[i].caliber.clone()));
                }
            }
        }
        if let Some(i) = self.hovered.or(highlighted)
            && let Some(k) = shown.iter().position(|&s| s == i)
        {
            painter.circle_stroke(points[k], space::S, Stroke::new(size::FOCUS, color::ACCENT));
            self.details(&painter, rect, points[k], &self.rounds[i]);
        }
    }

    fn grid(&self, painter: &egui::Painter, rect: Rect, axes: &Axes) {
        let plot = axes.plot;
        for class in 1..=MAX_ARMOR_CLASS {
            let y = axes.y((class * PENETRATION_PER_CLASS) as f32);
            painter.hline(plot.x_range(), y, theme::border());
            let label = self.t("class_n").replace("{}", &class.to_string());
            painter.text(Pos2::new(plot.right(), y - size::MARK), Align2::RIGHT_BOTTOM, label, theme::small(), color::TEXT_SECONDARY);
        }
        for v in ticks(axes.y_range.1) {
            let at = Pos2::new(plot.left() - space::S, axes.y(v));
            painter.text(at, Align2::RIGHT_CENTER, format!("{v:.0}"), theme::mono(), color::TEXT_SECONDARY);
        }
        for v in ticks(axes.x_range.1) {
            let x = axes.x(v);
            painter.vline(x, plot.y_range(), Stroke::new(size::BORDER, color::BORDER.gamma_multiply(0.6)));
            let at = Pos2::new(x, plot.bottom() + space::XS);
            painter.text(at, Align2::CENTER_TOP, format!("{v:.0}"), theme::mono(), color::TEXT_SECONDARY);
        }
        painter.hline(plot.x_range(), plot.bottom(), Stroke::new(size::BORDER, color::TEXT_SECONDARY));
        painter.text(rect.left_top(), Align2::LEFT_TOP, self.t("penetration"), theme::small(), color::TEXT);
        painter.text(rect.right_bottom(), Align2::RIGHT_BOTTOM, self.t("damage"), theme::small(), color::TEXT);
    }

    fn details(&self, painter: &egui::Painter, bounds: Rect, at: Pos2, r: &Round) {
        const WIDTH: f32 = 240.0;
        const LINE: f32 = 20.0;
        let s = &r.stats;
        let lines = [
            ("damage", damage(s)),
            ("penetration", s.penetration.to_string()),
            ("armor_class", armor_class(s)),
            ("armor_damage", format!("{} %", s.armor_damage)),
            ("fragmentation", percent(s.fragmentation)),
            ("speed", format!("{} m/s", s.speed)),
        ];
        let inner = WIDTH - 2.0 * space::M;
        let name = painter.layout(r.name.clone(), theme::strong(), color::TEXT, inner);
        let top = name.size().y + LINE + space::XS;
        let card = Vec2::new(WIDTH, top + lines.len() as f32 * LINE + 2.0 * space::M);
        let x = if at.x + space::L + card.x <= bounds.right() { at.x + space::L } else { at.x - space::L - card.x };
        let y = (at.y - card.y / 2.0).clamp(bounds.top(), (bounds.bottom() - card.y).max(bounds.top()));
        let frame = Rect::from_min_size(Pos2::new(x.max(bounds.left()), y), card);
        painter.add(theme::shadow().as_shape(frame, radius::PANEL));
        painter.rect(frame, radius::PANEL, color::RAISED, theme::border(), StrokeKind::Inside);
        let inside = frame.shrink(space::M);
        let under = inside.top() + name.size().y;
        painter.galley(inside.min, name, color::TEXT);
        let caliber = ammo::caliber_label(&r.caliber);
        painter.text(Pos2::new(inside.left(), under + LINE / 2.0), Align2::LEFT_CENTER, caliber, theme::small(), color::TEXT_SECONDARY);
        for (i, (key, value)) in lines.into_iter().enumerate() {
            let y = inside.top() + top + (i as f32 + 0.5) * LINE;
            painter.text(Pos2::new(inside.left(), y), Align2::LEFT_CENTER, self.t(key), theme::body(), color::TEXT_SECONDARY);
            painter.text(Pos2::new(inside.right(), y), Align2::RIGHT_CENTER, value, theme::mono(), color::TEXT);
        }
    }

    fn table(&mut self, ui: &mut Ui, rect: Rect, highlighted: Option<usize>) {
        let (header, body) = rect.split_top_bottom_at_y(rect.top() + ROW);
        let columns = if self.found.is_some() || self.selected.0.is_empty() { Column::ALL_CALIBERS } else { Column::COMPARED };
        let mut x = rect.left() + space::S;
        for (column, key, width) in columns {
            let cell = Rect::from_min_size(Pos2::new(x, header.top()), Vec2::new(width, ROW));
            x += width;
            self.column_name(ui, cell, column, key);
        }
        ui.painter().hline(rect.x_range(), header.bottom(), theme::border());

        let order = self.table_order();
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("rounds"));
        if order.is_empty() {
            if ui::placeholder(&mut child, Tone::Neutral, self.t("not_found"), Some(self.t("clear"))) {
                self.set_search(String::new());
            }
            return;
        }
        child.spacing_mut().item_spacing.y = 0.0;
        let mut hovered = None;
        egui::ScrollArea::vertical().id_salt("rounds_scroll").auto_shrink(false).show_rows(&mut child, ROW, order.len(), |ui, range| {
            for &i in &order[range] {
                let (row, response) = ui.allocate_exact_size(Vec2::new(rect.width(), ROW), Sense::hover());
                if response.hovered() {
                    hovered = Some(i);
                }
                if highlighted == Some(i) || response.hovered() {
                    ui.painter().rect_filled(row, radius::CONTROL, color::PRESSED);
                }
                self.table_row(ui, row, &columns, &self.rounds[i]);
            }
        });
        if hovered.is_some() {
            self.hovered = hovered;
        }
    }

    fn column_name(&mut self, ui: &mut Ui, cell: Rect, column: Column, key: &str) {
        let r = ui.interact(cell, ui.scope_id().with(("column", key)), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.t(key)));
        if r.clicked() {
            self.sort = if self.sort.0 == column { (column, !self.sort.1) } else { (column, !column.is_text()) };
        }
        let sorted = self.sort.0 == column;
        let ink = if sorted {
            color::ACCENT
        } else if r.hovered() || r.has_focus() {
            color::TEXT
        } else {
            color::TEXT_SECONDARY
        };
        let text = match (sorted, self.sort.1) {
            (true, true) => format!("↓{}", self.t(key)),
            (true, false) => format!("↑{}", self.t(key)),
            _ => self.t(key).to_owned(),
        };
        let (at, align) = cell_anchor(column, cell);
        ui.painter().text(at, align, text, theme::small(), ink);
        ui::focus_mark(ui, cell, &r);
    }

    fn table_row(&self, ui: &Ui, row: Rect, columns: &[super::ColumnSpec], r: &Round) {
        let s = &r.stats;
        let mut x = row.left() + space::S;
        for &(column, _, width) in columns {
            let cell = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(width, ROW));
            x += width;
            let text = match column {
                Column::Name => r.short_name.clone(),
                Column::Caliber => ammo::caliber_label(&r.caliber).to_owned(),
                Column::Damage => damage(s),
                Column::Penetration => s.penetration.to_string(),
                Column::Class => armor_class(s),
                Column::Armor => format!("{} %", s.armor_damage),
                Column::Fragmentation => percent(s.fragmentation),
            };
            let (mut at, align) = cell_anchor(column, cell);
            let slot = self.selected.slot(&r.caliber).filter(|_| column == Column::Name);
            if slot.is_some() {
                marker(ui.painter(), Pos2::new(cell.left() + space::XS, cell.center().y), slot);
                at.x += space::L;
            }
            let ink = if column == Column::Caliber { color::TEXT_SECONDARY } else { color::TEXT };
            let font = if column.is_text() { theme::body() } else { theme::mono() };
            ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())).text(at, align, text, font, ink);
        }
    }
}

struct CaliberRow<'a> {
    label: &'a str,
    rounds: Option<usize>,
    slot: Option<usize>,
}

impl CaliberRow<'_> {
    fn show(self, ui: &mut Ui, height: f32, active: bool) -> egui::Response {
        let (row, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, active, self.label));
        ui::row_ground(ui, row, &r, active);
        let y = row.center().y;
        if self.slot.is_some() {
            marker(ui.painter(), Pos2::new(row.left() + space::L, y), self.slot);
        }
        let ink = if self.rounds == Some(0) { color::TEXT_SECONDARY.gamma_multiply(0.6) } else { color::TEXT };
        ui.painter().text(Pos2::new(row.left() + space::XL + space::XS, y), Align2::LEFT_CENTER, self.label, theme::body(), ink);
        if let Some(n) = self.rounds.filter(|n| *n > 0) {
            let at = Pos2::new(row.right() - space::S, y);
            ui.painter().text(at, Align2::RIGHT_CENTER, n.to_string(), theme::mono(), color::TEXT_SECONDARY);
        }
        r
    }
}

fn cell_anchor(column: Column, cell: Rect) -> (Pos2, Align2) {
    if column.is_text() { (cell.left_center(), Align2::LEFT_CENTER) } else { (cell.right_center(), Align2::RIGHT_CENTER) }
}

fn marker(painter: &egui::Painter, p: Pos2, slot: Option<usize>) {
    let ring = Stroke::new(size::FOCUS, color::WINDOW);
    let polygon = |points: &[(f32, f32)], ink: Color32| {
        let points = points.iter().map(|&(x, y)| p + Vec2::new(x, y)).collect();
        painter.add(Shape::convex_polygon(points, ink, ring));
    };
    match slot {
        Some(0) => {
            painter.circle(p, 5.0, data::SERIES[0], ring);
        }
        Some(1) => polygon(&[(0.0, -6.5), (6.5, 0.0), (0.0, 6.5), (-6.5, 0.0)], data::SERIES[1]),
        Some(_) => polygon(&[(0.0, -6.0), (6.0, 4.8), (-6.0, 4.8)], data::SERIES[2]),
        None => {
            painter.circle(p, space::XS, data::NEUTRAL, ring);
        }
    }
}
