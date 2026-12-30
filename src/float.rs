//! A glass panel floating over the desktop: fades in, fades out, casts a shadow.

use crate::{geom::Rect, pixels::Image, screen::{self, Surface}, ui::{self, Anim, Sheet, Sprite}, win};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub const STYLE: u32 = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;

pub struct Float {
    /// The panel on the screen, without its shadow.
    pub rect: Rect,
    /// How many pixels it travels while appearing. Negative comes from above.
    travel: f32,
    show: Anim,
    /// The empty panel with its shadow.
    pub blank: Sprite,
    /// The panel as it is on screen, and the parts of it that are out of date.
    pic: Option<Surface>,
    stale: bool,
    dirty: Vec<Rect>,
    leaving: bool,
    asked: bool,
    /// Which part of the picture has changed, and where and how solid it was last.
    news: Rect,
    last: (i32, i32, u8),
}

/// A window that is one floating panel.
pub trait Panel {
    fn float(&mut self) -> &mut Float;
    /// Draws the contents onto the empty panel. Only `s.area` is needed.
    fn paint(&self, s: &mut Sheet);
}

impl Float {
    pub fn new(rect: Rect, blank: Sprite, travel: f32, secs: f64) -> Self {
        let show = if ui::motion() { Anim::play(0., 1., ui::now(), secs) } else { Anim::still(1.) };
        Self { rect, travel, show, blank, pic: None, stale: true, dirty: vec![], leaving: false, asked: false, news: Rect::default(), last: (0, 0, 0) }
    }
    /// All of the picture is out of date.
    pub fn stale(&mut self) {
        self.stale = true;
    }
    /// These parts of it are.
    pub fn touch(&mut self, parts: impl IntoIterator<Item = Rect>) {
        self.dirty.extend(parts);
    }
    /// A mouse position within the window, counted from the panel's corner.
    pub fn local(&self, l: LPARAM) -> (i32, i32) {
        let p = win::point(l);
        (p.0 + self.blank.at.l, p.1 + self.blank.at.t)
    }
    /// The window was dragged to this place.
    pub fn moved(&mut self, to: (i32, i32)) {
        let at = self.blank.at;
        self.rect = Rect::xywh(to.0 - at.l, to.1 - at.t, self.rect.w(), self.rect.h());
    }
    /// The shadow lets clicks through to whatever is under it.
    pub fn hit(&self, l: LPARAM) -> LRESULT {
        if self.rect.has(win::point(l)) { HTCLIENT as LRESULT } else { HTTRANSPARENT as LRESULT }
    }
    /// Cancels a goodbye that has already begun.
    pub fn stay(&mut self) {
        if self.leaving {
            self.leaving = false;
            self.show.go(1., ui::now(), 0.12);
        }
    }
    pub fn leave(&mut self) {
        self.leaving = true;
        self.show.go(0., ui::now(), if ui::motion() { 0.16 } else { 0. });
    }
    pub fn leaving(&self) -> bool {
        self.leaving
    }
    pub fn frame(&mut self) {
        self.asked = false;
    }
    /// Draws again with the next screen refresh, however often this is called.
    pub fn ask(&mut self, h: HWND) {
        if !self.asked {
            self.asked = true;
            win::next_frame(h);
        }
    }
    /// Puts the picture on screen, as far as it has faded in by now.
    fn put(&mut self, h: HWND, more: bool) -> bool {
        let Some(surf) = &self.pic else { return self.leaving };
        let at = self.blank.at;
        let now = ui::now();
        let t = self.show.at(now);
        let rise = if self.leaving { 0 } else { ((1. - t) * self.travel).round() as i32 };
        let pos = POINT { x: self.rect.l + at.l, y: self.rect.t + at.t + rise };
        let (size, zero) = (SIZE { cx: surf.w, cy: surf.h }, POINT { x: 0, y: 0 });
        // Minimized: nothing to show, but it can still be closed.
        if unsafe { IsIconic(h) } != 0 {
            return self.leaving;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (t * 255.) as u8, AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let same = self.last == (pos.x, pos.y, blend.SourceConstantAlpha);
        let news = std::mem::take(&mut self.news);
        if !same || !news.empty() {
            self.last = (pos.x, pos.y, blend.SourceConstantAlpha);
            let news = RECT { left: news.l, top: news.t, right: news.r, bottom: news.b };
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: std::ptr::null_mut(),
                pptDst: &pos,
                psize: &size,
                hdcSrc: surf.dc,
                pptSrc: &zero,
                crKey: 0,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                // Windows only has to look at what is new.
                prcDirty: if same { &news } else { std::ptr::null() },
            };
            unsafe { UpdateLayeredWindowIndirect(h, &info) };
        }
        let busy = self.show.busy(now) || more;
        let gone = self.leaving && !self.show.busy(now);
        if busy {
            self.ask(h);
        }
        gone
    }
}

/// Puts the panel on screen as it should look now. `more` keeps frames coming for
/// motion inside it. True once it has faded away.
pub fn present(p: &mut dyn Panel, h: HWND, more: bool) -> bool {
    paint(p);
    p.float().put(h, more)
}

/// Draws again whatever is out of date.
pub fn paint(p: &mut dyn Panel) {
    let f = p.float();
    let mut parts = std::mem::take(&mut f.dirty);
    if f.stale {
        parts = vec![f.blank.at];
    }
    if parts.is_empty() {
        return;
    }
    let (w, h) = (f.blank.img.w, f.blank.img.h);
    let Some(mut pic) = f.pic.take().filter(|s| (s.w, s.h) == (w, h)).or_else(|| Surface::new(w, h)) else { return };
    f.stale = false;
    let blank = std::mem::take(&mut f.blank);
    let at = blank.at;
    for area in parts.iter().map(|a| a.and(&at)).filter(|a| !a.empty()) {
        let px = pic.pixels_mut();
        for y in area.t..area.b {
            let row = ((y - at.t) * w) as usize;
            let row = row + (area.l - at.l) as usize..row + (area.r - at.l) as usize;
            px[row.clone()].copy_from_slice(&blank.img.px[row]);
        }
        p.paint(&mut Sheet { px, at, area });
        let f = p.float();
        f.news = f.news.or(&area.shift(-at.l, -at.t));
    }
    let f = p.float();
    (f.blank, f.pic) = (blank, Some(pic));
}

/// An empty panel at `r`, its glass cut from the screen as it is now.
pub fn glass(r: Rect, radius: f32, k: f32) -> Sprite {
    let edge = r.grow(48);
    let fill = match screen::peek(edge) {
        Some(i) => ui::glass(&i.px, i.w, i.h, r.shift(-edge.l, -edge.t)),
        None => Image { w: r.w(), h: r.h(), px: vec![ui::INK; (r.w() * r.h()).max(0) as usize] },
    };
    ui::blank(r.shift(-r.l, -r.t), radius, k, 1., &fill)
}

/// The whole panel as a picture, for tests.
#[cfg(test)]
pub fn picture(p: &mut dyn Panel) -> Sprite {
    paint(p);
    let f = p.float();
    Sprite { at: f.blank.at, img: Image { w: f.blank.img.w, h: f.blank.img.h, px: f.pic.as_ref().unwrap().pixels().to_vec() } }
}

/// Checks that drawing only the changed parts leaves the same picture as drawing it all.
#[cfg(test)]
pub fn same_as_whole(p: &mut dyn Panel) {
    let parts = picture(p);
    p.float().stale();
    let whole = picture(p);
    let wrong = parts.img.px.iter().zip(&whole.img.px).filter(|(a, b)| a != b).count();
    assert_eq!(wrong, 0, "pixels left out of date");
}
