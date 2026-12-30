//! Small system functions: cursor, language, beep.

use crate::geometry::Point;
use ts_core::Locale;

/// Cursor position in physical pixels.
pub fn cursor_pos() -> Option<Point> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok().map(|_| Point::new(p.x, p.y))
    }
    #[cfg(not(windows))]
    None
}

/// State of the system cursor, as Windows reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    /// Windows "showing" flag (also false when Windows hides the pointer
    /// while typing).
    pub showing: bool,
    /// Cursor image; null when the application removed it.
    pub has_image: bool,
}

impl CursorState {
    pub fn visible(&self) -> bool {
        self.showing && self.has_image
    }
}

/// State of the system cursor; `None` if the information is unavailable.
///
/// A hint only: depending on the game and the Windows settings, it is not
/// enough to know whether a menu is open.
pub fn cursor_state() -> Option<CursorState> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, GetCursorInfo};
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        GetCursorInfo(&mut ci)
            .ok()
            .map(|_| CursorState { showing: ci.flags.0 & CURSOR_SHOWING.0 != 0, has_image: !ci.hCursor.is_invalid() })
    }
    #[cfg(not(windows))]
    None
}

/// Is a mouse button (left, right or middle) down? A plain state read, with
/// no hook and no injection.
pub fn mouse_button_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|vk| GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0)
    }
    #[cfg(not(windows))]
    false
}

/// Is a key that closes the game's menus (Tab, Escape) down? A plain state
/// read, like [`mouse_button_down`].
pub fn menu_key_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_TAB};
        [VK_TAB, VK_ESCAPE].iter().any(|vk| GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0)
    }
    #[cfg(not(windows))]
    false
}

/// Language tag of the Windows user (`fr-FR`).
pub fn user_locale_tag() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        let n = GetUserDefaultLocaleName(&mut buf);
        (n > 1).then(|| String::from_utf16_lossy(&buf[..(n - 1) as usize]))
    }
    #[cfg(not(windows))]
    None
}

/// Language of the Windows user, if it is one of the supported languages.
pub fn user_locale() -> Option<Locale> {
    user_locale_tag().as_deref().and_then(Locale::from_tag)
}

/// Detected game language: game setting first, then system language.
pub fn detect_game_locale() -> Option<Locale> {
    crate::game_settings::read().language.or_else(user_locale)
}

/// Discreet confirmation beep.
pub fn beep() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::MB_OK;
        let _ = MessageBeep(MB_OK);
    }
}

/// Single-instance lock (named mutex): released on drop.
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

/// Takes the `name` lock; `None` if another instance already holds it.
pub fn single_instance(name: &str) -> Option<InstanceGuard> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        let handle = CreateMutexW(None, false, &windows::core::HSTRING::from(format!("Local\\{name}"))).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(InstanceGuard { handle })
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Some(InstanceGuard {})
    }
}

/// Does a process hold the `name` lock?
pub fn instance_running(name: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &windows::core::HSTRING::from(format!("Local\\{name}"))) {
            Ok(handle) => {
                let _ = CloseHandle(handle);
                true
            }
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Blocking dialog box (fatal error at startup of an application without a
/// console).
pub fn error_dialog(title: &str, text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::HSTRING;
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_ICONERROR | MB_OK);
    }
    #[cfg(not(windows))]
    eprintln!("{title}: {text}");
}

/// Attaches the process to the console of the terminal that started it, if
/// there is one (application without a console: `--help`, diagnostics). No
/// effect otherwise.
pub fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Brings to the foreground the window titled `title` (the one of another
/// instance); `false` if it does not exist.
pub fn focus_window(title: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
        use windows::core::HSTRING;
        let Ok(hwnd) = FindWindowW(None, &HSTRING::from(title)) else { return false };
        if hwnd.is_invalid() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd).as_bool()
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        false
    }
}

/// Process of the window titled `title`.
pub fn window_process(title: &str) -> Option<u32> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
        let hwnd = FindWindowW(None, &windows::core::HSTRING::from(title)).ok().filter(|h| !h.is_invalid())?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        None
    }
}

