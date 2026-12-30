//! A window that is drawn entirely here: a dark rounded card with a soft shadow,
//! moved by dragging any empty part of it.

use crate::{
    float::Float,
    geom::Rect,
    gfx::{Align, Canvas},
    pixels::Image,
    screen,
    ui::{self, Sprite, WHITE},
    win,
};
use windows_sys::Win32::{Foundation::*, UI::{Input::KeyboardAndMouse::ReleaseCapture, WindowsAndMessaging::*}};

pub const STYLE: u32 = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX;
pub const EX_STYLE: u32 = WS_EX_LAYERED | WS_EX_APPWINDOW;

pub struct Card {
    pub f: Float,
    pub k: f32,
    /// Width and height at 100%.
    size: (f32, f32),
    moving: bool,
    shadow: Sprite,
}

impl Card {
    /// At `place`, where it was before, or centred on the monitor the cursor is on.
    pub fn new(w: f32, h: f32, place: Option<(i32, i32)>) -> Self {
        // Its middle decides the monitor, which may no longer be there.
        let p = place.map_or_else(win::cursor, |p| (p.0 + w as i32 / 2, p.1 + h as i32 / 2));
        let a = win::work_area(p);
        let k = fit(screen::monitor_at(p).scale, (w, h), a);
        let (pw, ph) = ((w * k) as i32, (h * k) as i32);
        let (x, y) = place.unwrap_or(((a.l + a.r - pw) / 2, (a.t + a.b - ph) / 2));
        Self::at(Rect::xywh(x, y, pw, ph).keep_in(&a), k, (w, h))
    }
    pub fn at(r: Rect, k: f32, size: (f32, f32)) -> Self {
        let shadow = shadow(r, k);
        let mut c = Self { f: Float::new(r, Sprite::default(), 14. * k, 0.26), k, size, moving: false, shadow };
        c.back(&backdrop(r.w(), r.h()));
        c
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.f.rect.w(), self.f.rect.h())
    }
    /// Lays another picture under everything.
    pub fn back(&mut self, fill: &Image) {
        let s = self.filled(fill);
        self.lay(s.img);
    }
    /// The empty card with this picture on it.
    pub fn filled(&self, fill: &Image) -> Sprite {
        let mut s = self.shadow.clone();
        ui::fill_in(&mut s, self.bounds(), 18. * self.k, fill);
        s
    }
    /// Uses such an empty card from now on.
    pub fn lay(&mut self, img: Image) {
        self.f.blank = Sprite { at: self.shadow.at, img };
        self.f.stale();
    }
    fn rescale(&mut self, h: HWND) {
        let mid = ((self.f.rect.l + self.f.rect.r) / 2, (self.f.rect.t + self.f.rect.b) / 2);
        let k = fit(win::scale_of(h), self.size, win::work_area(mid));
        if k != self.k {
            let (r, w, t) = (self.f.rect, (self.size.0 * k) as i32, (self.size.1 * k) as i32);
            self.f.rect = Rect::xywh((r.l + r.r - w) / 2, r.t, w, t);
            self.k = k;
            self.shadow = shadow(self.f.rect, k);
            self.back(&backdrop(self.f.rect.w(), self.f.rect.h()));
        }
    }
    /// Handles what every such window has in common. `on` is whether the mouse
    /// is over something that can be clicked.
    pub fn handle(&mut self, h: HWND, msg: u32, l: LPARAM, on: impl Fn(&Self, (i32, i32)) -> bool) -> Option<LRESULT> {
        match msg {
            WM_NCHITTEST => {
                let p = win::point(l);
                if !self.f.rect.has(p) {
                    return Some(HTTRANSPARENT as LRESULT);
                }
                let at = (p.0 - self.f.rect.l, p.1 - self.f.rect.t);
                Some(if on(self, at) { HTCLIENT } else { HTCAPTION } as LRESULT)
            }
            WM_ENTERSIZEMOVE => {
                self.moving = true;
                Some(0)
            }
            WM_MOVE if self.moving => {
                self.f.moved(win::point(l));
                Some(0)
            }
            WM_EXITSIZEMOVE => {
                self.moving = false;
                self.rescale(h);
                Some(0)
            }
            WM_DPICHANGED => {
                if !self.moving {
                    self.rescale(h);
                }
                Some(0)
            }
            // No system menu, and nothing to paint: the picture is handed over whole.
            WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_ERASEBKGND => Some(0),
            WM_SETCURSOR if l as u16 as u32 != HTCLIENT => unsafe {
                SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
                Some(1)
            },
            _ => None,
        }
    }
}

