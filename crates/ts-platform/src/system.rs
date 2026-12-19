//! Petites fonctions système : curseur, langue, bip.

use crate::geometry::Point;
use ts_core::Locale;

/// Position du curseur en pixels physiques.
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

/// État du curseur système, tel que Windows le rapporte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    /// Indicateur « affiché » de Windows (faux aussi quand Windows masque le
    /// pointeur pendant la frappe).
    pub showing: bool,
    /// Image du curseur ; nulle quand l'application l'a retirée.
    pub has_image: bool,
}

impl CursorState {
    pub fn visible(&self) -> bool {
        self.showing && self.has_image
    }
}

/// État du curseur système ; `None` si l'information est indisponible.
///
/// Indicatif seulement : selon le jeu et les réglages de Windows, il ne suffit
/// pas à savoir si un menu est ouvert.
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

/// Un bouton de la souris (gauche, droit ou milieu) est-il enfoncé ? Simple
/// lecture d'état, sans hook ni injection.
pub fn mouse_button_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|vk| GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0)
    }
    #[cfg(not(windows))]
    false
}

/// Étiquette de langue de l'utilisateur Windows (`fr-FR`).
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

/// Langue de l'utilisateur Windows, si elle fait partie des langues supportées.
pub fn user_locale() -> Option<Locale> {
    user_locale_tag().as_deref().and_then(Locale::from_tag)
}

/// Langue du jeu détectée : réglage du jeu d'abord, langue du système ensuite.
pub fn detect_game_locale() -> Option<Locale> {
    crate::game_settings::read().language.or_else(user_locale)
}

/// Bip discret de confirmation.
pub fn beep() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::MB_OK;
        let _ = MessageBeep(MB_OK);
    }
}

/// Verrou d'instance unique (mutex nommé) : libéré à la destruction.
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

/// Prend le verrou `name` ; `None` si une autre instance le détient déjà.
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

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Boîte de dialogue bloquante (erreur fatale au démarrage d'une application
/// sans console).
pub fn error_dialog(title: &str, text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::HSTRING;
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_ICONERROR | MB_OK);
    }
    #[cfg(not(windows))]
    eprintln!("{title} : {text}");
}

/// Rattache le processus à la console du terminal qui l'a lancé, s'il y en a
/// une (application sans console : `--help`, diagnostics). Sans effet sinon.
pub fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Met au premier plan la fenêtre de titre `title` (celle d'une autre
/// instance) ; `false` si elle n'existe pas.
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

/// Attend la fin du processus `pid` (au plus `timeout`) ; `true` s'il est
/// terminé ou introuvable.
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
