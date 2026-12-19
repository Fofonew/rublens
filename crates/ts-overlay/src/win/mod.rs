//! Fenêtres Windows : la carte (layered, transparente aux clics, jamais
//! active), le panneau fixe (layered, jamais actif, déplaçable à la souris
//! quand il est déverrouillé) et une fenêtre cachée qui porte l'icône de
//! notification. Toutes vivent sur un thread dédié avec sa propre boucle de
//! messages ; les autres threads lui parlent par un canal, réveillé par
//! `PostMessage`.

mod render;
mod tray;

use crate::{Card, OverlayError, OverlayEvent, PanelRequest, ShowRequest, Style, TrayMenu, panel_fractions, panel_position, place};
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
    GetWindowLongPtrW, GetWindowRect, HTCAPTION, HTTRANSPARENT, HWND_TOPMOST, IDC_SIZEALL, KillTimer, LoadCursorW, MA_NOACTIVATE, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WM_APP, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

/// Réveille le thread : des commandes attendent dans le canal.
const WM_WAKE: u32 = WM_APP + 1;
/// Messages de l'icône de notification.
pub(crate) const WM_TRAY: u32 = WM_APP + 2;
/// Message d'une autre instance (fenêtre de réglages) : `wparam` = code.
const WM_EXTERNAL: u32 = WM_APP + 3;
const TIMER_HIDE: usize = 1;
const TIMER_WATCH: usize = 2;
const TIMER_PANEL_REVERT: usize = 3;
/// Intervalle de surveillance du curseur quand une carte est affichée.
const WATCH_MS: u32 = 50;
const HOST_CLASS: windows::core::PCWSTR = w!("RublensHost");

enum Command {
    Show(Box<Card>, ShowRequest),
    Hide,
    SetStyle(Style),
    SetTray(TrayMenu),
    Panel(Box<Card>, PanelRequest, Option<Duration>),
    PanelHide,
    Quit,
}

/// Prévient l'instance qui tourne (voir [`crate::external`]). `false` si
/// aucune n'est lancée.
pub fn notify_running(code: u32) -> bool {
    unsafe {
        match FindWindowW(HOST_CLASS, None) {
            Ok(hwnd) if !hwnd.is_invalid() => PostMessageW(Some(hwnd), WM_EXTERNAL, WPARAM(code as usize), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}

/// Fil d'affichage. Le fermer (drop) retire l'icône et détruit les fenêtres.
pub struct Overlay {
    tx: Sender<Command>,
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl Overlay {
    /// Démarre le thread d'affichage. `tray` : menu de l'icône de
    /// notification (aucune icône si `None`).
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

    /// Affiche (ou remplace) la carte.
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

    /// Affiche `card` dans le panneau fixe ; elle y reste jusqu'au prochain
    /// appel.
    pub fn panel(&self, card: Card, request: PanelRequest) {
        self.send(Command::Panel(Box::new(card), request, None));
    }

    /// Affiche `card` dans le panneau pendant `duration`, puis revient au
    /// contenu précédent (messages d'erreur, notifications).
    pub fn panel_flash(&self, card: Card, request: PanelRequest, duration: Duration) {
        self.send(Command::Panel(Box::new(card), request, Some(duration)));
    }

    pub fn panel_hide(&self) {
        self.send(Command::PanelHide);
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

/// Dessine une carte hors écran et renvoie `(largeur, hauteur, BGRA
/// prémultiplié)`. Pour les tests et les outils : rien n'est affiché.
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

/// État du thread d'affichage, accessible depuis la procédure de fenêtre.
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
}

#[derive(Default)]
struct PanelState {
    /// Contenu durable (rétabli après un message temporaire).
    content: Option<(Box<Card>, PanelRequest)>,
    /// Dernière demande affichée (zone de référence pour un déplacement).
    shown: Option<PanelRequest>,
    visible: bool,
    locked: Option<bool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Lus par la procédure de fenêtre sans emprunter l'état (le
    /// déplacement du panneau est une boucle modale).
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
    let setup = || -> windows::core::Result<(HWND, HWND, HWND, Renderer)> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            for class in [w!("RublensCard"), HOST_CLASS, w!("RublensPanel")] {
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
            // Carte : layered (alpha par pixel), transparente aux clics,
            // jamais activée, hors barre des tâches, au premier plan.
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
            // Panneau fixe : comme la carte, mais déplaçable quand il est
            // déverrouillé (il ne prend jamais le focus pour autant).
            let panel = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("RublensPanel"),
                w!("Rublens (panneau)"),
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
            // Hôte de l'icône de notification : jamais affiché.
            let host = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                HOST_CLASS,
                w!("Rublens (icône)"),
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
            Ok((card, panel, host, Renderer::new()?))
        }
    };
    let (card, panel, host, mut renderer) = match setup() {
        Ok(v) => v,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };

    let tray = tray_menu.and_then(|menu| match Tray::add(host, menu, &mut renderer, &style) {
        Ok(t) => Some(t),
        Err(e) => {
            tracing::warn!("icône de notification indisponible : {e}");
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
            drop(state.tray); // retire l'icône
            unsafe {
                let _ = DestroyWindow(state.card);
                let _ = DestroyWindow(state.panel);
                let _ = DestroyWindow(host);
            }
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let is_panel = PANEL_HWND.with(Cell::get) == hwnd.0 as isize;
    match msg {
        // Jamais activé par un clic : le jeu garde le focus.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // Panneau déverrouillé : on le saisit n'importe où pour le déplacer.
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
    // Seuls nos messages touchent l'état. `try_borrow_mut` : le menu de
    // l'icône lance une boucle modale qui peut nous rappeler ; on ne doit
    // jamais paniquer ici (panic = abort).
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
            // Explorer a redémarré : l'icône doit être recréée.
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

/// Clic sur l'icône de notification. Le menu est modal : on copie ce qu'il
/// faut de l'état et on relâche l'emprunt avant de l'ouvrir.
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

/// Traite les commandes en attente ; `true` s'il faut quitter.
fn drain(st: &mut State) -> bool {
    while let Ok(cmd) = st.commands.try_recv() {
        match cmd {
            Command::Show(card, req) => show(st, &card, req),
            Command::Hide => hide(st),
            Command::SetStyle(style) => st.style = style,
            Command::SetTray(menu) => {
                if let Some(t) = st.tray.as_mut() {
                    t.update(menu);
                }
            }
            Command::Panel(card, req, temporary) => panel_show(st, card, req, temporary),
            Command::PanelHide => panel_hide(st),
            Command::Quit => {
                hide(st);
                panel_hide(st);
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
            tracing::error!("dessin de la carte impossible : {e}");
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
            tracing::error!("affichage de la carte impossible : {e}");
            return;
        }
        // Premier plan, sans jamais activer la fenêtre.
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

/// Affiche une carte dans le panneau ; `temporary` : pendant cette durée,
/// puis retour au contenu durable.
fn panel_show(st: &mut State, card: Box<Card>, req: PanelRequest, temporary: Option<Duration>) {
    set_panel_locked(st, req.locked);
    let (surface, w, h) = match st.renderer.render_card(&card, &st.style, req.scale) {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("dessin du panneau impossible : {e}");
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
            tracing::error!("affichage du panneau impossible : {e}");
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

/// Verrouillé : transparent aux clics (le jeu les reçoit). Déverrouillé : le
/// panneau capte la souris pour être déplacé.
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

/// Fin d'un déplacement à la souris : nouvelle position en fractions de la
/// zone de référence, remontée à l'application qui l'enregistre.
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