/// The monitor's scale, or a little less where the card would not fit.
fn fit(scale: f32, size: (f32, f32), room: Rect) -> f32 {
    scale.min(room.w() as f32 / (size.0 + 16.)).min(room.h() as f32 / (size.1 + 16.)).max(0.5)
}

/// Shows a finished card window and gives it the keyboard.
pub fn reveal(h: HWND) {
    unsafe {
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
        ReleaseCapture();
    }
}

fn shadow(r: Rect, k: f32) -> Sprite {
    ui::shadow(Rect::new(0, 0, r.w(), r.h()), 18. * k, k, 1.)
}

/// A slight fall of light from the top.
pub fn backdrop(w: i32, h: i32) -> Image {
    let mut px = Vec::with_capacity((w * h) as usize);
    let lit: Vec<f32> = (0..w).map(|x| {
        let side = (x as f32 / w as f32 - 0.5) * 2.;
        1. - side * side * 0.6
    }).collect();
    for y in 0..h {
        let t = 13. * (1. - y as f32 / h as f32).powi(2);
        px.extend(lit.iter().zip(0..).map(|(l, x)| {
            // Alternating grain hides the steps between such close shades.
            let grain = if (x ^ y) & 1 == 0 { 0.5 } else { 0. };
            // The colours are whole numbers, so one sum does for all three.
            ((t * l + grain) as i32 as u32) * 0x1_0101 + 0xFF12_1316
        }));
    }
    Image { w, h, px }
}

// ---- parts that cards share ----

/// A switch; `t` runs from 0, off, to 1, on.
pub fn toggle(c: &Canvas, r: Rect, t: f32, hot: f32, k: f32) {
    let rad = r.h() as f32 / 2.;
    let mix = |a: f32, b: f32| (a + (b - a) * t) as u32;
    let base = 60. + 14. * hot;
    c.round(r, rad, 0xFF00_0000 | mix(base, 245.) << 16 | mix(base + 1., 245.) << 8 | mix(base + 6., 247.), 0);
    c.round_edge(r, rad, 0x1AFF_FFFF, 0x1AFF_FFFF);
    let x = r.l as f32 + rad + (r.w() as f32 - rad * 2.) * t;
    let y = r.t as f32 + rad;
    c.dot(x, y + 0.8 * k, rad - 2.6 * k, 0x4000_0000);
    c.dot(x, y, rad - 3. * k, 0xFF00_0000 | mix(236., 23.) << 16 | mix(236., 24.) << 8 | mix(239., 27.));
}

/// A raised group of rows.
pub fn group(c: &Canvas, r: Rect, k: f32) {
    c.round(r.shift(0, 1), 13. * k, 0x4000_0000, 0);
    c.round(r, 13. * k, 0xFF23_2428, 0);
    c.round_edge(r, 13. * k, 0x24FF_FFFF, 0x0DFF_FFFF);
}

pub fn focus_ring(c: &Canvas, r: Rect, radius: f32, k: f32) {
    c.round(r.grow((3. * k) as i32), radius + 3. * k, 0, 0xE6FF_FFFF);
}

/// The big button, white or quiet.
pub fn big_button(c: &Canvas, text: &str, r: Rect, main: bool, hot: f32, down: bool, k: f32) {
    let r = if down { r.grow(-(k.round() as i32)) } else { r };
    if main {
        c.round(r.shift(0, (2. * k) as i32), 12. * k, 0x4D00_0000, 0);
        c.round(r, 12. * k, ui::mix(0xFFE9_E9ED, 0xFFFF_FFFF, hot), 0);
    } else {
        c.round(r, 12. * k, ui::mix(0x14FF_FFFF, 0x2AFF_FFFF, hot), 0);
        c.round_edge(r, 12. * k, 0x2EFF_FFFF, 0x12FF_FFFF);
    }
    c.label(text, r, 14. * k, true, if main { ui::INK } else { WHITE }, Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_shrink_to_fit_small_screens() {
        let size = (860., 656.);
        assert_eq!(fit(1.5, size, Rect::new(0, 0, 1920, 1032)), 1.5);
        for (scale, w, h) in [(2., 1920, 1032), (1., 1024, 600), (1.75, 1920, 1140)] {
            let k = fit(scale, size, Rect::new(0, 0, w, h));
            assert!(size.0 * k <= w as f32 && size.1 * k <= h as f32, "{k}");
        }
    }
}
