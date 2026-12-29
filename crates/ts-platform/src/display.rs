//! Monitors: geometry, Windows scale factor and HDR state.

use crate::geometry::{Point, Rect};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitorInfo {
    /// GDI name (`\\.\DISPLAY1`).
    pub device_name: String,
    pub rect: Rect,
    pub work_rect: Rect,
    pub primary: bool,
    /// Effective DPI (96 = 100 %).
    pub dpi: u32,
    /// Windows scale factor (1.0, 1.25, 1.5…).
    pub scale: f32,
    /// "Advanced color" (HDR) enabled on this monitor; `None` if unknown.
    pub advanced_color: Option<bool>,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows::Win32::Foundation::{LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    use windows::core::BOOL;

    pub(crate) fn rect(r: RECT) -> Rect {
        Rect::new(r.left, r.top, r.right, r.bottom)
    }

    pub fn monitor_at(p: Point) -> Option<MonitorInfo> {
        let hmon = unsafe { MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST) };
        monitor_info(hmon)
    }

    pub fn monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
        if hmon.is_invalid() {
            return None;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let ok = unsafe { GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) };
        if !ok.as_bool() {
            return None;
        }
        let device_name = String::from_utf16_lossy(&info.szDevice).trim_end_matches('\0').to_owned();
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        let dpi = match unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
            Ok(()) => dpi_x,
            Err(_) => 96,
        };
        Some(MonitorInfo {
            advanced_color: advanced_color_by_device().get(&device_name).copied(),
            device_name,
            rect: rect(info.monitorInfo.rcMonitor),
            work_rect: rect(info.monitorInfo.rcWork),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            dpi,
            scale: dpi as f32 / 96.0,
        })
    }

    /// Every monitor of the desktop.
    pub fn monitors() -> Vec<MonitorInfo> {
        unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
            let found = unsafe { &mut *(found.0 as *mut Vec<HMONITOR>) };
            found.push(monitor);
            BOOL(1)
        }
        let mut found: Vec<HMONITOR> = Vec::new();
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(visit), LPARAM(&mut found as *mut Vec<HMONITOR> as isize)) };
        found.into_iter().filter_map(monitor_info).collect()
    }

    pub fn virtual_screen() -> Rect {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            Rect::new(x, y, x + w, y + h)
        }
    }

    /// "Advanced color" (HDR) state of each active monitor, keyed by GDI name.
    pub fn advanced_color_by_device() -> HashMap<String, bool> {
        let mut out = HashMap::new();
        unsafe {
            let (mut n_paths, mut n_modes) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, &mut n_modes).is_err() {
                return out;
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
            if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, paths.as_mut_ptr(), &mut n_modes, modes.as_mut_ptr(), None).is_err()
            {
                return out;
            }
            paths.truncate(n_paths as usize);
            for path in &paths {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
                source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
                source.header.adapterId = path.sourceInfo.adapterId;
                source.header.id = path.sourceInfo.id;
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                    continue;
                }
                let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
                color.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
                color.header.size = std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
                color.header.adapterId = path.targetInfo.adapterId;
                color.header.id = path.targetInfo.id;
                if DisplayConfigGetDeviceInfo(&mut color.header) != 0 {
                    continue;
                }
                // Bit 1 of the bit field: advancedColorEnabled.
                let enabled = (color.Anonymous.value >> 1) & 1 == 1;
                let name = String::from_utf16_lossy(&source.viewGdiDeviceName).trim_end_matches('\0').to_owned();
                out.insert(name, enabled);
            }
        }
        out
    }
}

#[cfg(windows)]
pub use imp::{advanced_color_by_device, monitor_at, monitors, virtual_screen};

#[cfg(windows)]
pub(crate) use imp::{monitor_info, rect as rect_from_win32};
