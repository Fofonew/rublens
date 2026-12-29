//! Detection of the Escape from Tarkov window.

use crate::display::MonitorInfo;
use crate::geometry::Rect;
use serde::Serialize;

/// File name of the game executable.
pub const GAME_PROCESS: &str = "EscapeFromTarkov.exe";
/// Unity window class.
const UNITY_CLASS: &str = "UnityWndClass";

/// Reference height of the game interface.
pub const REFERENCE_HEIGHT: f32 = 1080.0;
const REFERENCE_WIDTH: f32 = 1920.0;

#[derive(Debug, Clone, Serialize)]
pub struct GameWindow {
    /// Window handle (for logging / diagnostics).
    pub hwnd: isize,
    /// Client area (the game rendering) in screen coordinates.
    pub client_rect: Rect,
    pub foreground: bool,
    pub minimized: bool,
    pub monitor: Option<MonitorInfo>,
}

impl GameWindow {
    /// Scale of the game interface relative to a 1080p interface.
    ///
    /// The Tarkov UI follows the smaller of the two relative dimensions (in
    /// ultrawide 3440x1440, it is the height: 1.333).
    pub fn ui_scale(&self) -> f32 {
        ui_scale_for(self.client_rect.width(), self.client_rect.height())
    }
}

/// Interface scale for a given resolution.
pub fn ui_scale_for(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        return 1.0;
    }
    (width as f32 / REFERENCE_WIDTH).min(height as f32 / REFERENCE_HEIGHT)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::display::{monitor_info, rect_from_win32};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    };
    use windows::core::{BOOL, PWSTR};

    pub fn find_game_window() -> Option<GameWindow> {
        let mut found: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut found as *mut Vec<HWND> as isize));
        }
        let hwnd = found.into_iter().next()?;
        describe(hwnd)
    }

    /// Reads again the state of a window already found (without walking all
    /// windows); `None` if it no longer exists.
    pub fn refresh_game_window(hwnd: isize) -> Option<GameWindow> {
        let h = HWND(hwnd as *mut core::ffi::c_void);
        if !unsafe { IsWindow(Some(h)) }.as_bool() {
            return None;
        }
        describe(h)
    }

    /// Is the window in the foreground? Very cheap.
    pub fn is_foreground(hwnd: isize) -> bool {
        unsafe { GetForegroundWindow() }.0 as isize == hwnd
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let found = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool()
            && class_name(hwnd).as_deref() == Some(UNITY_CLASS)
            && process_exe_name(hwnd).is_some_and(|n| n.eq_ignore_ascii_case(GAME_PROCESS))
        {
            found.push(hwnd);
            return BOOL(0); // stop
        }
        BOOL(1)
    }

    fn class_name(hwnd: HWND) -> Option<String> {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut buf) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }

    fn process_exe_name(hwnd: HWND) -> Option<String> {
        process_exe(hwnd)?.rsplit(['\\', '/']).next().map(str::to_owned)
    }

    /// Folder of the executable of the game that runs.
    pub fn running_game_dir() -> Option<std::path::PathBuf> {
        let game = find_game_window()?;
        let exe = process_exe(HWND(game.hwnd as *mut core::ffi::c_void))?;
        std::path::Path::new(&exe).parent().map(Into::into)
    }

    fn process_exe(hwnd: HWND) -> Option<String> {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return None;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let res = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(handle);
            res.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    fn describe(hwnd: HWND) -> Option<GameWindow> {
        unsafe {
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc).ok()?;
            let mut origin = POINT { x: 0, y: 0 };
            if !ClientToScreen(hwnd, &mut origin).as_bool() {
                return None;
            }
            let client = rect_from_win32(RECT {
                left: origin.x,
                top: origin.y,
                right: origin.x + (rc.right - rc.left),
                bottom: origin.y + (rc.bottom - rc.top),
            });
            Some(GameWindow {
                hwnd: hwnd.0 as isize,
                client_rect: client,
                foreground: GetForegroundWindow() == hwnd,
                minimized: IsIconic(hwnd).as_bool(),
                monitor: monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)),
            })
        }
    }
}

#[cfg(windows)]
pub use imp::{find_game_window, is_foreground, refresh_game_window, running_game_dir};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scale_by_resolution() {
        assert_eq!(ui_scale_for(1920, 1080), 1.0);
        assert!((ui_scale_for(2560, 1440) - 1.3333).abs() < 1e-3);
        assert!((ui_scale_for(3440, 1440) - 1.3333).abs() < 1e-3); // ultrawide: limited by the height
        assert_eq!(ui_scale_for(3840, 2160), 2.0);
        assert!((ui_scale_for(1920, 1200) - 1.0).abs() < 1e-3); // 16:10: limited by the width
        assert_eq!(ui_scale_for(0, 0), 1.0);
    }
}
