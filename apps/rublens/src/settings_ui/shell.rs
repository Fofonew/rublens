use super::{NARROW, PREVIEW_WIDTH, SettingsApp, Tab, to_side};
use crate::labels;
use crate::theme::{self, color, radius, size, space};
use crate::ui::{self, Icon, Row, Tone};
use eframe::egui::{self, Align, Layout, Margin, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::time::Duration;
use ts_config::DisplayMode;
use ts_core::GameMode;
use ts_overlay::external;
use ts_platform::Rect;

const NAVIGATION: f32 = 200.0;
const MESSAGE_TIME: Duration = Duration::from_secs(6);

const GROUPS: [(&str, &[Tab]); 3] = [
    ("group_player", &[Tab::Character]),
    ("group_game", &[Tab::Scan, Tab::Display, Tab::Content, Tab::Stash, Tab::Ammo, Tab::Map]),
    ("group_application", &[Tab::Shortcuts, Tab::General]),
];

fn icon(tab: Tab) -> Icon {
    match tab {
        Tab::Character => Icon::Person,
        Tab::Scan => Icon::Target,
        Tab::Display => Icon::Card,
        Tab::Content => Icon::List,
        Tab::Stash => Icon::Stash,
        Tab::Ammo => Icon::Round,
        Tab::Map => Icon::Map,
        Tab::Shortcuts => Icon::Keyboard,
        Tab::General => Icon::Sliders,
    }
}

impl SettingsApp {
    pub(super) fn draw(&mut self, ui: &mut Ui) {
        self.update(ui);
        let mode = self.edit.general.game_mode;
        self.toolbar(ui);
        self.status_bar(ui);
        self.navigation(ui);
        if self.tab.has_preview() {
            self.preview_side(ui);
        }
        self.content(ui);
        if mode != self.edit.general.game_mode {
            self.read_trackers();
        }
        self.autosave(ui.ctx());
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let frame = ui::panel(Margin::symmetric(space::L as i8, 0));
        egui::Panel::top("toolbar").exact_size(size::TOOLBAR).frame(frame).show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(RichText::new("Rublens").font(theme::title()).color(color::TEXT));
                ui.add_space(space::XL);
                self.mode_bar(ui);
            });
        });
    }

    fn mode_bar(&mut self, ui: &mut Ui) {
        let l = labels::for_locale(self.ui_locale());
        ui::hint(ui, self.t("active_mode"));
        let modes = GameMode::ALL.map(|m| (m, l.game_mode(m)));
        ui::segmented(ui, &mut self.edit.general.game_mode, &modes);
        ui.add_space(space::S);
        let label = self.t("follow_the_mode_picked_in_the_game");
        ui::switch(ui, &mut self.edit.general.follow_game_mode, label);
        ui::help(ui, self.t("read_from_the_game_logs_like"));
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let frame = ui::panel(Margin::symmetric(space::L as i8, 0));
        egui::Panel::bottom("status").exact_size(size::CONTROL).frame(frame).show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (key, action) in [(self.t("key_space"), self.t("key_activate")), ("Tab", self.t("key_next"))] {
                    ui::caption(ui, action);
                    ui::keycap(ui, key);
                    ui.add_space(space::S);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| match &self.status {
                    Some((tone, text, at)) if at.elapsed() < MESSAGE_TIME => drop(ui::status(ui, *tone, text)),
                    _ => drop(ui::status(ui, Tone::Neutral, self.t("changes_are_saved_and_applied"))),
                });
            });
        });
    }

    fn navigation(&mut self, ui: &mut Ui) {
        let frame = ui::panel(Margin::same(space::S as i8));
        egui::Panel::left("pages").resizable(false).exact_size(NAVIGATION).frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("pages_scroll").show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (group, tabs)) in GROUPS.into_iter().enumerate() {
                    if i > 0 {
                        ui.add_space(space::L);
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(space::M);
                        ui::caption(ui, self.t(group));
                    });
                    for &tab in tabs {
                        let row = Row::new(self.t(tab.name()), self.tab == tab).icon(icon(tab)).role(Role::Tab);
                        if ui.add(row).clicked() && self.tab != tab {
                            self.open(tab);
                        }
                    }
                }
                ui::follow_focus(ui, "pages");
            });
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        let tab = self.tab;
        let frame = egui::Frame::new().fill(color::WINDOW).inner_margin(Margin::symmetric(space::XL as i8, 0));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("settings_scroll", tab)).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(size::CONTENT));
                ui.add_space(space::L);
                if tab != Tab::Character && !self.resolved().advice_available() && !self.waits_for_tracker() {
                    self.level_notice(ui);
                    ui.add_space(space::S);
                }
                ui.vertical(|ui| match tab {
                    Tab::Character => self.tab_character(ui),
                    Tab::Scan => self.tab_scan(ui),
                    Tab::Display => self.tab_display(ui),
                    Tab::Content => self.tab_content(ui),
                    Tab::Stash => self.tab_stash(ui),
                    Tab::Ammo => self.tab_ammo(ui),
                    Tab::Map => self.tab_map(ui),
                    Tab::Shortcuts => self.tab_shortcuts(ui),
                    Tab::General => self.tab_general(ui),
                });
                ui.add_space(space::XL);
                ui::follow_focus(ui, "preview");
            });
        });
    }

    fn level_notice(&mut self, ui: &mut Ui) {
        if ui::notice(ui, Tone::Warning, self.t("flea_or_trader_advice_is_off_set"), Some(self.t("set_it"))) {
            self.open(Tab::Character);
            self.focus_ic = true;
        }
    }

    fn preview_side(&mut self, ui: &mut Ui) {
        let narrow = ui.available_width() < NARROW;
        let most = if narrow { *PREVIEW_WIDTH.start() + space::XL } else { *PREVIEW_WIDTH.end() };
        let shown = egui::Panel::right(if narrow { "preview_narrow" } else { "preview" })
            .resizable(true)
            .default_size(self.preview_width)
            .size_range(*PREVIEW_WIDTH.start()..=most)
            .frame(ui::panel(Margin::symmetric(space::L as i8, 0)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("preview_scroll").auto_shrink(false).show(ui, |ui| {
                    ui.add_space(space::L);
                    self.preview_panel(ui);
                    ui::follow_focus(ui, "content");
                });
            });
        if !narrow {
            self.preview_width = shown.response.rect.width();
        }
    }

    fn preview_panel(&mut self, ui: &mut Ui) {
        ui::title(ui, self.t("preview"));
        let ppp = ui.ctx().pixels_per_point();
        let room = ui.available_width() - 2.0 * space::M;
        let shrunk = self.preview.as_ref().map(|(_, (w, _))| room * ppp / *w as f32).filter(|k| *k < 0.995);
        match shrunk {
            Some(k) => ui::hint(ui, &self.t("preview_shrunk").replace("{}", &format!("{:.0}", k * 100.0))),
            None => ui::hint(ui, self.t("actual_size_on_your_game_screen")),
        };
        if let Some((texture, (w, h))) = &self.preview {
            let size = Vec2::new(*w as f32, *h as f32) / ppp * shrunk.unwrap_or(1.0);
            let frame = egui::Frame::new().fill(color::WINDOW).stroke(theme::border()).corner_radius(radius::PANEL);
            frame.inner_margin(Margin::same(space::M as i8)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.image((texture.id(), size));
            });
        }
        if ui::button(ui, self.t("test_in_game_5_s")).clicked() {
            if self.edit != self.saved {
                self.save_now();
            }
            if self.notify && ts_overlay::notify_running(external::PREVIEW) {
                self.say(Tone::Success, self.t("preview_shown_on_the_game_screen"));
            } else {
                self.say(Tone::Warning, self.t("rublens_is_not_running"));
            }
        }
        if self.tab == Tab::Display {
            ui::section(ui, self.t("position_on_screen"));
            self.placement_map(ui);
        }
    }

    fn placement_map(&mut self, ui: &mut Ui) {
        let (gw, gh) = self.game_size;
        let width = ui.available_width();
        let k = width / gw as f32;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, gh as f32 * k), Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect(rect, radius::CONTROL, color::WINDOW, theme::border(), StrokeKind::Inside);
        let to_ui = |r: Rect| {
            egui::Rect::from_min_max(
                rect.min + Vec2::new(r.left as f32 * k, r.top as f32 * k),
                rect.min + Vec2::new(r.right as f32 * k, r.bottom as f32 * k),
            )
        };
        let screen = Rect::new(0, 0, gw as i32, gh as i32);
        let card = self.preview.as_ref().map_or((300, 160), |(_, s)| *s);
        let accent = Stroke::new(size::BORDER, color::ACCENT);
        let moving = |r: Rect| {
            painter.rect(to_ui(r), size::MARK, color::SELECTION, accent, StrokeKind::Inside);
        };
        let still = |r: Rect| {
            painter.rect(to_ui(r), size::MARK, color::RAISED, theme::border(), StrokeKind::Inside);
        };
        let name = |at, align, text| {
            painter.text(at, align, text, theme::small(), color::TEXT_SECONDARY);
        };
        let o = &self.edit.overlay;
        match o.display {
            DisplayMode::Card => {
                let s = self.game_scale;
                let gap = (o.gap_px as f32 * s) as i32;
                let item = Rect::from_xywh((gw as f32 * 0.55) as i32, (gh as f32 * 0.55) as i32, (126.0 * s) as u32, (63.0 * s) as u32);
                let p = ts_overlay::place(card, item, screen, gap, to_side(o.tooltip_side));
                still(item);
                moving(Rect::from_xywh(p.x, p.y, card.0, card.1));
                let bar = Rect::from_xywh((gw as f32 * 0.08) as i32, (gh as f32 * 0.2) as i32, (560.0 * s) as u32, (21.0 * s) as u32);
                let window = Rect::new(bar.left, bar.top, bar.right, bar.top + (420.0 * s) as i32);
                let p = ts_overlay::place(card, bar, screen, gap, to_side(o.inspect_side));
                still(window);
                still(bar);
                moving(Rect::from_xywh(p.x, p.y, card.0, card.1));
                name(to_ui(window).center(), egui::Align2::CENTER_CENTER, self.t("inspect"));
                name(to_ui(item).center_bottom() + Vec2::new(0.0, space::S), egui::Align2::CENTER_TOP, self.t("item"));
            }
            DisplayMode::Panel => {
                let p = ts_overlay::panel_position(card, screen, o.panel.x, o.panel.y);
                let mut panel = Rect::from_xywh(p.x, p.y, card.0, card.1);
                if response.dragged() {
                    let d = response.drag_delta() / k;
                    panel = Rect::new(panel.left + d.x as i32, panel.top + d.y as i32, panel.right + d.x as i32, panel.bottom + d.y as i32);
                    let (x, y) = ts_overlay::panel_fractions(panel, screen);
                    self.edit.overlay.panel.x = x;
                    self.edit.overlay.panel.y = y;
                }
                moving(panel);
                let shown = to_ui(panel);
                let x = if shown.center().x > rect.center().x { Align::Max } else { Align::Min };
                let (y, gap) = if shown.center().y > rect.center().y { (Align::Max, -space::XS) } else { (Align::Min, space::XS) };
                let side = egui::Align2([x, y]);
                let below = egui::Align2([x, if y == Align::Min { Align::Max } else { Align::Min }]);
                name(below.pos_in_rect(&shown) + Vec2::new(0.0, gap), side, self.t("panel_2"));
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
                }
            }
        }
    }
}
