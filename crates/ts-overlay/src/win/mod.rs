//! Windows windows: the card (layered, click-through, never active), the
//! fixed panel (layered, never active, movable with the mouse when unlocked)
//! and a hidden window that holds the notification icon. They all live on a
//! dedicated thread with its own message loop; the other threads talk to it
//! through a channel, woken up by `PostMessage`.

mod render;
mod tray;

use crate::{
    Card, OverlayError, OverlayEvent, PanelRequest, ShowRequest, Style, Tag, TrayMenu, panel_fractions, panel_position, place, tags_area,
};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use render::Renderer;
use std::cell::{Cell, RefCell};
use std::thread::JoinHandle;
use std::time::Duration;
use tray::Tray;
use ts_platform::{Point, Rect};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HTCAPTION, HTTRANSPARENT, HWND_TOPMOST, IDC_SIZEALL, KillTimer,
    LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetCursor, SetTimer, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_APP, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

/// Wakes the thread up: commands are waiting in the channel.
const WM_WAKE: u32 = WM_APP + 1;
/// Notification icon messages.
pub(crate) const WM_TRAY: u32 = WM_APP + 2;
/// Message from another instance (settings window): `wparam` = code.
const WM_EXTERNAL: u32 = WM_APP + 3;
const TIMER_HIDE: usize = 1;
const TIMER_WATCH: usize = 2;
const TIMER_PANEL_REVERT: usize = 3;
/// Animation of the loading bar (about 60 frames per second).
const TIMER_PROGRESS: usize = 4;
const PROGRESS_FRAME_MS: u32 = 16;
/// Cursor watch interval while a card is shown.
const WATCH_MS: u32 = 50;
const HOST_CLASS: windows::core::PCWSTR = w!("RublensHost");

enum Command {
    Show(Box<Card>, ShowRequest),
    Hide,
    SetStyle(Style),
    SetTray(TrayMenu),
    Panel(Box<Card>, PanelRequest, Option<Duration>),
    PanelHide,
    /// Loading bar on the item at this rectangle, at this UI scale.
    Progress(Rect, f32),
    ProgressHide,
    /// Labels on the items, at this UI scale (none: hidden).
    Tags(Vec<Tag>, f32),
    /// Keeps the overlay out of screen captures (ours included).
    ExcludeFromCapture(bool),
    Quit,
}

