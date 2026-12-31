//! Report window: `rublens --report`, opened by the shortcut on an item that
//! is read wrong.
//!
//! The application leaves a draft (picture around the cursor, what was read);
//! this window shows all of it, and sends it only when asked to. The draft is
//! deleted from the disk as soon as it is read.

use crate::ammo_ui::{screen, window_rect};
use crate::i18n::{self, Texts};
use crate::theme::{self, color, size, space};
use crate::ui::{self, Button, Kind, Tone};
use anyhow::{Context, Result, anyhow};
use eframe::egui::{self, Align, Layout, Stroke, StrokeKind, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;
use ts_capture::Frame;
use ts_config::{AppPaths, ConfigStore};
use ts_data::report::{MAX_COMMENT, Report, ReportError};

const LAYOUT: Vec2 = Vec2::new(860.0, 640.0);
/// Share of the height of the game.
const SIZE: f32 = 0.6;
const PICTURE: f32 = 328.0;
const READING: f32 = 64.0;
const COMMENT: f32 = 68.0;
const COMMENT_LINES: usize = 3;

fn folder(paths: &AppPaths) -> PathBuf {
    paths.cache_dir.join("report")
}

/// Leaves a report for the window.
pub fn leave_draft(paths: &AppPaths, report: &Report, png: &[u8]) -> Result<()> {
    let dir = folder(paths);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("picture.png"), png)?;
    std::fs::write(dir.join("report.json"), serde_json::to_vec(report)?)?;
    Ok(())
}

/// Deletes a draft no window took.
pub fn discard_draft(paths: &AppPaths) {
    let dir = folder(paths);
    for file in ["report.json", "picture.png"] {
        let _ = std::fs::remove_file(dir.join(file));
    }
    let _ = std::fs::remove_dir(dir);
}

/// Takes the draft: nothing of it stays on the disk.
fn take_draft(paths: &AppPaths) -> Result<(Report, Vec<u8>)> {
    let dir = folder(paths);
    let read = || -> Result<_> {
        let report = serde_json::from_slice(&std::fs::read(dir.join("report.json"))?)?;
        Ok((report, std::fs::read(dir.join("picture.png"))?))
    };
    let draft = read();
    discard_draft(paths);
    draft
}

fn window_title(texts: &'static Texts) -> String {
    format!("Rublens – {}", texts.get("report.title"))
}

/// Closes a report left open without its application, whatever its language.
pub fn close_open(timeout: Duration) {
    for locale in i18n::available() {
        if let Some(pid) = ts_platform::system::window_process(&window_title(i18n::texts(locale))) {
            ts_platform::system::close_windows_of(pid);
            ts_platform::system::wait_for_process(pid, timeout);
        }
    }
}

pub fn run(paths: AppPaths) -> Result<()> {
    let (report, png) = take_draft(&paths).context("no report to show")?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let settings = store.get();
    let texts = i18n::texts(settings.general.ui_language.resolve(ts_platform::system::user_locale()));
    let title = &window_title(texts);
    let rect = window_rect(LAYOUT, screen(), SIZE);
    let scale = rect.height() as f32 / LAYOUT.y;
    let hide_from_captures = settings.overlay.hide_from_captures;
    let app = ReportApp::new(texts, settings.report.url.clone(), report, png)?;

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_icon(crate::window::window_icon())
            .with_inner_size(LAYOUT)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top(),
        ..Default::default()
    };
    let own = title.clone();
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            if !ts_platform::system::place_own_window(&own, rect, hide_from_captures) {
                tracing::warn!("report: window not placed on the game screen");
            }
            Ok(Box::new(Window { app, scale }))
        }),
    )
    .map_err(|e| anyhow!("report: {e}"))
}

struct Window {
    app: ReportApp,
    /// Physical pixels per layout point.
    scale: f32,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if (ctx.pixels_per_point() - self.scale).abs() > 0.01 {
            ctx.set_pixels_per_point(self.scale);
        }
        if self.app.draw(ui) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

enum State {
    /// Being written; the reason why the last try failed.
    Draft(Option<ReportError>),
    Sending(Receiver<Result<(), ReportError>>),
    Sent,
}

struct ReportApp {
    texts: &'static Texts,
    /// Address of the service; empty: none is set.
    address: String,
    report: Report,
    png: Vec<u8>,
    picture: egui::ColorImage,
    texture: Option<egui::TextureHandle>,
    state: State,
}

impl ReportApp {
    fn new(texts: &'static Texts, address: String, report: Report, png: Vec<u8>) -> Result<ReportApp> {
        let frame = Frame::from_png(&png).context("picture of the report")?;
        let picture = egui::ColorImage::from_rgba_unmultiplied([frame.width as usize, frame.height as usize], &frame.to_rgba());
        Ok(ReportApp { texts, address, report, png, picture, texture: None, state: State::Draft(None) })
    }

