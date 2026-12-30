//! Small helpers shared by all windows.

use crate::geom::Rect;
use std::{
    ptr::{null, null_mut},
    sync::{mpsc::{channel, Sender}, OnceLock},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmFlush, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Creates a hidden window that owns `state`. Its procedure must call `free`
/// on WM_NCDESTROY.
pub fn create<T>(class: &str, title: &str, proc_: Proc, ex: u32, style: u32, r: Rect, state: T) -> HWND {
    unsafe {
        let name = wide(class);
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc_),
            hInstance: inst,
            hIcon: LoadIconW(inst, 1 as _),
            lpszClassName: name.as_ptr(),
            ..std::mem::zeroed()
        };
        // Fails harmlessly when the class is already registered.
        RegisterClassW(&wc);
        let h = CreateWindowExW(ex, name.as_ptr(), wide(title).as_ptr(), style, r.l, r.t, r.w(), r.h(), null_mut(), null_mut(), inst, null());
        if !h.is_null() {
            SetWindowLongPtrW(h, GWLP_USERDATA, Box::into_raw(Box::new(state)) as isize);
        }
        h
    }
}

/// The state behind a window, or None before it is set and after it is freed.
///
/// # Safety
/// Do not keep the reference across a call that can send messages to `h`.
pub unsafe fn state<'a, T>(h: HWND) -> Option<&'a mut T> {
    (GetWindowLongPtrW(h, GWLP_USERDATA) as *mut T).as_mut()
}

/// Takes the state away from the window, which goes quiet from then on.
///
/// # Safety
/// `T` must be the type given to `create`.
pub unsafe fn take<T>(h: HWND) -> Option<Box<T>> {
    let p = SetWindowLongPtrW(h, GWLP_USERDATA, 0) as *mut T;
    (!p.is_null()).then(|| Box::from_raw(p))
}

pub fn point(l: LPARAM) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn held(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

pub fn scale_of(h: HWND) -> f32 {
    unsafe { GetDpiForWindow(h).max(96) as f32 / 96. }
}

/// Where Tab, or Shift+Tab, goes from `now`.
pub fn next_focus<T: Copy + PartialEq>(ids: &[T], now: Option<T>) -> Option<T> {
    let n = ids.len();
    if n == 0 {
        return None;
    }
    let back = held(VK_SHIFT);
    let i = match now.and_then(|f| ids.iter().position(|i| *i == f)) {
        None => if back { n - 1 } else { 0 },
        Some(i) => if back { (i + n - 1) % n } else { (i + 1) % n },
    };
    Some(ids[i])
}

/// Asks for a message when the mouse leaves the window.
pub fn watch_leave(h: HWND) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
    unsafe { TrackMouseEvent(&mut t) };
}

/// Whether any of the window, which fills `r`, shows between the others.
pub fn in_sight(h: HWND, r: Rect) -> bool {
    const N: i32 = 6;
    let at = |i: i32| POINT { x: r.l + r.w() * (i % N * 2 + 1) / (N * 2), y: r.t + r.h() * (i / N * 2 + 1) / (N * 2) };
    unsafe { IsIconic(h) == 0 && (0..N * N).any(|i| WindowFromPoint(at(i)) == h) }
}

/// The part of the monitor at `p` that the taskbar leaves free.
pub fn work_area(p: (i32, i32)) -> Rect {
    unsafe {
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST), &mut i);
        Rect::new(i.rcWork.left, i.rcWork.top, i.rcWork.right, i.rcWork.bottom)
    }
}

/// Posted by `next_frame`.
pub const WM_FRAME: u32 = WM_APP + 40;

/// Asks the window for another frame once the screen has refreshed. Only used
/// while something is moving, so an idle window costs nothing.
///
/// The waiting is done on a thread of its own. Done here, it would leave no time
/// between two frames, and Windows only looks at the mouse when nothing else is
/// queued: dragging a window would stall for as long as something in it moves.
pub fn next_frame(h: HWND) {
    static ASK: OnceLock<Sender<usize>> = OnceLock::new();
    let ask = ASK.get_or_init(|| {
        let (to, from) = channel::<usize>();
        std::thread::spawn(move || {
            while let Ok(first) = from.recv() {
                unsafe { DwmFlush() };
                // Whoever asked in the meantime gets this frame too.
                let mut all: Vec<usize> = [first].into_iter().chain(from.try_iter()).collect();
                all.sort_unstable();
                all.dedup();
                for h in all {
                    unsafe { PostMessageW(h as HWND, WM_FRAME, 0, 0) };
                }
            }
        });
        to
    });
    let _ = ask.send(h as usize);
}

/// Handles messages until the program should end.
///
/// Windows hands out posted messages, such as `WM_FRAME`, before any mouse
/// movement. Left at that, the cursor would go unnoticed for as long as something
/// is animating, so every other turn goes to the mouse and keyboard first.
pub fn run_messages() {
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        let mut input_first = false;
        loop {
            input_first = !input_first;
            let input = input_first && PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE | PM_QS_INPUT) != 0;
            if !input && GetMessageW(&mut m, null_mut(), 0, 0) <= 0 {
                return;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn always_moving(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_FRAME => next_frame(h),
            WM_NCDESTROY => drop(take::<()>(h)),
            _ => return DefWindowProcW(h, msg, w, l),
        }
        0
    }

    /// While a window is dragged, Windows hands out the messages itself: posted ones
    /// first, then the mouse, then timers. If timers get their turn during an
    /// animation, so does the mouse.
    #[test]
    fn animations_leave_room_for_the_mouse() {
        unsafe {
            let h = create("LyricStatusTest", "", always_moving, 0, WS_POPUP, Rect::xywh(0, 0, 9, 9), ());
            next_frame(h);
            SetTimer(h, 1, 10, None);
            let (start, mut frames, mut turns) = (std::time::Instant::now(), 0, 0);
            let mut m: MSG = std::mem::zeroed();
            while start.elapsed().as_millis() < 1000 && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                match m.message {
                    WM_FRAME => frames += 1,
                    WM_TIMER => turns += 1,
                    _ => {}
                }
                DispatchMessageW(&m);
            }
            DestroyWindow(h);
            println!("{frames} frames, {turns} turns");
            assert!(frames >= 20, "it kept moving: {frames}");
            assert!(turns >= 30, "the rest got its turn: {turns}");
        }
    }
}