/// Places the window titled `title` of **this** process: physical rectangle,
/// always on top. `hide_from_captures` leaves it out of screen captures (the
/// scan then reads the game under it). `false` if the window is not found.
pub fn place_own_window(title: &str, rect: crate::Rect, hide_from_captures: bool) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowDisplayAffinity, SetWindowPos,
            WDA_EXCLUDEFROMCAPTURE,
        };
        use windows::core::HSTRING;
        let Ok(hwnd) = FindWindowW(None, &HSTRING::from(title)) else { return false };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != std::process::id() {
            return false;
        }
        if hide_from_captures && let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
            tracing::warn!("capture exclusion unavailable: {e}");
        }
        SetWindowPos(hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width() as i32, rect.height() as i32, SWP_NOACTIVATE).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (title, rect, hide_from_captures);
        false
    }
}

#[cfg(windows)]
type OnMove = Option<(isize, Box<dyn Fn()>)>;

#[cfg(windows)]
thread_local! {
    static ON_MOVE: std::cell::RefCell<OnMove> = const { std::cell::RefCell::new(None) };
}

#[cfg(windows)]
unsafe extern "system" fn window_moved(
    _: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _: u32,
    hwnd: windows::Win32::Foundation::HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // The cursor and the parts of a window send this event too.
    if object != windows::Win32::UI::WindowsAndMessaging::OBJID_WINDOW.0 {
        return;
    }
    ON_MOVE.with(|m| {
        if let Ok(m) = m.try_borrow()
            && let Some((_, f)) = m.as_ref().filter(|(w, _)| *w == hwnd.0 as isize)
        {
            f();
        }
    });
}

/// A window of this process that stays over the game without disturbing it.
///
/// A click on it does not take the focus from the game, unless it is allowed
/// to for typing ([`set_typing`](Self::set_typing)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuietWindow(isize);

impl QuietWindow {
    /// The window titled `title` of this process.
    pub fn find(title: &str) -> Option<QuietWindow> {
        Self::find_of(std::process::id(), title)
    }