    fn t(&self, key: &str) -> &'static str {
        self.texts.get(&format!("report.{key}"))
    }

    fn send(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (report, png, address, ctx) = (self.report.clone(), self.png.clone(), self.address.clone(), ctx.clone());
        let work = move || {
            let sent = report.send(&address, &png, &ts_data::default_user_agent());
            if let Err(e) = &sent {
                tracing::warn!("report not sent: {e:?}");
            }
            let _ = tx.send(sent);
            ctx.request_repaint();
        };
        self.state = match std::thread::Builder::new().name("report".into()).spawn(work) {
            Ok(_) => State::Sending(rx),
            Err(e) => State::Draft(Some(ReportError::Failed(e.to_string()))),
        };
    }

    /// Takes the answer of the service, once there.
    fn follow(&mut self) {
        if let State::Sending(answer) = &self.state {
            self.state = match answer.try_recv() {
                Ok(Ok(())) => State::Sent,
                Ok(Err(e)) => State::Draft(Some(e)),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => State::Draft(Some(ReportError::Failed("stopped".into()))),
            };
        }
    }

    /// `true` when the window must close.
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        self.follow();
        // While it is sent, the player waits to know whether it was.
        let sending = matches!(self.state, State::Sending(_));
        let mut close = !sending && ui.input(|i| i.key_pressed(egui::Key::Escape));
        let full = ui.max_rect();
        let (header, rest) = full.split_top_bottom_at_y(full.top() + size::TOOLBAR);
        let (body, footer) = rest.split_top_bottom_at_y(full.bottom() - size::TOOLBAR);
        for bar in [header, footer] {
            ui.painter().rect_filled(bar, 0.0, color::PANEL);
        }
        for y in [header.bottom(), footer.top()] {
            ui.painter().hline(full.x_range(), y, theme::border());
        }
        ui.painter().rect_stroke(full, 0.0, theme::border(), StrokeKind::Inside);
        let line = Layout::left_to_right(Align::Center);
        let inside = |rect: egui::Rect| egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(space::L, 0.0)));
        ui.scope_builder(inside(header).layout(line), |ui| ui::title(ui, self.t("title")));
        ui.scope_builder(inside(body), |ui| {
            ui.add_space(space::M);
            ui::hint(ui, self.t("hint"));
            self.picture(ui);
            self.facts(ui);
            self.comment(ui);
        });
        ui.scope_builder(inside(footer).layout(Layout::right_to_left(Align::Center)), |ui| close |= self.buttons(ui));
        close
    }

    fn comment(&mut self, ui: &mut egui::Ui) {
        let editable = matches!(self.state, State::Draft(_));
        let field = egui::TextEdit::multiline(&mut self.report.comment)
            .hint_text(self.texts.get("report.comment"))
            .char_limit(MAX_COMMENT)
            .margin(egui::Margin::same(space::S as i8))
            .desired_rows(COMMENT_LINES)
            .desired_width(f32::INFINITY);
        egui::ScrollArea::vertical().id_salt("comment").max_height(COMMENT).show(ui, |ui| ui.add_enabled(editable, field));
    }

    fn picture(&mut self, ui: &mut egui::Ui) {
        let texture =
            self.texture.get_or_insert_with(|| ui.ctx().load_texture("report", self.picture.clone(), egui::TextureOptions::LINEAR));
        let size = texture.resolution_vec2();
        let shown = size * (ui.available_width() / size.x).min(PICTURE / size.y);
        let area = ui.add(egui::Image::new((texture.id(), shown)));
        ui.painter().rect_stroke(area.rect, 0.0, theme::border(), StrokeKind::Outside);
        // The cursor is not in a capture.
        let [x, y] = self.report.cursor.map(|v| v as f32);
        let at = area.rect.min + Vec2::new(x, y) * (shown.x / size.x);
        ui.painter().circle_stroke(at, space::S, Stroke::new(size::MARK, color::ACCENT));
    }

    /// The rest of what is sent, in full.
    fn facts(&self, ui: &mut egui::Ui) {
        let r = &self.report;
        let size = |[w, h]: [u32; 2]| format!("{w}×{h}");
        let line = format!(
            "Rublens {}  ·  {} {}  ·  {} {}  ·  {} / {}  ·  {}",
            r.version,
            self.t("screen"),
            size(r.screen),
            self.t("game"),
            size(r.game),
            r.game_language,
            r.interface_language,
            r.game_mode,
        );
        ui::caption(ui, &line);
        egui::ScrollArea::vertical().max_height(READING).auto_shrink([false, true]).show(ui, |ui| {
            ui.label(egui::RichText::new(&r.reading).font(theme::mono()).color(color::TEXT));
        });
    }

    fn buttons(&mut self, ui: &mut egui::Ui) -> bool {
        let left = Layout::left_to_right(Align::Center);
        let failed = match &self.state {
            State::Sent => {
                let close = ui::button(ui, self.t("close")).clicked();
                ui.with_layout(left, |ui| ui::status(ui, Tone::Success, self.t("sent")));
                return close;
            }
            State::Sending(_) => {
                ui.with_layout(left, |ui| {
                    ui.add(egui::Spinner::new().size(size::ICON).color(color::TEXT_SECONDARY));
                    ui::hint(ui, self.t("sending"));
                });
                return false;
            }
            State::Draft(failed) => failed,
        };
        let problem = match failed {
            _ if self.address.is_empty() => Some("no_address"),
            Some(ReportError::Limited) => Some("limited"),
            Some(ReportError::Failed(_)) => Some("failed"),
            None => None,
        };
        let send = ui.add_enabled(!self.address.is_empty(), Button::new(self.t("send")).kind(Kind::Primary)).clicked();
        let close = ui::button(ui, self.t("cancel")).clicked();
        if let Some(key) = problem {
            ui.with_layout(left, |ui| ui::status(ui, Tone::Error, self.texts.get(&format!("report.{key}"))));
        }
        if send {
            let ctx = ui.ctx().clone();
            self.send(&ctx);
        }
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_core::Locale;

    fn draft() -> (Report, Vec<u8>) {
        let (w, h) = (1300_u32, 600_u32);
        let bgra = (0..w * h).flat_map(|i| [40, 50, if i % w / 84 % 2 == 0 { 45 } else { 70 }, 255]).collect();
        let frame = Frame { width: w, height: h, origin: ts_platform::Point::new(0, 0), bgra };
        let report = Report {
            version: "0.17.0".into(),
            game_language: "en".into(),
            interface_language: "fr".into(),
            game_mode: "regular".into(),
            screen: [3840, 2160],
            game: [2560, 1440],
            cursor: [500, 300],
            reading: "read: Cell \"FMJ\"\nmatched: .45 ACP Match FMJ ammo pack (50 pcs) (62 %)".into(),
            comment: String::new(),
        };
        (report, frame.to_png().unwrap())
    }

    fn app(address: &str, locale: Locale) -> ReportApp {
        let (report, png) = draft();
        ReportApp::new(i18n::texts(locale), address.into(), report, png).unwrap()
    }

    #[test]
    fn the_draft_leaves_the_disk_once_read() {
        let root = std::env::temp_dir().join(format!("rublens-report-{}", std::process::id()));
        let paths = AppPaths::under(&root, true);
        let (report, png) = draft();
        leave_draft(&paths, &report, &png).unwrap();
        assert_eq!(take_draft(&paths).unwrap(), (report, png));
        assert!(!folder(&paths).exists());
        assert!(take_draft(&paths).is_err(), "nothing to show");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failure_keeps_the_draft() {
        let mut app = app("https://reports.test", Locale::En);
        let (tx, rx) = channel();
        app.state = State::Sending(rx);
        app.follow();
        assert!(matches!(app.state, State::Sending(_)));
        tx.send(Err(ReportError::Limited)).unwrap();
        app.follow();
        assert!(matches!(app.state, State::Draft(Some(ReportError::Limited))));
    }

    /// Off screen render for review: `RUBLENS_SHOTS=<dir> cargo test -p rublens
    /// report_shots -- --ignored`.
    #[test]
    #[ignore = "writes images"]
    fn report_shots() {
        let dir = PathBuf::from(std::env::var_os("RUBLENS_SHOTS").expect("RUBLENS_SHOTS"));
        for (name, address, state) in [
            ("report", "https://reports.test", State::Draft(None)),
            ("report_failed", "https://reports.test", State::Draft(Some(ReportError::Failed(String::new())))),
            ("report_no_address", "", State::Draft(None)),
            ("report_sent", "https://reports.test", State::Sent),
        ] {
            let mut app = app(address, Locale::Fr);
            if name == "report_failed" {
                app.report.comment = "ligne\n".repeat(30);
                app.report.reading = "read: line\n".repeat(8);
            }
            app.state = state;
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let canvas = crate::snapshot::Snapshot::new(ctx).render((LAYOUT.x as u32 * 2, LAYOUT.y as u32 * 2), 2.0, color::WINDOW, |ui| {
                app.draw(ui);
            });
            let origin = ts_platform::Point::new(0, 0);
            Frame { width: canvas.width, height: canvas.height, origin, bgra: canvas.to_bgra() }
                .save_png(&dir.join(format!("{name}.png")))
                .unwrap();
        }
    }
}
