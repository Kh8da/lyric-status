//! The current user's part of the registry. Nothing here touches anything else.

use crate::win::wide;
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::*;

pub fn text(path: &str, name: &str) -> Option<String> {
    let mut b = [0u16; 2048];
    let mut n = size_of_val(&b) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(path).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr().cast(), &mut n)
    };
    (r == 0).then(|| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]))
}

pub fn set_text(path: &str, name: &str, v: &str) -> bool {
    let v = wide(v);
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(path).as_ptr(), wide(name).as_ptr(), REG_SZ, v.as_ptr().cast(), v.len() as u32 * 2) == 0 }
}

pub fn set_number(path: &str, name: &str, v: u32) -> bool {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(path).as_ptr(), wide(name).as_ptr(), REG_DWORD, (&raw const v).cast(), 4) == 0 }
}

pub fn remove(path: &str, name: &str) -> bool {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(path).as_ptr(), wide(name).as_ptr()) == 0 }
}

/// Removes a key that has no keys below it.
pub fn remove_key(path: &str) -> bool {
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr()) == 0 }
}