/// Notifies the running instance (see [`crate::external`]). `false` if none
/// is running.
pub fn notify_running(code: u32) -> bool {
    unsafe {
        match FindWindowW(HOST_CLASS, None) {
            Ok(hwnd) if !hwnd.is_invalid() => PostMessageW(Some(hwnd), WM_EXTERNAL, WPARAM(code as usize), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}

/// Process of the running application, if there is one.
pub fn running_pid() -> Option<u32> {
    unsafe {
        let hwnd = FindWindowW(HOST_CLASS, None).ok().filter(|h| !h.is_invalid())?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Application icon, `size` × `size`, RGBA with straight alpha: the drawing of
/// the notification icon, for the windows and the `.ico` file.
pub fn app_icon(size: u32, style: &Style) -> Result<Vec<u8>, OverlayError> {
    let mut pixels =
        Renderer::new().and_then(|mut r| tray::icon_pixels(&mut r, style, size)).map_err(|e| OverlayError::System(e.to_string()))?;
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Ok(pixels)
}

/// Display thread. Closing it (drop) removes the icon and destroys the windows.
pub struct Overlay {
    tx: Sender<Command>,
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl Overlay {
    /// Starts the display thread. `tray`: menu of the notification icon (no
    /// icon if `None`).
    pub fn start(style: Style, tray: Option<TrayMenu>) -> Result<(Overlay, Receiver<OverlayEvent>), OverlayError> {
        let (tx, rx) = unbounded::<Command>();
        let (event_tx, event_rx) = unbounded();
        let (ready_tx, ready_rx) = bounded::<Result<isize, String>>(1);
        let thread = std::thread::Builder::new()
            .name("ts-overlay".into())
            .spawn(move || run(style, tray, rx, event_tx, ready_tx))
            .map_err(|_| OverlayError::Thread)?;
        let hwnd = ready_rx.recv().map_err(|_| OverlayError::Thread)?.map_err(OverlayError::System)?;
        Ok((Overlay { tx, hwnd, thread: Some(thread) }, event_rx))
    }

    /// Shows (or replaces) the card.
    pub fn show(&self, card: Card, request: ShowRequest) {
        self.send(Command::Show(Box::new(card), request));
    }

    pub fn hide(&self) {
        self.send(Command::Hide);
    }

    pub fn set_style(&self, style: Style) {
        self.send(Command::SetStyle(style));
    }

    pub fn set_tray(&self, menu: TrayMenu) {
        self.send(Command::SetTray(menu));
    }

    /// Shows `card` in the fixed panel; it stays there until the next call.
    pub fn panel(&self, card: Card, request: PanelRequest) {
        self.send(Command::Panel(Box::new(card), request, None));
    }

    /// Shows `card` in the panel for `duration`, then goes back to the
    /// previous content (error messages, notifications).
    pub fn panel_flash(&self, card: Card, request: PanelRequest, duration: Duration) {
        self.send(Command::Panel(Box::new(card), request, Some(duration)));
    }

    pub fn panel_hide(&self) {
        self.send(Command::PanelHide);
    }

    /// Shows a thin loading bar along the bottom of the item at `cell` until
    /// a card replaces it or [`Overlay::progress_hide`] is called. Showing it
    /// again for the same item does not restart the animation.
    pub fn progress(&self, cell: Rect, scale: f32) {
        self.send(Command::Progress(cell, scale));
    }

    pub fn progress_hide(&self) {
        self.send(Command::ProgressHide);
    }

    /// Shows a price label on each item, in place of the previous ones, until
    /// the next call. An empty list hides them. The cards stay above.
    pub fn tags(&self, tags: Vec<Tag>, scale: f32) {
        self.send(Command::Tags(tags, scale));
    }

    /// Hides the card, panel, labels and loading bar from screen captures, so that a
    /// read never sees our own card over the game's text. They stay visible
    /// on screen. Screenshots and streams no longer show them either.
    pub fn exclude_from_capture(&self, on: bool) {
        self.send(Command::ExcludeFromCapture(on));
    }

    fn send(&self, cmd: Command) {
        if self.tx.send(cmd).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.send(Command::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Draws a card off screen and returns `(width, height, premultiplied
/// BGRA)`. For tests and tools: nothing is shown.
pub fn render_preview(card: &Card, style: &Style, scale: f32) -> Result<(u32, u32, Vec<u8>), OverlayError> {
    let sys = |e: windows::core::Error| OverlayError::System(e.to_string());
    let mut renderer = Renderer::new().map_err(sys)?;
    let (surface, w, h) = renderer.render_card(card, style, scale).map_err(sys)?;
    let stride = surface.width() as usize * 4;
    let src = surface.pixels();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&src[y * stride..y * stride + w as usize * 4]);
    }
    Ok((w, h, out))
}

/// Draws labels off screen, over their [`tags_area`]: `(width, height,
/// premultiplied BGRA)`. For tests and tools: nothing is shown.
pub fn render_tags(tags: &[Tag], style: &Style, scale: f32) -> Result<(u32, u32, Vec<u8>), OverlayError> {
    let sys = |e: windows::core::Error| OverlayError::System(e.to_string());
    let Some(area) = tags_area(tags) else { return Ok((0, 0, Vec::new())) };
    let surface = Renderer::new().and_then(|mut r| r.render_tags(tags, area, style, scale)).map_err(sys)?;
    Ok((area.width(), area.height(), surface.pixels().to_vec()))
}

/// State of the display thread, reachable from the window procedure.
struct State {
    card: HWND,
    panel: HWND,
    commands: Receiver<Command>,
    events: Sender<OverlayEvent>,
    renderer: Renderer,
    style: Style,
    tray: Option<Tray>,
    taskbar_created: u32,
    visible: bool,
    watch: Option<(Point, u32)>,
    keep_inside: Option<Rect>,
    panel_state: PanelState,
    progress: HWND,
    progress_bar: Option<ProgressBar>,
    tags: HWND,
}

/// Loading bar on screen.
struct ProgressBar {
    /// Item the bar belongs to.
    cell: Rect,
    rect: Rect,
    started: std::time::Instant,
    surface: render::Surface,
}

#[derive(Default)]
struct PanelState {
    /// Lasting content (restored after a temporary message).
    content: Option<(Box<Card>, PanelRequest)>,
    /// Last request shown (reference area for a move).
    shown: Option<PanelRequest>,
    visible: bool,
    locked: Option<bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Read by the window procedure without borrowing the state (moving the
    /// panel is a modal loop).
    static PANEL_HWND: Cell<isize> = const { Cell::new(0) };
    static PANEL_LOCKED: Cell<bool> = const { Cell::new(true) };
}

fn run(
    style: Style,
    tray_menu: Option<TrayMenu>,
    commands: Receiver<Command>,
    events: Sender<OverlayEvent>,
    ready: Sender<Result<isize, String>>,
) {
    let setup = || -> windows::core::Result<(HWND, HWND, HWND, HWND, HWND, Renderer)> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            for class in [w!("RublensCard"), HOST_CLASS, w!("RublensPanel"), w!("RublensProgress"), w!("RublensTags")] {
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                };
                if RegisterClassExW(&wc) == 0 {
                    return Err(windows::core::Error::from_thread());
                }
            }
            // Card: layered (per-pixel alpha), click-through, never
            // activated, out of the taskbar, topmost.
            let card = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("RublensCard"),
                w!("Rublens"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            // Fixed panel: like the card, but movable when unlocked (it
            // still never takes focus).
            let panel = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("RublensPanel"),
                w!("Rublens (panel)"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            // Loading bar: same behaviour as the card.
            let progress = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("RublensProgress"),
                w!("Rublens (progress)"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            // Labels on the items: same behaviour as the card.
            let tags = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("RublensTags"),
                w!("Rublens (prices)"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            // Always out of the captures: the next read must see the items, not
            // the labels.
            if let Err(e) = SetWindowDisplayAffinity(tags, WDA_EXCLUDEFROMCAPTURE) {
                tracing::warn!("the item prices will show in captures: {e}");
            }
            // Host of the notification icon: never shown.
            let host = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                HOST_CLASS,
                w!("Rublens (icon)"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            Ok((card, panel, progress, tags, host, Renderer::new()?))
        }
    };
    let (card, panel, progress, tags, host, mut renderer) = match setup() {
        Ok(v) => v,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };

    let tray = tray_menu.and_then(|menu| match Tray::add(host, menu, &mut renderer, &style) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!("notification icon unavailable: {e}");
            None
        }
    });
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    PANEL_HWND.with(|h| h.set(panel.0 as isize));
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            card,
            panel,
            commands,
            events,
            renderer,
            style,
            tray,
            taskbar_created,
            visible: false,
            watch: None,
            keep_inside: None,
            panel_state: PanelState::default(),
            progress,
            progress_bar: None,
            tags,
        });
    });
    let _ = ready.send(Ok(host.0 as isize));

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    STATE.with(|s| {
        if let Some(state) = s.borrow_mut().take() {
            drop(state.tray); // removes the icon
            unsafe {
                let _ = DestroyWindow(state.card);
                let _ = DestroyWindow(state.panel);
                let _ = DestroyWindow(state.progress);
                let _ = DestroyWindow(state.tags);
                let _ = DestroyWindow(host);
            }
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let is_panel = PANEL_HWND.with(Cell::get) == hwnd.0 as isize;
    match msg {
        // Never activated by a click: the game keeps focus.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // Unlocked panel: grab it anywhere to move it.
        WM_NCHITTEST if is_panel => {
            return LRESULT(if PANEL_LOCKED.with(Cell::get) { HTTRANSPARENT as isize } else { HTCAPTION as isize });
        }
        WM_SETCURSOR if is_panel && !PANEL_LOCKED.with(Cell::get) => {
            unsafe {
                if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
                    SetCursor(Some(c));
                }
            }
            return LRESULT(1);
        }
        WM_ENTERSIZEMOVE if is_panel => return LRESULT(0),
        WM_EXITSIZEMOVE if is_panel => {
            panel_moved(hwnd);
            return LRESULT(0);
        }
        WM_EXTERNAL => {
            with_state(|st| st.events.send(OverlayEvent::External(wparam.0 as u32)).ok());
            return LRESULT(0);
        }
        _ => {}
    }
    // Only our messages touch the state. `try_borrow_mut`: the icon menu
    // runs a modal loop that can call us back; we must never panic here
    // (panic = abort).
    let handled = match msg {
        WM_WAKE | WM_TIMER | WM_TRAY => true,
        m => STATE.with(|s| s.try_borrow().ok().and_then(|st| st.as_ref().map(|st| st.taskbar_created == m)).unwrap_or(false)),
    };
    if !handled {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_TRAY {
        on_tray(hwnd, lparam);
        return LRESULT(0);
    }
    let quit = with_state(|st| match msg {
        WM_WAKE => drain(st),
        WM_TIMER if wparam.0 == TIMER_HIDE => {
            hide(st);
            false
        }
        WM_TIMER if wparam.0 == TIMER_WATCH => {
            watch(st);
            false
        }
        WM_TIMER if wparam.0 == TIMER_PROGRESS => {
            progress_frame(st);
            false
        }
        WM_TIMER if wparam.0 == TIMER_PANEL_REVERT => {
            unsafe {
                let _ = KillTimer(Some(st.panel), TIMER_PANEL_REVERT);
            }
            match st.panel_state.content.take() {
                Some((card, req)) => panel_show(st, card, req, None),
                None => panel_hide(st),
            }
            false
        }
        WM_TIMER => false,
        _ => {
            // Explorer restarted: the icon must be recreated.
            if let Some(t) = st.tray.as_mut() {
                t.readd();
            }
            false
        }
    });
    if quit == Some(true) {
        unsafe { PostQuitMessage(0) };
    }
    LRESULT(0)
}

/// Click on the notification icon. The menu is modal: we copy what we need
/// from the state and release the borrow before opening it.
fn on_tray(hwnd: HWND, lparam: LPARAM) {
    use windows::Win32::UI::WindowsAndMessaging::{WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_RBUTTONUP};
    match (lparam.0 as u32) & 0xFFFF {
        WM_LBUTTONDBLCLK => {
            with_state(|st| st.events.send(OverlayEvent::TrayActivated).ok());
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            let snapshot = with_state(|st| st.tray.as_ref().map(|t| (t.menu().clone(), st.events.clone()))).flatten();
            if let Some((menu, events)) = snapshot
                && let Some(id) = tray::popup(hwnd, &menu)
            {
                let _ = events.send(OverlayEvent::Menu(id));
            }
        }
        _ => {}
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut st| st.as_mut().map(f)))
}

/// Handles the pending commands; `true` if we must quit.
fn drain(st: &mut State) -> bool {
    while let Ok(cmd) = st.commands.try_recv() {
        match cmd {
            Command::Show(card, req) => {
                progress_hide(st);
                show(st, &card, req);
            }
            Command::Hide => hide(st),
            Command::SetStyle(style) => st.style = style,
            Command::SetTray(menu) => {
                if let Some(t) = st.tray.as_mut() {
                    t.update(menu);
                }
            }
            Command::Panel(card, req, temporary) => {
                progress_hide(st);
                panel_show(st, card, req, temporary);
            }
            Command::PanelHide => panel_hide(st),
            Command::Progress(cell, scale) => progress_show(st, cell, scale),
            Command::ProgressHide => progress_hide(st),
            Command::Tags(tags, scale) => tags_show(st, &tags, scale),
            Command::ExcludeFromCapture(on) => {
                let affinity = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
                for hwnd in [st.card, st.panel, st.progress] {
                    // Windows 10 2004 and later; older systems keep the overlay in captures.
                    if let Err(e) = unsafe { SetWindowDisplayAffinity(hwnd, affinity) } {
                        tracing::warn!("capture exclusion unavailable: {e}");
                        break;
                    }
                }
            }
            Command::Quit => {
                progress_hide(st);
                hide(st);
                panel_hide(st);
                tags_show(st, &[], 1.0);
                return true;
            }
        }
    }
    false
}

fn show(st: &mut State, card: &Card, req: ShowRequest) {
    let (surface, w, h) = match st.renderer.render_card(card, &st.style, req.scale) {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("cannot draw the card: {e}");
            return;
        }
    };
    let pos = place((w, h), req.anchor, req.bounds, req.gap, req.side);
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    unsafe {
        let r = UpdateLayeredWindow(
            st.card,
            None,
            Some(&POINT { x: pos.x, y: pos.y }),
            Some(&SIZE { cx: w as i32, cy: h as i32 }),
            Some(surface.dc()),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        if let Err(e) = r {
            tracing::error!("cannot show the card: {e}");
            return;
        }
        // Topmost, without ever activating the window.
        let _ = SetWindowPos(st.card, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let ms = req.duration.as_millis().clamp(100, u128::from(u32::MAX)) as u32;
        SetTimer(Some(st.card), TIMER_HIDE, ms, None);
        st.watch = req.hide_on_move;
        st.keep_inside = req.keep_inside;
        if st.watch.is_some() || st.keep_inside.is_some() {
            SetTimer(Some(st.card), TIMER_WATCH, WATCH_MS, None);
        } else {
            let _ = KillTimer(Some(st.card), TIMER_WATCH);
        }
    }
    st.visible = true;
}

fn tags_show(st: &mut State, tags: &[Tag], scale: f32) {
    let drawn = tags_area(tags).map(|area| st.renderer.render_tags(tags, area, &st.style, scale).map(|s| (area, s)));
    let (area, surface) = match drawn {
        Some(Ok(v)) => v,
        other => {
            if let Some(Err(e)) = other {
                tracing::error!("cannot draw the item prices: {e}");
            }
            unsafe {
                let _ = ShowWindow(st.tags, SW_HIDE);
            }
            return;
        }
    };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    unsafe {
        let r = UpdateLayeredWindow(
            st.tags,
            None,
            Some(&POINT { x: area.left, y: area.top }),
            Some(&SIZE { cx: area.width() as i32, cy: area.height() as i32 }),
            Some(surface.dc()),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        if let Err(e) = r {
            tracing::error!("cannot show the item prices: {e}");
            return;
        }
        // Topmost, then right below the loading bar, the card and the panel.
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = SetWindowPos(st.tags, Some(HWND_TOPMOST), 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
        for above in [st.progress, st.panel, st.card] {
            let _ = SetWindowPos(above, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }
}

fn progress_show(st: &mut State, cell: Rect, scale: f32) {
    if st.progress_bar.as_ref().is_some_and(|b| b.cell == cell) {
        return; // already running for this item
    }
    progress_hide(st);
    let Some(rect) = crate::progress::bar_rect(cell, scale) else { return };
    let surface = match render::Surface::new(rect.width(), rect.height()) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("loading bar unavailable: {e}");
            return;
        }
    };
    st.progress_bar = Some(ProgressBar { cell, rect, started: std::time::Instant::now(), surface });
    progress_frame(st);
    unsafe {
        let _ = SetWindowPos(st.progress, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(Some(st.progress), TIMER_PROGRESS, PROGRESS_FRAME_MS, None);
    }
}

fn progress_frame(st: &mut State) {
    let accent = st.style.palette.best;
    let Some(bar) = st.progress_bar.as_mut() else { return };
    let elapsed = bar.started.elapsed().as_millis() as u64;
    let phase = (elapsed % crate::progress::PERIOD_MS) as f32 / crate::progress::PERIOD_MS as f32;
    let (w, h) = (bar.rect.width(), bar.rect.height());
    crate::progress::draw_bar(bar.surface.pixels_mut(), w, h, phase, accent);
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    unsafe {
        let _ = UpdateLayeredWindow(
            st.progress,
            None,
            Some(&POINT { x: bar.rect.left, y: bar.rect.top }),
            Some(&SIZE { cx: w as i32, cy: h as i32 }),
            Some(bar.surface.dc()),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

fn progress_hide(st: &mut State) {
    if st.progress_bar.take().is_some() {
        unsafe {
            let _ = KillTimer(Some(st.progress), TIMER_PROGRESS);
            let _ = ShowWindow(st.progress, SW_HIDE);
        }
    }
}

fn hide(st: &mut State) {
    unsafe {
        let _ = KillTimer(Some(st.card), TIMER_HIDE);
        let _ = KillTimer(Some(st.card), TIMER_WATCH);
        if st.visible {
            let _ = ShowWindow(st.card, SW_HIDE);
        }
    }
    st.visible = false;
    st.watch = None;
    st.keep_inside = None;
}

fn watch(st: &mut State) {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return;
    }
    if let Some(r) = st.keep_inside
        && !r.contains(Point::new(p.x, p.y))
    {
        hide(st);
        return;
    }
    let Some((origin, distance)) = st.watch else { return };
    let (dx, dy) = (i64::from(p.x - origin.x), i64::from(p.y - origin.y));
    if dx * dx + dy * dy > i64::from(distance) * i64::from(distance) {
        hide(st);
    }
}

/// Shows a card in the panel; `temporary`: for this duration, then back to
/// the lasting content.
fn panel_show(st: &mut State, card: Box<Card>, req: PanelRequest, temporary: Option<Duration>) {
    set_panel_locked(st, req.locked);
    let (surface, w, h) = match st.renderer.render_card(&card, &st.style, req.scale) {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("cannot draw the panel: {e}");
            return;
        }
    };
    let pos = panel_position((w, h), req.bounds, req.x, req.y);
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    unsafe {
        let r = UpdateLayeredWindow(
            st.panel,
            None,
            Some(&POINT { x: pos.x, y: pos.y }),
            Some(&SIZE { cx: w as i32, cy: h as i32 }),
            Some(surface.dc()),
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        if let Err(e) = r {
            tracing::error!("cannot show the panel: {e}");
            return;
        }
        let _ = SetWindowPos(st.panel, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        match temporary {
            Some(d) => {
                SetTimer(Some(st.panel), TIMER_PANEL_REVERT, d.as_millis().clamp(100, u128::from(u32::MAX)) as u32, None);
            }
            None => {
                let _ = KillTimer(Some(st.panel), TIMER_PANEL_REVERT);
                st.panel_state.content = Some((card, req));
            }
        }
    }
    st.panel_state.shown = Some(req);
    st.panel_state.visible = true;
}

fn panel_hide(st: &mut State) {
    unsafe {
        let _ = KillTimer(Some(st.panel), TIMER_PANEL_REVERT);
        if st.panel_state.visible {
            let _ = ShowWindow(st.panel, SW_HIDE);
        }
    }
    st.panel_state.visible = false;
}

/// Locked: click-through (the game receives the clicks). Unlocked: the panel
/// captures the mouse so it can be moved.
fn set_panel_locked(st: &mut State, locked: bool) {
    if st.panel_state.locked == Some(locked) {
        return;
    }
    st.panel_state.locked = Some(locked);
    PANEL_LOCKED.with(|l| l.set(locked));
    unsafe {
        let ex = GetWindowLongPtrW(st.panel, GWL_EXSTYLE);
        let t = WS_EX_TRANSPARENT.0 as isize;
        SetWindowLongPtrW(st.panel, GWL_EXSTYLE, if locked { ex | t } else { ex & !t });
    }
}

/// End of a mouse move: new position as fractions of the reference area,
/// sent up to the application, which saves it.
fn panel_moved(hwnd: HWND) {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return;
    }
    with_state(|st| {
        let Some(req) = st.panel_state.shown.as_mut() else { return };
        let (x, y) = panel_fractions(Rect::new(r.left, r.top, r.right, r.bottom), req.bounds);
        req.x = x;
        req.y = y;
        if let Some((_, content)) = st.panel_state.content.as_mut() {
            content.x = x;
            content.y = y;
        }
        let _ = st.events.send(OverlayEvent::PanelMoved { x, y });
    });
}
