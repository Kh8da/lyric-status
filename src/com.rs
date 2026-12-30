//! Just enough COM to write a shortcut.

use crate::win::wide;
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::{
    core::GUID,
    Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

/// An interface pointer, released when dropped.
pub struct Com(*mut c_void);

impl Com {
    /// # Safety
    /// `p` must be null or an interface pointer whose reference is handed over.
    pub unsafe fn own(p: *mut c_void) -> Option<Self> {
        (!p.is_null()).then_some(Self(p))
    }
    pub fn create(class: u128, id: u128) -> Option<Self> {
        let mut p = null_mut();
        unsafe {
            CoCreateInstance(&GUID::from_u128(class), null_mut(), CLSCTX_INPROC_SERVER, &GUID::from_u128(id), &mut p);
            Self::own(p)
        }
    }
    pub fn cast(&self, id: u128) -> Option<Self> {
        let mut p = null_mut();
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = self.method(0);
            f(self.0, &GUID::from_u128(id), &mut p);
            Self::own(p)
        }
    }
    pub fn ptr(&self) -> *mut c_void {
        self.0
    }
    /// The method at `i` in the interface's table.
    ///
    /// # Safety
    /// `F` must be that method's exact type.
    pub unsafe fn method<F: Copy>(&self, i: usize) -> F {
        let table = *(self.0 as *const *const *const c_void);
        std::mem::transmute_copy(&*table.add(i))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;

pub fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// Writes a shortcut at `at` that opens `exe`.
pub fn shortcut(at: &Path, exe: &Path, about: &str) -> bool {
    let make = || unsafe {
        let l = Com::create(0x00021401_0000_0000_C000_000000000046, 0x000214F9_0000_0000_C000_000000000046)?;
        let (describe, folder, path): (SetText, SetText, SetText) = (l.method(7), l.method(9), l.method(20));
        describe(l.ptr(), wide(about).as_ptr());
        folder(l.ptr(), wide_path(exe.parent()?).as_ptr());
        if path(l.ptr(), wide_path(exe).as_ptr()) < 0 {
            return None;
        }
        let file = l.cast(0x0000010B_0000_0000_C000_000000000046)?;
        let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 = file.method(6);
        (save(file.ptr(), wide_path(at).as_ptr(), 1) >= 0).then_some(())
    };
    make().is_some()
}
