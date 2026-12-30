//! The right-click menu.

use crate::{
    app,
    float::{self, Float, Panel},
    geom::Rect,
    gfx::{self, Align, Icon},
    screen,
    ui::{self, Glow, Sheet, HAIR, SOFT, WHITE},
    win,
};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub struct Entry {
    icon: Icon,
    text: String,
    /// The keys that do the same, or nothing.
    keys: &'static str,
    /// Starts a new group.
    split: bool,
    /// Runs after the menu has gone.
    act: Option<Box<dyn FnOnce()>>,
}

impl Entry {
    pub fn new(icon: Icon, text: impl Into<String>, act: impl FnOnce() + 'static) -> Self {
        Self { icon, text: text.into(), keys: "", split: false, act: Some(Box::new(act)) }
    }
    pub fn keys(mut self, k: &'static str) -> Self {
        self.keys = k;
        self
    }
    pub fn split(mut self) -> Self {
        self.split = true;
        self
    }
}

struct State {
    f: Float,
    k: f32,
    list: Vec<Entry>,
    rows: Vec<Rect>,
    on: Option<usize>,
    glow: Glow,
}

thread_local!(static OPEN: Cell<HWND> = const { Cell::new(null_mut()) });

pub fn is_open() -> bool {
    !OPEN.get().is_null()
}

fn layout(list: &[Entry], k: f32) -> ((i32, i32), Vec<Rect>) {
    let u = |v: f32| (v * k).round() as i32;
    let wide = list.iter().map(|e| {
        let keys = if e.keys.is_empty() { 0. } else { gfx::width(e.keys, 12. * k, false) + 28. * k };
        (gfx::width(&e.text, 13. * k, false) + keys).ceil() as i32
    });
    let w = wide.max().unwrap_or(0) + u(64.);
    let mut y = u(6.);
    let rows = list.iter().enumerate().map(|(i, e)| {
        if e.split && i > 0 {
            y += u(11.);
        }
        let r = Rect::xywh(u(6.), y, w - u(12.), u(36.));
        y = r.b;
        r
    }).collect();
    ((w, y + u(6.)), rows)
}

/// Opens at the cursor.
pub fn open(list: Vec<Entry>) {
    close();
    let p = win::cursor();
    let m = screen::monitor_at(p);
    let (size, rows) = layout(&list, m.scale);
    // Grows away from the nearer screen edge, so it never covers the cursor.
    let up = p.1 > (m.rect.t + m.rect.b) / 2;
    let left = p.0 + size.0 > m.rect.r;
    let r = Rect::xywh(if left { p.0 - size.0 } else { p.0 }, if up { p.1 - size.1 - 6 } else { p.1 + 6 }, size.0, size.1);
    let r = r.keep_in(&win::work_area(p).grow(-(8. * m.scale) as i32));
    let f = Float::new(r, float::glass(r, 14. * m.scale, m.scale), if up { 8. } else { -8. } * m.scale, 0.16);
    let s = State { f, k: m.scale, list, rows, on: None, glow: Glow::default() };
    let h = win::create("LyricStatusMenu", "Menu", proc_, float::STYLE, WS_POPUP, r, s);
    if h.is_null() {
        return;
    }
    OPEN.set(h);
    present(h);
    unsafe {
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(h);
    }
}

pub fn close() {
    let h = OPEN.replace(null_mut());
    if !h.is_null() {
        unsafe { DestroyWindow(h) };
        app::rest_soon();
    }
}

impl Panel for State {
    fn float(&mut self) -> &mut Float {
        &mut self.f
    }

