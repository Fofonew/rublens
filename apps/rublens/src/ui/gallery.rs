use super::*;

pub struct Gallery {
    on: bool,
    off: bool,
    text: String,
    count: u32,
    seconds: f64,
    choice: usize,
    dialog: bool,
    toast: bool,
}

fn forced_id() -> egui::Id {
    egui::Id::unique("forced look")
}

pub fn forced(ui: &Ui) -> Option<Look> {
    ui.data(|d| d.get_temp(forced_id()))
}

const LOOKS: [(&str, Look); 4] = [
    ("Normal", Look { hovered: false, pressed: false, focused: false }),
    ("Hovered", Look { hovered: true, pressed: false, focused: false }),
    ("Pressed", Look { hovered: true, pressed: true, focused: false }),
    ("Focused", Look { hovered: false, pressed: false, focused: true }),
];

impl Default for Gallery {
    fn default() -> Self {
        Gallery { on: true, off: false, text: String::new(), count: 40, seconds: 4.0, choice: 1, dialog: false, toast: false }
    }
}

impl Gallery {
    pub fn draw(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(color::WINDOW).inner_margin(space::XL)).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                self.states(ui);
                section(ui, "Values");
                self.values(ui);
                section(ui, "Lists");
                self.lists(ui);
                section(ui, "Messages");
                self.messages(ui);
                section(ui, "Icons");
                ui.horizontal(|ui| {
                    for icon in Icon::ALL {
                        icon_button(ui, icon, &format!("{icon:?}"));
                    }
                });
                follow_focus(ui, "gallery");
            });
        });
        if self.dialog {
            let (done, away) = dialog(ui.ctx(), "gallery-dialog", "Reset the settings?", |ui| {
                hint(ui, "Tokens, levels and quests are kept.");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(Button::new("Reset").kind(Kind::Primary)).clicked() | button(ui, "Cancel").clicked()
                })
                .inner
            });
            self.dialog = !(done || away);
        }
        if self.toast {
            toast(ui.ctx(), Tone::Success, "Saved and applied");
        }
    }

    fn states(&mut self, ui: &mut Ui) {
        section(ui, "States");
        let mut sample = |ui: &mut Ui, name: &str| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(space::XL * 3.0, size::ROW), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(space::XL * 3.0);
                    caption(ui, name);
                });
                ui.add(Button::new("Main").kind(Kind::Primary));
                button(ui, "Secondary");
                ui.add(Button::new("Quiet").kind(Kind::Quiet));
                icon_button(ui, Icon::Close, "Close");
                help_mark(ui);
                ui.allocate_ui(Vec2::new(size::CONTROL * 3.0, size::CONTROL), |ui| {
                    switch(ui, &mut self.on, "On");
                    switch(ui, &mut self.off, "");
                    checkbox(ui, &mut self.on, "");
                    checkbox(ui, &mut self.off, "");
                });
                ui.add(Slider::new(&mut self.count, 0..=100, " px"));
                segmented(ui, &mut self.choice, &[(0, "One"), (1, "Two")]);
            });
        };
        for (name, look) in LOOKS {
            ui.push_id(name, |ui| {
                ui.data_mut(|d| d.insert_temp(forced_id(), look));
                sample(ui, name);
                ui.data_mut(|d| d.remove::<Look>(forced_id()));
            });
        }
        ui.push_id("Disabled", |ui| ui.add_enabled_ui(false, |ui| sample(ui, "Disabled")));
    }

    fn values(&mut self, ui: &mut Ui) {
        setting(ui, "Text", Some("Explanation of the setting"), |ui| ui.add(field(&mut self.text).hint_text("Empty")));
        setting(ui, "Choice", None, |ui| choices(ui, "choice", &mut self.choice, &[(0, "First"), (1, "Second"), (2, "Third")]));
        setting(ui, "Number", None, |ui| ui.add(number(&mut self.count, 0..=100, " ₽")));
        setting(ui, "Duration", None, |ui| ui.add(Slider::new(&mut self.seconds, 0.5..=20.0, " s").decimal(0.1, true)));
        setting(ui, "Automatic value", None, |ui| {
            segments(ui, &[Segment::new("automatic", true).automatic(120.0), Segment::new("1", false), Segment::new("2", false)])
        });
        setting(ui, "Shortcut", None, |ui| {
            keycap(ui, "Ctrl");
            keycap(ui, "K");
        });
    }

    fn lists(&mut self, ui: &mut Ui) {
        tabs(ui, &mut self.choice, &[(0, "Layers"), (1, "Quests"), (2, "Squad")]);
        ui.scope(|ui| {
            ui.set_max_width(size::FIELD);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (text, icon)) in
                [("Character", Icon::Person), ("Scan", Icon::Target), ("Shortcuts", Icon::Keyboard)].into_iter().enumerate()
            {
                if ui.add(Row::new(text, i == self.choice).icon(icon).value("12")).clicked() {
                    self.choice = i;
                }
            }
        });
    }

    fn messages(&mut self, ui: &mut Ui) {
        for tone in [Tone::Neutral, Tone::Success, Tone::Info, Tone::Warning, Tone::Error] {
            status(ui, tone, &format!("{tone:?}"));
        }
        notice(ui, Tone::Warning, "A level is missing.", Some("Set it"));
        placeholder(ui, Tone::Error, "The items could not be read.", Some("Try again"));
        ui.horizontal(|ui| {
            self.dialog |= button(ui, "Dialog").clicked();
            self.toast ^= button(ui, "Notification").clicked();
        });
    }
}

