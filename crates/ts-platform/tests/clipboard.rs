//! Runs in its own process, on a window station of its own: each one has its
//! clipboard, so the clipboard of the user is not touched.
#![cfg(windows)]

use windows::Win32::Foundation::{GENERIC_ALL, HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation};
use windows::core::PCWSTR;

fn text() -> String {
    unsafe {
        OpenClipboard(None).unwrap();
        let memory = HGLOBAL(GetClipboardData(13).unwrap().0);
        let start = GlobalLock(memory).cast::<u16>().cast_const();
        let text = PCWSTR(start).to_string().unwrap();
        let _ = GlobalUnlock(memory);
        CloseClipboard().unwrap();
        text
    }
}

#[test]
fn text_is_replaced() {
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, GENERIC_ALL.0, None).expect("window station");
        SetProcessWindowStation(station).expect("switch to the test window station");
    }
    ts_platform::clipboard::set_text("49200").unwrap();
    assert_eq!(text(), "49200");
    ts_platform::clipboard::set_text("é ₽").unwrap();
    assert_eq!(text(), "é ₽");
}
