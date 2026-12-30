//! Text on the clipboard.

use crate::win::wide;
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::*, System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT}};

/// Another program may hold the clipboard for a moment.
fn opened(h: HWND) -> bool {
    (0..8).any(|i| unsafe {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        OpenClipboard(h) != 0
    })
}

pub fn has_text() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) != 0 }
}

pub fn text(h: HWND) -> Option<String> {
    if !opened(h) {
        return None;
    }
    unsafe {
        let data = GetClipboardData(CF_UNICODETEXT as u32);
        let p = if data.is_null() { null_mut() } else { GlobalLock(data) as *const u16 };
        let s = (!p.is_null()).then(|| {
            let most = GlobalSize(data) / 2;
            let units = std::slice::from_raw_parts(p, most);
            let s = String::from_utf16_lossy(&units[..units.iter().position(|u| *u == 0).unwrap_or(most)]);
            GlobalUnlock(data);
            s
        });
        CloseClipboard();
        s
    }
}

pub fn set(h: HWND, s: &str) -> bool {
    let units = wide(s);
    if !opened(h) {
        return false;
    }
    unsafe {
        EmptyClipboard();
        let data = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
        let p = if data.is_null() { null_mut() } else { GlobalLock(data) as *mut u16 };
        let mut ok = !p.is_null();
        if ok {
            p.copy_from_nonoverlapping(units.as_ptr(), units.len());
            GlobalUnlock(data);
            // From here on it belongs to the clipboard.
            ok = !SetClipboardData(CF_UNICODETEXT as u32, data).is_null();
        }
        if !ok && !data.is_null() {
            GlobalFree(data);
        }
        CloseClipboard();
        ok
    }
}