struct Window(Gallery);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.0.draw(ui);
    }
}

pub fn run() -> anyhow::Result<()> {
    let options = eframe::NativeOptions { renderer: eframe::Renderer::Glow, ..Default::default() };
    eframe::run_native(
        "Rublens gallery",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Window(Gallery::default())))
        }),
    )
    .map_err(|e| anyhow::anyhow!("gallery: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, RawInput};

    fn press(key: Key) -> Vec<Event> {
        vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
    }

    fn frame(ctx: &egui::Context, events: Vec<Event>, ui: impl FnMut(&mut Ui)) -> egui::FullOutput {
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)));
        let mut out = ctx.run_ui(RawInput { screen_rect, focused: true, events, ..Default::default() }, ui);
        out.textures_delta.clear();
        out
    }

    #[test]
    #[ignore = "writes images for a manual review"]
    fn gallery_shots() {
        let dir = std::path::PathBuf::from(std::env::var("RUBLENS_SHOTS").expect("RUBLENS_SHOTS"));
        for (name, scale, dialog) in [("100", 1.0, false), ("150", 1.5, false), ("200", 2.0, false), ("dialog", 2.0, true)] {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut gallery = Gallery { dialog, toast: dialog, ..Default::default() };
            let size = (Vec2::new(1080.0, 1240.0) * scale).round();
            let canvas =
                crate::snapshot::Snapshot::new(ctx).render((size.x as u32, size.y as u32), scale, color::WINDOW, |ui| gallery.draw(ui));
            let origin = ts_platform::Point::new(0, 0);
            let image = ts_capture::Frame { width: canvas.width, height: canvas.height, origin, bgra: canvas.to_bgra() };
            image.save_png(&dir.join(format!("gallery-{name}.png"))).unwrap();
        }
    }

    #[test]
    fn everything_works_from_the_keyboard() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let (mut on, mut level, mut pick) = (false, 5u32, 0usize);
        let mut run = |events| {
            frame(&ctx, events, |ui| {
                switch(ui, &mut on, "Switch");
                ui.add(Slider::new(&mut level, 0..=10, ""));
                choices(ui, "pick", &mut pick, &[(0, "First"), (1, "Second"), (2, "Third")]);
            });
            (on, level, pick)
        };
        run(vec![]);
        run(press(Key::Tab));
        run(vec![]);
        assert_eq!(run(press(Key::Space)), (true, 5, 0));
        run(press(Key::Tab));
        run(vec![]);
        run(press(Key::ArrowRight));
        assert_eq!(run(press(Key::ArrowRight)), (true, 7, 0), "the arrows set the slider and keep it focused");
        for key in [Key::Tab, Key::Tab] {
            run(press(key));
            run(vec![]);
        }
        run(press(Key::Enter));
        for _ in 0..3 {
            run(vec![]);
        }
        run(press(Key::ArrowDown));
        run(vec![]);
        run(press(Key::ArrowDown));
        run(vec![]);
        run(press(Key::Enter));
        assert_eq!(run(vec![]).2, 1, "a list is opened and chosen from without the mouse");
        run(vec![]);
        run(press(Key::Enter));
        for _ in 0..3 {
            run(vec![]);
        }
        assert!(egui::Popup::is_any_open(&ctx), "the focus went back to the list");
    }

    #[test]
    fn an_arrow_keeps_a_value_typed_beyond_the_rail() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut value = 500u32;
        for events in [vec![], press(Key::Tab), vec![], press(Key::ArrowLeft)] {
            frame(&ctx, events, |ui| drop(ui.add(Slider::new(&mut value, 0..=100, " %").typed_up_to(1000))));
        }
        assert_eq!(value, 499);
    }

    #[test]
    fn going_back_with_the_keyboard_scrolls_too() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let run = |events| {
            let mut seen = false;
            frame(&ctx, events, |ui| {
                for id in ["left", "right"] {
                    egui::ScrollArea::vertical().id_salt(id).max_height(200.0).show(ui, |ui| {
                        for i in 0..if id == "left" { 1 } else { 40 } {
                            let r = button(ui, &format!("{id} {i}"));
                            seen |= r.has_focus() && ui.clip_rect().contains_rect(r.rect);
                        }
                        follow_focus(ui, id);
                    });
                }
            });
            seen
        };
        let mut back = press(Key::Tab);
        if let Event::Key { modifiers, .. } = &mut back[0] {
            *modifiers = Modifiers::SHIFT;
        }
        run(vec![]);
        for step in 0..65 {
            run(if step < 35 { press(Key::Tab) } else { back.clone() });
            assert!((0..40).fold(None, |_, _| Some(run(vec![]))).unwrap(), "step {step}");
        }
    }

    #[test]
    fn a_window_at_rest_is_not_redrawn() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut gallery = Gallery::default();
        let mut delay = std::time::Duration::ZERO;
        for _ in 0..10 {
            let out = frame(&ctx, vec![], |ui| gallery.draw(ui));
            delay = out.viewport_output.values().map(|v| v.repaint_delay).min().unwrap();
        }
        assert!(delay > std::time::Duration::from_secs(1), "{delay:?}");
    }
}