    /// The window titled `title` of the process `owner`, even hidden.
    pub fn find_of(owner: u32, title: &str) -> Option<QuietWindow> {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
            let hwnd = FindWindowW(None, &windows::core::HSTRING::from(title)).ok().filter(|h| !h.is_invalid())?;
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            (pid == owner).then_some(QuietWindow(hwnd.0 as isize))
        }
        #[cfg(not(windows))]
        {
            let _ = (owner, title);
            None
        }
    }

    #[cfg(windows)]
    fn hwnd(self) -> windows::Win32::Foundation::HWND {
        windows::Win32::Foundation::HWND(self.0 as *mut core::ffi::c_void)
    }

    /// Lets a click give the keyboard to the window, like any other. The focus
    /// stays where it is until then.
    pub fn allow_focus(self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE};
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let style = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            if style & flag != 0 {
                SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, style & !flag);
            }
        }
    }

    /// Gives the keyboard to the window, or back to `before`, the window that
    /// had it. Cheap when nothing changes: the window library resets the
    /// styles, so this is called again and again.
    pub fn set_typing(self, typing: bool, before: &mut Option<QuietWindow>) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, WS_EX_NOACTIVATE,
            };
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let style = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            let wanted = if typing { style & !flag } else { style | flag };
            if wanted != style {
                SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, wanted);
                let front = GetForegroundWindow();
                let ours = front == self.hwnd();
                if typing {
                    if !ours && !front.is_invalid() {
                        *before = Some(QuietWindow(front.0 as isize));
                    }
                    let _ = SetForegroundWindow(self.hwnd());
                } else if let Some(game) = before.take().filter(|_| ours) {
                    // Unless the player went elsewhere meanwhile.
                    let _ = SetForegroundWindow(game.hwnd());
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (typing, before);
    }

    /// Shows the window if it was hidden, minimized or covered, hides it
    /// otherwise. The focus stays where it is. `true`: it is shown.
    pub fn toggle(self) -> bool {
        if !self.is_shown() || self.is_covered() {
            self.show();
            return true;
        }
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindowAsync};
            let _ = ShowWindowAsync(self.hwnd(), SW_HIDE);
        }
        false
    }

    /// Makes this window the one Alt+Tab goes to from the window `game`.
    ///
    /// Windows sorts them by last use, and a window shown without the focus
    /// was never used. It takes the focus for an instant, then `game` has it
    /// back. Nothing happens unless `game` is in front, nor if Windows refuses:
    /// only the program that received the last key press may do this.
    pub fn next_after(self, game: isize) {
        #[cfg(windows)]
        unsafe {
            use std::time::{Duration, Instant};
            use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
            use windows::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, GetWindowThreadProcessId, IsHungAppWindow, SW_HIDE, SetForegroundWindow, ShowWindowAsync,
            };
            // Time for the shell to take note of the change.
            const NOTED: Duration = Duration::from_millis(30);
            let game = QuietWindow(game);
            // Shown by its own thread.
            let end = Instant::now() + Duration::from_millis(200);
            while !self.is_shown() {
                if Instant::now() > end {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if !game.is_foreground() || IsHungAppWindow(self.hwnd()).as_bool() || !SetForegroundWindow(self.hwnd()).as_bool() {
                return;
            }
            std::thread::sleep(NOTED);
            for _ in 0..5 {
                let front = GetForegroundWindow();
                // The player went elsewhere meanwhile.
                if front != self.hwnd() && !front.is_invalid() {
                    break;
                }
                if !SetForegroundWindow(game.hwnd()).as_bool() {
                    // The key was released over this window: its thread may
                    // give the focus back, and this one along with it.
                    let (ours, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(self.hwnd(), None));
                    if AttachThreadInput(ours, theirs, true).as_bool() {
                        let _ = SetForegroundWindow(game.hwnd());
                        let _ = AttachThreadInput(ours, theirs, false);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if self.is_foreground() {
                // The game comes first: once hidden, the map leaves it the keyboard.
                tracing::warn!("the game did not get the keyboard back from the map: map hidden");
                let _ = ShowWindowAsync(self.hwnd(), SW_HIDE);
                return;
            }
            // The game came over it, unless it is always on top.
            self.raise();
        }
        #[cfg(not(windows))]
        let _ = game;
    }

    /// Neither hidden nor minimized; another window may cover it.
    pub fn is_shown(self) -> bool {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
            IsWindowVisible(self.hwnd()).as_bool() && !IsIconic(self.hwnd()).as_bool()
        }
        #[cfg(not(windows))]
        false
    }

    /// Calls `f` each time the window moves, whoever moves it: the window
    /// library says nothing of it. To call once, on the thread of the window.
    pub fn on_move(self, f: impl Fn() + 'static) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::Accessibility::SetWinEventHook;
            use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_LOCATIONCHANGE, WINEVENT_OUTOFCONTEXT};
            ON_MOVE.with(|m| *m.borrow_mut() = Some((self.0, Box::new(f))));
            let event = EVENT_OBJECT_LOCATIONCHANGE;
            // Removed by Windows with the thread.
            let hook = SetWinEventHook(event, event, None, Some(window_moved), std::process::id(), 0, WINEVENT_OUTOFCONTEXT);
            if hook.is_invalid() {
                tracing::warn!("moves of the window not followed");
            }
        }
        #[cfg(not(windows))]
        let _ = f;
    }

    /// Is it being moved or resized by its frame?
    pub fn is_dragged(self) -> bool {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GUI_INMOVESIZE, GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId};
            let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            let thread = GetWindowThreadProcessId(self.hwnd(), None);
            GetGUIThreadInfo(thread, &mut info).is_ok() && info.flags.contains(GUI_INMOVESIZE) && info.hwndMoveSize == self.hwnd()
        }
        #[cfg(not(windows))]
        false
    }

    /// Does it have the keyboard?
    pub fn is_foreground(self) -> bool {
        #[cfg(windows)]
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == self.hwnd()
        }
        #[cfg(not(windows))]
        false
    }

    pub fn is_maximized(self) -> bool {
        #[cfg(windows)]
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd()).as_bool()
        }
        #[cfg(not(windows))]
        false
    }

    /// Is another window over the middle of this one?
    fn is_covered(self) -> bool {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
            let Some(r) = self.rect() else { return false };
            let over = WindowFromPoint(POINT { x: r.center().x, y: r.center().y });
            !over.is_invalid() && GetAncestor(over, GA_ROOT) != self.hwnd()
        }
        #[cfg(not(windows))]
        false
    }

    /// Shows the window in front of the others, without giving it the keyboard.
    pub fn show(self) {
        #[cfg(windows)]
        if !self.is_shown() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindowAsync};
                let _ = ShowWindowAsync(self.hwnd(), SW_SHOWNOACTIVATE);
            }
        }
        self.raise();
    }

    /// Minimizes the window to the taskbar.
    pub fn minimize(self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_MINIMIZE, SW_SHOWMINNOACTIVE, ShowWindowAsync};
            // With the keyboard, it goes to the next window; otherwise nothing
            // else changes.
            let ours = GetForegroundWindow() == self.hwnd();
            let _ = ShowWindowAsync(self.hwnd(), if ours { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE });
        }
    }

    /// Puts the window over all the others, or among them again.
    fn set_on_top(self, on: bool) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                HWND_NOTOPMOST, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
            };
            let level = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            if let Err(e) = SetWindowPos(self.hwnd(), Some(level), 0, 0, 0, 0, flags) {
                tracing::warn!("window level not changed: {e}");
            }
        }
        #[cfg(not(windows))]
        let _ = on;
    }

    /// Brings the window in front of the others once, without giving it the
    /// keyboard: a click on it does not, as it is never activated.
    pub fn raise(self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_TOPMOST};
            if GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize == 0 {
                self.set_on_top(true);
                self.set_on_top(false);
            }
        }
    }

    /// Asks the window to close, hidden or not.
    pub fn close(self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
            let _ = PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn rect(self) -> Option<crate::Rect> {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::RECT;
            use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
            let mut r = RECT::default();
            GetWindowRect(self.hwnd(), &mut r).ok()?;
            Some(crate::Rect::new(r.left, r.top, r.right, r.bottom))
        }
        #[cfg(not(windows))]
        None
    }

    /// Moves the window without giving it the focus. It stays over or under the
    /// others as it was.
    pub fn place(self, rect: crate::Rect) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos};
            let (w, h) = (rect.width() as i32, rect.height() as i32);
            if let Err(e) = SetWindowPos(self.hwnd(), None, rect.left, rect.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER) {
                tracing::warn!("window not placed: {e}");
            }
        }
        #[cfg(not(windows))]
        let _ = rect;
    }

    /// Leaves the window out of screen captures: the scan reads the game under
    /// it.
    pub fn hide_from_captures(self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
            if let Err(e) = SetWindowDisplayAffinity(self.hwnd(), WDA_EXCLUDEFROMCAPTURE) {
                tracing::warn!("capture exclusion unavailable: {e}");
            }
        }
    }
}

