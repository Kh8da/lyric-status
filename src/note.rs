//! Small panels near the tray: notices, and what is playing while the mouse
//! rests on the icon.

use crate::{
    app,
    float::{self, Float, Panel},
    geom::Rect,
    gfx::{self, Align},
    pixels::Image,
    screen,
    ui::{Sheet, SOFT, WHITE},
    win,
};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, WindowsAndMessaging::*},
};

const WAIT: usize = 1;

#[derive(Clone, PartialEq)]
pub struct Playing {
    pub cover: Option<Image>,
    pub title: String,
    pub artist: String,
    pub line: String,
}

enum What {
    Notice(String),
    Song(Playing),
}

struct State {
    f: Float,
    k: f32,
    what: What,
}

thread_local!(static OPEN: Cell<HWND> = const { Cell::new(null_mut()) });

pub fn is_open() -> bool {
    !OPEN.get().is_null()
}

fn close() {
    let h = OPEN.replace(null_mut());
    if !h.is_null() {
        unsafe { DestroyWindow(h) };
        app::rest_soon();
    }
}

/// Says something in the corner of the screen for a few seconds.
pub fn show(text: &str) {
    // The main monitor always starts at the origin; that is where the tray is.
    let k = screen::monitor_at((0, 0)).scale;
    let u = |v: f32| (v * k).round() as i32;
    let room = u(290.);
    let wide = (gfx::width(text, 13. * k, false).ceil() as i32 + 1).min(room);
    let (w, h) = (wide + u(78.), (gfx::height(text, 13. * k, false, wide).ceil() as i32 + u(30.)).max(u(60.)));
    let area = win::work_area((0, 0));
    open(What::Notice(text.into()), Rect::xywh(area.r - w - u(18.), area.b - h - u(18.), w, h), k);
}

/// Shows the song next to the tray icon at `icon`, or changes what is shown.
pub fn playing(p: Playing, icon: Rect) {
    if let Some(s) = unsafe { win::state::<State>(OPEN.get()) } {
        match &mut s.what {
            What::Notice(_) => return,
            What::Song(old) => {
                if *old != p {
                    *old = p;
                    s.f.stale();
                    present(OPEN.get());
                }
                return;
            }
        }
    }
    let mid = ((icon.l + icon.r) / 2, (icon.t + icon.b) / 2);
    let k = screen::monitor_at(mid).scale;
    let u = |v: f32| (v * k).round() as i32;
    let area = win::work_area(mid);
    let (w, h, gap) = (u(300.), u(74.), u(12.));
    let y = if mid.1 > (area.t + area.b) / 2 { icon.t.min(area.b) - h - gap } else { icon.b.max(area.t) + gap };
    open(What::Song(p), Rect::xywh(mid.0 - w / 2, y, w, h).keep_in(&area.grow(-gap)), k);
}

/// Changes the line on the song's panel, if that is open.
pub fn sing(p: impl FnOnce() -> Playing) {
    if unsafe { win::state::<State>(OPEN.get()) }.is_some_and(|s| matches!(s.what, What::Song(_))) {
        playing(p(), Rect::default());
    }
}

/// The mouse has left the icon.
pub fn stop_playing() {
    let h = OPEN.get();
    if let Some(s) = unsafe { win::state::<State>(h) }.filter(|s| matches!(s.what, What::Song(_))) {
        s.f.leave();
        present(h);
    }
}

fn open(what: What, r: Rect, k: f32) {
    close();
    let notice = matches!(what, What::Notice(_));
    let f = Float::new(r, float::glass(r, 15. * k, k), if notice { 14. } else { 6. } * k, if notice { 0.28 } else { 0.18 });
    let h = win::create("LyricStatusNote", "Lyric Status", proc_, float::STYLE | WS_EX_NOACTIVATE, WS_POPUP, r, State { f, k, what });
    if h.is_null() {
        return;
    }
    OPEN.set(h);
    present(h);
    unsafe {
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        if notice {
            SetTimer(h, WAIT, 6000, None);
        }
    }
}

impl Panel for State {
    fn float(&mut self) -> &mut Float {
        &mut self.f
    }

    fn paint(&self, s: &mut Sheet) {
        let (k, r) = (self.k, Rect::new(0, 0, self.f.rect.w(), self.f.rect.h()));
        let u = |v: f32| (v * k).round() as i32;
        s.draw(|c| match &self.what {
            What::Notice(text) => {
                gfx::logo(c, Rect::xywh(u(14.), (r.b - u(32.)) / 2, u(32.), u(32.)), 1., 0.);
                let room = Rect::new(u(60.), 0, r.r - u(18.), r.b);
                let h = gfx::height(text, 13. * k, false, room.w()).ceil() as i32;
                c.paragraph(text, Rect { t: (r.b - h) / 2, ..room }, 13. * k, false, WHITE, Align::Left);
            }
            What::Song(p) => {
                let at = Rect::xywh(u(12.), u(12.), u(50.), u(50.));
                match &p.cover {
                    Some(i) => c.round_image(at, 9. * k, &i.fitted(at.w(), at.h()), 1.),
                    None => gfx::logo(c, at, 1., 0.),
                }
                let line = |y: f32, h: f32| Rect::new(u(74.), u(y), r.r - u(14.), u(y + h));
                c.label(&p.title, line(11., 19.), 13.5 * k, true, WHITE, Align::Left);
                c.label(&p.artist, line(29., 17.), 12. * k, false, SOFT, Align::Left);
                c.label(&p.line, line(46., 17.), 12. * k, false, WHITE, Align::Left);
            }
        });
    }
}

fn present(h: HWND) {
    let Some(s) = (unsafe { win::state::<State>(h) }) else { return };
    if float::present(s, h, false) {
        close();
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = win::state::<State>(h) else {
        return DefWindowProcW(h, msg, w, l);
    };
    let notice = matches!(s.what, What::Notice(_));
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_NCHITTEST => return s.f.hit(l),
        win::WM_FRAME => s.f.frame(),
        // Stays while someone is reading it.
        WM_MOUSEMOVE if notice => {
            KillTimer(h, WAIT);
            win::watch_leave(h);
            s.f.stay();
        }
        WM_MOUSELEAVE if notice => {
            SetTimer(h, WAIT, 1500, None);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => s.f.leave(),
        WM_TIMER if w == WAIT => {
            KillTimer(h, WAIT);
            s.f.leave();
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
            return 1;
        }
        WM_NCDESTROY => {
            drop(win::take::<State>(h));
            return 0;
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    present(h);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels;

    #[test]
    fn looks() {
        for (name, what, size) in [
            ("note", What::Notice("That does not look like a Discord token. Copy the token first, then press Paste.".into()), (368, 66)),
            ("hover", What::Song(Playing { cover: None, title: "Paper Lanterns".into(), artist: "Nora Vale".into(), line: "So I hung paper lanterns by the pier, one by one".into() }), (300, 74)),
            ("hover-fa", What::Song(Playing { cover: None, title: "چراغ‌های بندر".into(), artist: "نورا وال".into(), line: "پس کنار آب فانوس کاغذی آویختم".into() }), (300, 74)),
        ] {
            let r = Rect::xywh(60, 60, size.0, size.1);
            let mut s = State { f: Float::new(r, float::glass(r, 15., 1.), 0., 0.), k: 1., what };
            pixels::look(&pixels::on_desk(&float::picture(&mut s)), name);
        }
    }
}
