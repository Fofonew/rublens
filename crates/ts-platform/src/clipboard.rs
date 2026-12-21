//! Text put on the clipboard.

use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

/// `CF_UNICODETEXT`.
const UNICODE_TEXT: u32 = 13;

/// Replaces the content of the clipboard. Another application may hold it for
/// a moment (the game just handled the same Ctrl+C): a few tries.
pub fn set_text(text: &str) -> Result<(), String> {
    let mut opened = unsafe { OpenClipboard(None) };
    for _ in 0..10 {
        if opened.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        opened = unsafe { OpenClipboard(None) };
    }
    opened.map_err(|e| format!("clipboard in use: {e}"))?;
    let result = unsafe { fill(text) };
    unsafe {
        let _ = CloseClipboard();
    }
    result.map_err(|e| e.to_string())
}

/// # Safety
/// The clipboard must be open.
unsafe fn fill(text: &str) -> windows::core::Result<()> {
    let utf16: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        EmptyClipboard()?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, utf16.len() * 2)?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), target.cast(), utf16.len());
        let _ = GlobalUnlock(memory);
        // Windows owns the memory once this succeeds.
        if let Err(e) = SetClipboardData(UNICODE_TEXT, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(e);
        }
    }
    Ok(())
}