/// Opens a web page in the default browser. Only `https` addresses: anything
/// else could start a program. On its own thread, since a browser that starts
/// can take a while to answer.
pub fn open_url(url: &str) {
    if !url.starts_with("https://") {
        tracing::warn!("page not opened, not an https address: {url}");
        return;
    }
    #[cfg(windows)]
    {
        let url = url.to_owned();
        let opened = std::thread::Builder::new().name("ts-browser".into()).spawn(move || unsafe {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            // Above 32: success.
            let code =
                ShellExecuteW(None, windows::core::w!("open"), &windows::core::HSTRING::from(url.as_str()), None, None, SW_SHOWNORMAL).0
                    as isize;
            if code <= 32 {
                tracing::warn!("cannot open {url} (code {code})");
            }
            if com.is_ok() {
                CoUninitialize();
            }
        });
        if let Err(e) = opened {
            tracing::warn!("cannot open the browser: {e}");
        }
    }
}

/// Lets process `pid` (one we just started) take the foreground: Windows only
/// allows it to the process that received the last key press.
pub fn allow_foreground(pid: u32) {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Asks the visible windows of process `pid` to close; `false` if there is
/// none. Untitled windows are internal ones (the event loop of the window
/// library) and are left alone.
pub fn close_windows_of(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
        };
        use windows::core::BOOL;
        struct Search {
            pid: u32,
            closed: bool,
        }
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let search = unsafe { &mut *(lparam.0 as *mut Search) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid == search.pid && unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 } {
                search.closed |= unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
            }
            BOOL(1)
        }
        let mut search = Search { pid, closed: false };
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
        search.closed
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Process that owns the window at `p` (click-through windows are skipped).
pub fn process_at(p: Point) -> Option<u32> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WindowFromPoint};
        let hwnd = WindowFromPoint(POINT { x: p.x, y: p.y });
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        None
    }
}

/// Waits for process `pid` to end (at most `timeout`); `true` if it ended or
/// cannot be found.
pub fn wait_for_process(pid: u32, timeout: std::time::Duration) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let r = WaitForSingleObject(handle, timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32);
        let _ = CloseHandle(handle);
        r == WAIT_OBJECT_0
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, timeout);
        true
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_seen_while_it_is_held() {
        let name = format!("ts-platform-test-{}", std::process::id());
        assert!(!instance_running(&name));
        let guard = single_instance(&name).expect("free lock");
        assert!(instance_running(&name));
        assert!(single_instance(&name).is_none());
        drop(guard);
        assert!(!instance_running(&name));
    }
}
