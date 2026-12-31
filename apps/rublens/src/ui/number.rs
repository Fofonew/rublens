use super::{Look, focus_ring};
use crate::theme::{color, size};
use eframe::egui::{
    self, DragValue, EventFilter, Key, Pos2, Rect, Response, Sense, StrokeKind, Ui, Vec2, Widget, WidgetInfo, emath::Numeric,
};
use std::ops::RangeInclusive;

pub fn number<'a, N: Numeric>(value: &'a mut N, range: RangeInclusive<N>, suffix: &'a str) -> DragValue<'a> {
    DragValue::new(value).range(range).suffix(suffix).min_size(Vec2::new(size::NUMBER, size::CONTROL))
}

pub struct Slider<'a, N: Numeric> {
    value: &'a mut N,
    range: RangeInclusive<N>,
    typed_up_to: N,
    suffix: &'a str,
    step: f64,
    comma: Option<bool>,
}

impl<'a, N: Numeric> Slider<'a, N> {
    pub fn new(value: &'a mut N, range: RangeInclusive<N>, suffix: &'a str) -> Self {
        let typed_up_to = *range.end();
        Slider { value, range, typed_up_to, suffix, step: 1.0, comma: None }
    }

    pub fn typed_up_to(self, typed_up_to: N) -> Self {
        Slider { typed_up_to, ..self }
    }

    pub fn decimal(self, step: f64, comma: bool) -> Self {
        Slider { step, comma: Some(comma), ..self }
    }
}

impl<N: Numeric> Widget for Slider<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        ui.horizontal(|ui| self.show(ui)).inner
    }
}

impl<N: Numeric> Slider<'_, N> {
    fn show(self, ui: &mut Ui) -> Response {
        let (low, high) = (self.range.start().to_f64(), self.range.end().to_f64());
        let before = self.value.to_f64();
        let (rect, mut r) = ui.allocate_exact_size(Vec2::new(size::SLIDER, size::CONTROL), Sense::click_and_drag());
        let span = (rect.left() + size::HANDLE / 2.0)..=(rect.right() - size::HANDLE / 2.0);
        let mut value = before;
        if let Some(at) = r.interact_pointer_pos() {
            value = egui::remap_clamp(f64::from(at.x), f64::from(*span.start())..=f64::from(*span.end()), low..=high);
        }
        if r.has_focus() {
            let filter = EventFilter { horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
            let presses = |key| ui.input(|i| i.num_presses(key)) as f64;
            let moved = presses(Key::ArrowRight) - presses(Key::ArrowLeft);
            if moved != 0.0 {
                value = (before + moved * self.step).clamp(low, high.max(self.typed_up_to.to_f64()));
            }
        }
        if value != before {
            *self.value = N::from_f64((value / self.step).round() * self.step);
        }
        let look = Look::of(ui, &r);
        let setting = look.pressed || look.focused || r.dragged();
        let now = self.value.to_f64();
        r.widget_info(|| WidgetInfo::slider(ui.is_enabled(), now, ""));
        let y = rect.center().y;
        let x = egui::remap_clamp(now as f32, low as f32..=high as f32, span);
        let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), size::RAIL));
        let ink = if setting { color::ACCENT } else { color::TEXT_SECONDARY };
        let p = ui.painter();
        p.rect_filled(rail, size::RAIL / 2.0, color::RAISED.blend(color::PRESSED));
        p.rect_filled(Rect::from_min_max(rail.min, Pos2::new(x, rail.bottom())), size::RAIL / 2.0, ink);
        let handle = Rect::from_center_size(Pos2::new(x, y), Vec2::splat(size::HANDLE));
        let fill = if setting {
            color::ACCENT
        } else if look.hovered {
            color::TEXT
        } else {
            color::TEXT_SECONDARY
        };
        p.rect(handle, size::HANDLE / 2.0, fill, egui::Stroke::new(size::MARK, color::WINDOW), StrokeKind::Outside);
        focus_ring(ui, handle.expand(size::MARK), size::HANDLE / 2.0 + size::MARK, look);

        let mut typed = number(self.value, *self.range.start()..=self.typed_up_to, self.suffix);
        if let Some(comma) = self.comma {
            typed = typed
                .speed(self.step)
                .custom_formatter(move |v, _| {
                    let text = format!("{v:.1}");
                    if comma { text.replace('.', ",") } else { text }
                })
                .custom_parser(|text| text.trim().trim_end_matches('s').trim().replace(',', ".").parse().ok());
        }
        let typed = ui.add(typed);
        if self.value.to_f64() != before {
            r.mark_changed();
        }
        r.union(typed)
    }
}
