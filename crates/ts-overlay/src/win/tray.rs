//! Notification icon and its menu.

use super::WM_TRAY;
use super::render::Renderer;
use crate::{Style, TrayEntry, TrayMenu};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON, ICONINFO,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SM_CXSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, Result};

pub(crate) struct Tray {
    data: NOTIFYICONDATAW,
    icon: HICON,
    menu: TrayMenu,
}

impl Tray {
    pub(crate) fn add(host: HWND, menu: TrayMenu, renderer: &mut Renderer, style: &Style) -> Result<Tray> {
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
        let icon = make_icon(renderer, style, size)?;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: host,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        set_tip(&mut data, &menu.tooltip);
        unsafe { Shell_NotifyIconW(NIM_ADD, &data).ok()? };
        Ok(Tray { data, icon, menu })
    }

    pub(crate) fn menu(&self) -> &TrayMenu {
        &self.menu
    }

    pub(crate) fn update(&mut self, menu: TrayMenu) {
        if menu.tooltip != self.menu.tooltip {
            set_tip(&mut self.data, &menu.tooltip);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
            }
        }
        self.menu = menu;
    }

    /// After an Explorer restart.
    pub(crate) fn readd(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.icon);
        }
    }
}

fn set_tip(data: &mut NOTIFYICONDATAW, tip: &str) {
    data.szTip = [0; 128];
    for (dst, src) in data.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dst = src;
    }
}

/// Opens the menu at the cursor; returns the chosen id.
pub(crate) fn popup(hwnd: HWND, menu: &TrayMenu) -> Option<u32> {
    unsafe {
        let hmenu = CreatePopupMenu().ok()?;
        for entry in &menu.entries {
            let _ = match entry {
                TrayEntry::Separator => AppendMenuW(hmenu, MF_SEPARATOR, 0, None),
                TrayEntry::Item { id, label, checked, enabled } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    AppendMenuW(hmenu, flags, *id as usize, &HSTRING::from(label.as_str()))
                }
            };
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this, the menu does not close on a click elsewhere
        // (documented behavior of TrackPopupMenu).
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(hmenu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, p.x, p.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
        (chosen.0 > 0).then_some(chosen.0 as u32)
    }
}

/// Pixels of the icon: BGRA with straight (non-premultiplied) alpha, as icons
/// expect.
pub(super) fn icon_pixels(renderer: &mut Renderer, style: &Style, size: u32) -> Result<Vec<u8>> {
    let surface = renderer.render_icon(size, style)?;
    let mut pixels = surface.pixels_mut().to_vec();
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(pixels)
}

/// Icon drawn on the fly, at the exact size asked by the taskbar.
fn make_icon(renderer: &mut Renderer, style: &Style, size: u32) -> Result<HICON> {
    let pixels = icon_pixels(renderer, style, size)?;
    unsafe {
        let color = dib(size, &pixels)?;
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Standalone 32-bit DIB (not selected into a DC) filled with `pixels`.
unsafe fn dib(size: u32, pixels: &[u8]) -> Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    let len = (size * size * 4) as usize;
    // SAFETY: the DIB is exactly size × size × 4 bytes.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), len.min(pixels.len())) };
    Ok(bitmap)
}
