//! Monitors, and pictures Windows can draw from.

use crate::{geom::Rect, pixels::Image};
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use windows_sys::{
    core::BOOL,
    Win32::{Foundation::{LPARAM, RECT}, Graphics::Gdi::*, UI::HiDpi::*},
};

/// A picture GDI can draw to and from, whose pixels we can also touch directly.
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px: *mut c_void = null_mut();
            let bmp = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut px, null_mut(), 0);
            if bmp.is_null() || px.is_null() {
                return None;
            }
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                DeleteObject(bmp);
                return None;
            }
            let old = SelectObject(dc, bmp);
            Some(Self { dc, bmp, old, px: px.cast(), w, h })
        }
    }
    pub fn pixels(&self) -> &[u32] {
        unsafe { std::slice::from_raw_parts(self.px, self.w as usize * self.h as usize) }
    }
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.px, self.w as usize * self.h as usize) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteDC(self.dc);
            DeleteObject(self.bmp);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub rect: Rect,
    /// 1.0 at 100% scaling.
    pub scale: f32,
}

unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
    let mut i: MONITORINFO = std::mem::zeroed();
    i.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(m, &mut i) != 0 {
        let (mut x, mut y) = (96, 96);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let r = i.rcMonitor;
        (*(out as *mut Vec<Monitor>)).push(Monitor { rect: Rect::new(r.left, r.top, r.right, r.bottom), scale: x as f32 / 96.0 });
    }
    1
}

/// The monitor at `p`, or else the first one.
pub fn monitor_at(p: (i32, i32)) -> Monitor {
    let mut v: Vec<Monitor> = vec![];
    unsafe { EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(add), (&raw mut v) as LPARAM) };
    v.iter().find(|m| m.rect.has(p)).or(v.first()).copied().unwrap_or(Monitor { rect: Rect::new(0, 0, 1280, 720), scale: 1. })
}

/// A copy of part of the screen as it is now, in screen coordinates.
pub fn peek(r: Rect) -> Option<Image> {
    if cfg!(test) {
        // What is on somebody's screen has no place in a test.
        return None;
    }
    let surf = Surface::new(r.w(), r.h())?;
    unsafe {
        let dc = GetDC(null_mut());
        BitBlt(surf.dc, 0, 0, r.w(), r.h(), dc, r.l, r.t, SRCCOPY);
        GdiFlush();
        ReleaseDC(null_mut(), dc);
    }
    Some(Image { w: r.w(), h: r.h(), px: surf.pixels().to_vec() })
}