    fn paint(&self, s: &mut Sheet) {
        let (k, r) = (self.k, Rect::new(0, 0, self.f.rect.w(), self.f.rect.h()));
        let u = |v: f32| (v * k).round() as i32;
        s.draw(|c| {
            self.glow.draw(c, r, 9. * k);
            for (i, (e, row)) in self.list.iter().zip(&self.rows).enumerate() {
                if e.split && i > 0 {
                    let y = row.t - u(6.);
                    c.fill(Rect::new(u(14.), y, r.r - u(14.), y + 1), HAIR);
                }
                let mid = (row.t + row.b) / 2;
                let color = ui::mix(SOFT, 0xFFFF_FFFF, self.glow.level(*row));
                c.icon(e.icon, row.l as f32 + 9. * k, mid as f32 - 9. * k, 18. * k, color);
                c.label(&e.text, Rect::new(row.l + u(38.), row.t, row.r, row.b), 13. * k, false, WHITE, Align::Left);
                c.label(e.keys, Rect::new(row.l, row.t, row.r - u(11.), row.b), 12. * k, false, 0x80FF_FFFF, Align::Right);
            }
        });
    }
}

fn present(h: HWND) {
    let Some(s) = (unsafe { win::state::<State>(h) }) else { return };
    s.glow.aim(s.on.map(|i| (s.rows[i], true)), 15. * s.k, ui::motion());
    let parts = s.glow.step(ui::now(), &s.rows);
    s.f.touch(parts);
    let more = s.glow.moving();
    if float::present(s, h, more) {
        close();
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = win::state::<State>(h) else {
        return DefWindowProcW(h, msg, w, l);
    };
    let n = s.list.len();
    let mut chosen = None;
    match msg {
        WM_NCHITTEST => return s.f.hit(l),
        win::WM_FRAME => s.f.frame(),
        WM_MOUSEMOVE => {
            let p = s.f.local(l);
            win::watch_leave(h);
            let on = s.rows.iter().position(|r| r.has(p));
            if on != s.on {
                s.on = on;
                s.f.ask(h);
            }
            return 0;
        }
        WM_MOUSELEAVE => s.on = None,
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let p = s.f.local(l);
            chosen = s.rows.iter().position(|r| r.has(p));
        }
        WM_KEYDOWN => match w as u16 {
            VK_ESCAPE => {
                close();
                return 0;
            }
            VK_DOWN | VK_TAB => s.on = Some(s.on.map_or(0, |i| (i + 1) % n)),
            VK_UP => s.on = Some(s.on.map_or(n - 1, |i| (i + n - 1) % n)),
            VK_RETURN | VK_SPACE => chosen = s.on,
            _ => return 0,
        },
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), if s.on.is_some() { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        // Clicking anywhere else closes it.
        WM_ACTIVATE if w as u16 as u32 == WA_INACTIVE => {
            if !s.f.leaving() {
                s.f.leave();
            }
        }
        WM_NCDESTROY => {
            drop(win::take::<State>(h));
            return 0;
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    if let Some(i) = chosen {
        if let Some(act) = s.list[i].act.take() {
            close();
            act();
        }
        return 0;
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
        let list = vec![
            Entry::new(Icon::Cut, "Cut", || {}).keys("Ctrl+X"),
            Entry::new(Icon::Copy, "Copy", || {}).keys("Ctrl+C"),
            Entry::new(Icon::Paste, "Paste", || {}).keys("Ctrl+V"),
            Entry::new(Icon::All, "Select all", || {}).keys("Ctrl+A").split(),
            Entry::new(Icon::Power, "Quit Lyric Status", || {}).split(),
        ];
        let (size, rows) = layout(&list, 1.);
        assert!(rows.windows(2).all(|w| w[1].t >= w[0].b) && rows.last().unwrap().b < size.1);
        let r = Rect::xywh(60, 60, size.0, size.1);
        let mut s = State { f: Float::new(r, float::glass(r, 14., 1.), 0., 0.), k: 1., list, rows, on: None, glow: Glow::default() };
        s.glow.aim(Some((s.rows[1], true)), 15., false);
        pixels::look(&pixels::on_desk(&float::picture(&mut s)), "menu");
        // On to the next row, then far away before that has finished, then off.
        let mut now = 1.;
        for to in [Some(2), Some(0), Some(4), Some(1), None] {
            s.glow.aim(to.map(|i| (s.rows[i], true)), 15., true);
            for _ in 0..12 {
                now += 0.004;
                let parts = s.glow.step(now, &s.rows);
                s.f.touch(parts);
                float::same_as_whole(&mut s);
            }
        }
    }
}
