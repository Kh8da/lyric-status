//! The look: frosted glass panels, soft shadows and short, quick motion.

use crate::{
    geom::Rect,
    gfx::{Align, Canvas},
    pixels::Image,
};
use std::{sync::OnceLock, time::Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};

pub const INK: u32 = 0xFF17_181B;
pub const WHITE: u32 = 0xFFF5_F5F7;
/// Secondary text and icons; see-through, so it suits any glass.
pub const SOFT: u32 = 0xB4FF_FFFF;
pub const HOVER: u32 = 0x1CFF_FFFF;
pub const HAIR: u32 = 0x1FFF_FFFF;

// ---- motion ----

/// Seconds on a steady clock.
pub fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// False when Windows is set to show no animations.
pub fn motion() -> bool {
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

/// A value on its way somewhere. It can be sent elsewhere at any moment and
/// carries on from where it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Anim {
    from: f32,
    to: f32,
    start: f64,
    len: f64,
    /// Sets off gently too, for things that travel rather than appear.
    glide: bool,
}

impl Anim {
    pub fn still(v: f32) -> Self {
        Self { from: v, to: v, start: 0., len: 0., glide: false }
    }
    /// Like `still`, for something that will glide.
    pub fn gliding(v: f32) -> Self {
        Self { glide: true, ..Self::still(v) }
    }
    pub fn at(&self, now: f64) -> f32 {
        if !self.busy(now) {
            return self.to;
        }
        let t = ((now - self.start) / self.len).clamp(0., 1.) as f32;
        let done = if self.glide {
            // The path of a weight on a spring with just enough friction not to swing.
            let f = |t: f32| 1. - (1. + 7.5 * t) * (-7.5 * t).exp();
            f(t) / f(1.)
        } else {
            // Leaves fast and settles gently.
            1. - (1. - t).powi(4)
        };
        self.from + (self.to - self.from) * done
    }
    pub fn busy(&self, now: f64) -> bool {
        self.len > 0. && now < self.start + self.len
    }
    pub fn go(&mut self, to: f32, now: f64, len: f64) {
        if to != self.to {
            *self = Self { from: self.at(now), to, start: now, len, ..*self };
        }
    }
    pub fn play(from: f32, to: f32, now: f64, len: f64) -> Self {
        Self { from, to, start: now, len, glide: false }
    }
}

/// Something pulled towards a place, like a weight on a spring.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    /// `response` is roughly how long it takes; `damping` under 1 overshoots a little.
    pub fn step(&mut self, to: f32, dt: f32, response: f32, damping: f32) {
        let w = std::f32::consts::TAU / response;
        // Small fixed steps keep it stable however long the frame took.
        let n = (dt / 0.002).ceil().max(1.);
        let d = dt / n;
        for _ in 0..n as i32 {
            self.v += (w * w * (to - self.x) - 2. * damping * w * self.v) * d;
            self.x += self.v * d;
        }
    }
    /// Lands exactly once it is as good as there.
    pub fn land(&mut self, to: f32) {
        if self.resting(to) {
            *self = Self { x: to, v: 0. };
        }
    }
    pub fn resting(&self, to: f32) -> bool {
        (self.x - to).abs() < 0.4 && self.v.abs() < 6.
    }
}

/// How far a slider has swollen under the mouse, from 0 to 1. It goes both ways without
/// a jolt, and can turn around at any moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Swell {
    s: Spring,
    clock: f64,
}

impl Swell {
    pub fn at(&self) -> f32 {
        self.s.x.clamp(0., 1.)
    }
    /// Moves it along. True when it looks different now.
    pub fn step(&mut self, on: bool, now: f64, motion: bool) -> bool {
        let (to, was) = (on as u8 as f32, self.at());
        if self.rests(on) {
            return false;
        }
        // After a rest the first step is a short one.
        let dt = if self.clock > 0. { (now - self.clock).clamp(0., 0.034) as f32 } else { 0.004 };
        self.clock = now;
        // It comes at once and takes a little more time to go.
        self.s.step(to, dt, if on { 0.24 } else { 0.36 }, 1.);
        if !motion || (self.s.x - to).abs() < 0.002 && self.s.v.abs() < 0.05 {
            (self.s, self.clock) = (Spring { x: to, v: 0. }, 0.);
        }
        self.at() != was
    }
    pub fn rests(&self, on: bool) -> bool {
        self.s.x == on as u8 as f32 && self.s.v == 0.
    }
}

/// Where a slider's bar is drawn: left, top, width and height. Its middle stays where
/// it is while it swells, and at rest its long edges lie on whole pixels.
pub fn bar((x, w): (f32, f32), y: f32, hot: f32, k: f32) -> (f32, f32, f32, f32) {
    let rest = (6. * k).round();
    let mid = (y * k - rest / 2.).round() + rest / 2.;
    let h = rest + 4. * hot * k;
    ((x - 2. * hot) * k, mid - h / 2., (w + 4. * hot) * k, h)
}

// ---- glass ----

/// What `r` looks like through dark frosted glass laid over a `w` by `h` picture.
pub fn glass(px: &[u32], w: i32, h: i32, r: Rect) -> Image {
    const CELL: i32 = 8;
    const EDGE: i32 = 5;
    let (gw, gh) = (r.w() / CELL + 2 + EDGE * 2, r.h() / CELL + 2 + EDGE * 2);
    let mut grid = vec![[0f32; 3]; (gw * gh) as usize];
    for gy in 0..gh {
        for gx in 0..gw {
            let mut s = [0u32; 3];
            for i in 0..16 {
                let x = (r.l + (gx - EDGE) * CELL + (i % 4) * 2).clamp(0, w - 1);
                let y = (r.t + (gy - EDGE) * CELL + (i / 4) * 2).clamp(0, h - 1);
                let p = px[(y * w + x) as usize];
                s[0] += p >> 16 & 255;
                s[1] += p >> 8 & 255;
                s[2] += p & 255;
            }
            grid[(gy * gw + gx) as usize] = s.map(|v| v as f32 / 16.);
        }
    }
    // Two passes of a small box filter in each direction are close to a Gaussian.
    for _ in 0..2 {
        for (dx, dy) in [(1, 0), (0, 1)] {
            let old = grid.clone();
            for y in 0..gh {
                for x in 0..gw {
                    let mut s = [0f32; 3];
                    for k in -2..=2 {
                        let (sx, sy) = ((x + k * dx).clamp(0, gw - 1), (y + k * dy).clamp(0, gh - 1));
                        let c = old[(sy * gw + sx) as usize];
                        (0..3).for_each(|i| s[i] += c[i] / 5.);
                    }
                    grid[(y * gw + x) as usize] = s;
                }
            }
        }
    }
    let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
    for y in 0..r.h() {
        let fy = (y as f32 + 0.5) / CELL as f32 - 0.5 + EDGE as f32;
        let (y0, ty) = (fy as i32, fy.fract());
        let sheen = 7. * (1. - y as f32 / r.h() as f32);
        for x in 0..r.w() {
            let fx = (x as f32 + 0.5) / CELL as f32 - 0.5 + EDGE as f32;
            let (x0, tx) = (fx as i32, fx.fract());
            let g = |gx: i32, gy: i32| grid[(gy * gw + gx) as usize];
            let (a, b, c, d) = (g(x0, y0), g(x0 + 1, y0), g(x0, y0 + 1), g(x0 + 1, y0 + 1));
            let m: [f32; 3] = std::array::from_fn(|i| {
                (a[i] * (1. - tx) + b[i] * tx) * (1. - ty) + (c[i] * (1. - tx) + d[i] * tx) * ty
            });
            let grey = m[0] * 0.3 + m[1] * 0.59 + m[2] * 0.11;
            // A touch of alternating grain hides banding in the smooth areas.
            let grain = if (x ^ y) & 1 == 0 { 0.5 } else { 0. };
            let ink = [21., 22., 26.];
            let v: [u32; 3] = std::array::from_fn(|i| {
                let vivid = (grey + (m[i] - grey) * 1.5).clamp(0., 255.);
                (vivid * 0.32 + ink[i] * 0.68 + sheen + grain) as u32
            });
            out.push(0xFF00_0000 | v[0].min(255) << 16 | v[1].min(255) << 8 | v[2].min(255));
        }
    }
    Image { w: r.w(), h: r.h(), px: out }
}

/// A finished panel with its shadow, ready to be placed anywhere at any opacity.
#[derive(Clone, Default)]
pub struct Sprite {
    /// Where the whole picture goes, shadow included.
    pub at: Rect,
    pub img: Image,
}

/// How far a shadow reaches around a panel. `depth` 1 suits a toolbar.
fn margin(depth: f32, k: f32) -> i32 {
    (38. * depth * k).ceil() as i32 + 2
}

/// How far (x, y) is outside a rounded rectangle; negative inside.
fn outside(x: f32, y: f32, r: Rect, radius: f32) -> f32 {
    let (hw, hh) = (r.w() as f32 / 2., r.h() as f32 / 2.);
    let qx = (x - r.l as f32 - hw).abs() - hw + radius;
    let qy = (y - r.t as f32 - hh).abs() - hh + radius;
    qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - radius
}

/// Draws on a panel in the coordinates it was built with.
pub fn draw_on(s: &mut Sprite, draw: impl FnOnce(&Canvas)) {
    Sheet { px: &mut s.img.px, at: s.at, area: s.at }.draw(draw);
}

/// The pixels of a panel, and the part of them being drawn again.
pub struct Sheet<'a> {
    pub px: &'a mut [u32],
    /// Where the pixels lie, in the panel's own coordinates.
    pub at: Rect,
    pub area: Rect,
}

impl Sheet<'_> {
    pub fn draw(&mut self, draw: impl FnOnce(&Canvas)) {
        draw(&Canvas::new(self.px, self.at.w(), self.area, (self.at.l, self.at.t)));
    }

    /// The same, for what lies within `r`. Smaller parts are much cheaper to draw.
    pub fn part(&mut self, r: Rect, draw: impl FnOnce(&Canvas)) {
        let area = self.area.and(&r);
        if !area.empty() {
            draw(&Canvas::new(self.px, self.at.w(), area, (self.at.l, self.at.t)));
        }
    }

    /// Lays a see-through picture over the panel with its corner at `to`, faded by `alpha`.
    pub fn lay(&mut self, top: &Image, to: (i32, i32), alpha: f32) {
        let fade = (alpha * 256.) as u32;
        let r = Rect::xywh(to.0, to.1, top.w, top.h).and(&self.area).and(&self.at);
        if fade == 0 || r.empty() {
            return;
        }
        let n = r.w() as usize;
        for y in r.t..r.b {
            let from = ((y - to.1) * top.w + r.l - to.0) as usize;
            let at = ((y - self.at.t) * self.at.w() + r.l - self.at.l) as usize;
            for (o, p) in self.px[at..at + n].iter_mut().zip(&top.px[from..from + n]) {
                if *p != 0 {
                    *o = over(*o, *p, fade);
                }
            }
        }
    }
}

/// `top` over `under`, both already multiplied by alpha. `fade` runs to 256.
pub fn over(under: u32, top: u32, fade: u32) -> u32 {
    // Two channels at a time, each with room for the product.
    const TWO: u32 = 0x00FF_00FF;
    let (rb, ag) = ((top & TWO) * fade >> 8 & TWO, (top >> 8 & TWO) * fade >> 8 & TWO);
    let a = ag >> 16;
    let keep = 256 - a - (a >> 7);
    let half = 0x0080_0080;
    let urb = (under & TWO) * keep + half >> 8 & TWO;
    let uag = (under >> 8 & TWO) * keep + half >> 8 & TWO;
    (ag + uag) << 8 | (rb + urb)
}

/// From one picture to another of the same size, `t` of the way.
pub fn between(a: &Image, b: &Image, t: f32) -> Image {
    const TWO: u32 = 0x00FF_00FF;
    let t = (t * 256.) as u32;
    let px = a.px.iter().zip(&b.px).map(|(a, b)| {
        let two = |a: u32, b: u32| (a & TWO) * (256 - t) + (b & TWO) * t >> 8 & TWO;
        two(a >> 8, b >> 8) << 8 | two(*a, *b)
    }).collect();
    Image { w: a.w, h: a.h, px }
}

/// A panel with its shadow and nothing on it yet.
pub fn blank(r: Rect, radius: f32, k: f32, depth: f32, fill: &Image) -> Sprite {
    let mut s = shadow(r, radius, k, depth);
    fill_in(&mut s, r, radius, fill);
    s
}

/// Puts the glass itself onto its shadow.
pub fn fill_in(s: &mut Sprite, r: Rect, radius: f32, fill: &Image) {
    draw_on(s, |c| {
        c.round(r.grow(1), radius + 1., 0, 0x5A00_0000);
        c.round_image(r, radius, fill, 1.);
        c.round_edge(r, radius, 0x4DFF_FFFF, 0x14FF_FFFF);
    });
}

pub fn shadow(r: Rect, radius: f32, k: f32, depth: f32) -> Sprite {
    let at = r.grow(margin(depth, k));
    let (w, h) = (at.w(), at.h());
    let mut px = Vec::with_capacity((w * h) as usize);
    let (far, near) = (27. * depth * k, 3.5 * k);
    for y in at.t..at.b {
        for x in at.l..at.r {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let soft = |dy: f32, reach: f32, a: f32| {
                let t = ((reach - outside(fx, fy - dy, r, radius)) / (reach * 2.)).clamp(0., 1.);
                a * t * t * (3. - 2. * t)
            };
            let a = 1. - (1. - soft(9. * depth * k, far, 0.46)) * (1. - soft(k, near, 0.34));
            px.push(((a * 255.) as u32) << 24);
        }
    }
    Sprite { at, img: Image { w, h, px } }
}

/// A colour, more see-through.
pub fn fade(c: u32, a: f32) -> u32 {
    ((c >> 24) as f32 * a.clamp(0., 1.)).round() as u32 * 0x100_0000 | c & 0xFF_FFFF
}

/// Between two colours, alpha included.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    [24, 16, 8, 0].iter().fold(0, |o, sh| {
        let (x, y) = ((a >> sh & 255) as f32, (b >> sh & 255) as f32);
        o | ((x + (y - x) * t).round() as u32) << sh
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    /// Left, top, width, height.
    at: [Spring; 4],
    to: [f32; 4],
    /// How visible it is, and whether it should be.
    a: f32,
    on: bool,
    /// Painted as a soft patch, or only felt through `level`.
    patch: bool,
}

/// The highlight under the mouse. It glides between neighbours, fades from one
/// place to another further off, and never blinks in the gaps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glow {
    now: Spot,
    was: Spot,
    clock: f64,
    busy: bool,
    /// Where one was still fading when its turn ended.
    lost: Rect,
}

impl Spot {
    fn area(&self) -> Rect {
        let [x, y, w, h] = self.at.map(|p| p.x);
        Rect::new(x.floor() as i32, y.floor() as i32, (x + w).ceil() as i32, (y + h).ceil() as i32)
    }
}

impl Glow {
    /// Points it at the thing under the mouse, if any. Things closer than
    /// `reach` are glided to.
    pub fn aim(&mut self, to: Option<(Rect, bool)>, reach: f32, motion: bool) {
        let Some((r, patch)) = to else {
            self.busy |= self.now.on;
            self.now.on = false;
            if !motion {
                (self.now.a, self.was.a) = (0., 0.);
            }
            return;
        };
        let place = [r.l as f32, r.t as f32, r.w() as f32, r.h() as f32];
        if self.now.on && self.now.to == place && self.now.patch == patch {
            return;
        }
        self.busy = true;
        let o = self.now.to;
        let apart = |i: usize| (place[i] - o[i] - o[i + 2]).max(o[i] - place[i] - place[i + 2]);
        let close = apart(0) <= reach && apart(1) <= reach && patch == self.now.patch;
        if motion && self.now.a > 0.02 && close {
            (self.now.to, self.now.on) = (place, true);
            return;
        }
        self.lost = self.lost.or(&self.was.area());
        self.was = Spot { on: false, ..self.now };
        self.now = Spot { at: place.map(|x| Spring { x, v: 0. }), to: place, a: if motion { 0. } else { 1. }, on: true, patch };
        if !motion {
            self.was.a = 0.;
        }
    }

    /// Moves it along. Returns the areas that look different now, each with all of
    /// the `items` it touches, since an item lights up as a whole.
    pub fn step(&mut self, now: f64, items: &[Rect]) -> Vec<Rect> {
        if !self.busy {
            return vec![];
        }
        let before = [self.now.area(), self.was.area(), std::mem::take(&mut self.lost)];
        // After a rest the first step is a short one.
        let dt = if self.clock > 0. { (now - self.clock).clamp(0., 0.05) as f32 } else { 0.004 };
        self.clock = now;
        let mut busy = false;
        for s in [&mut self.now, &mut self.was] {
            let goal = s.on as u8 as f32;
            s.a += (goal - s.a) * (1. - (-dt / if s.on { 0.045 } else { 0.07 }).exp());
            if (goal - s.a).abs() < 0.01 {
                s.a = goal;
            }
            for (p, to) in s.at.iter_mut().zip(s.to) {
                p.step(to, dt, 0.24, 1.);
                p.land(to);
                busy |= p.x != to && s.a > 0.;
            }
            busy |= s.a != goal;
        }
        self.busy = busy;
        if !busy {
            self.clock = 0.;
        }
        let after = [self.now.area(), self.was.area(), Rect::default()];
        let areas = before.iter().zip(&after).map(|(a, b)| a.or(b)).filter(|a| !a.empty());
        areas.map(|a| items.iter().filter(|i| i.touches(&a)).fold(a, |all, i| all.or(i)).grow(1)).collect()
    }
    pub fn moving(&self) -> bool {
        self.busy
    }

    /// How much of `r` is lit, from 0 to 1.
    pub fn level(&self, r: Rect) -> f32 {
        let part = |s: &Spot| {
            let [x, y, w, h] = s.at.map(|p| p.x);
            let over = |a: f32, n: f32, l: i32, z: i32| ((a + n).min(z as f32) - a.max(l as f32)).max(0.);
            s.a * over(x, w, r.l, r.r) * over(y, h, r.t, r.b) / (r.w() * r.h()).max(1) as f32
        };
        (part(&self.now) + part(&self.was)).min(1.)
    }

    /// Paints it, where it lies within `area`.
    pub fn draw(&self, c: &Canvas, area: Rect, radius: f32) {
        for s in [&self.was, &self.now] {
            let [x, y, w, h] = s.at.map(|p| p.x);
            if s.patch && s.a > 0. && area.has(((x + w / 2.) as i32, (y + h / 2.) as i32)) {
                c.round_at((x, y, w, h), radius, mix(HOVER & 0xFF_FFFF, HOVER, s.a));
            }
        }
    }
}

/// Two tabs with a white slider on one of them. `t` runs from 0, the first, to 1.
/// `pull` stretches the slider while it travels. The words change colour exactly
/// where the slider covers them.
pub fn tabs(c: &Canvas, at: [Rect; 2], names: [&str; 2], (t, pull): (f32, f32), radius: f32, size: f32, k: f32) {
    let [a, b] = at;
    let (from, to) = (a.l as f32, b.l as f32);
    let x = from + (to - from) * t - pull / 2.;
    // Never past the ends of its track.
    let (l, r) = (x.max(from), (x + a.w() as f32 + pull).min(b.r as f32));
    let area = (l, a.t as f32, r - l, a.h() as f32);
    let words = |color| at.iter().zip(names).for_each(|(r, n)| c.label(n, *r, size, true, color, Align::Center));
    words(SOFT);
    c.round_at((area.0, area.1 + k, area.2, area.3), radius, 0x3800_0000);
    c.round_at(area, radius, WHITE);
    c.within(area, radius, || words(INK));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Follows a bar at `hz` as the mouse comes, goes and turns around half way.
    #[test]
    fn a_bar_swells_and_shrinks_without_a_jolt() {
        for (hz, k) in [(60., 1.), (60., 1.25), (144., 1.5), (280., 1.75)] {
            let (mut s, mut now) = (Swell::default(), 100.);
            let mut run = |on: bool, frames: usize| -> Vec<f32> {
                (0..frames).map(|_| {
                    now += 1. / hz;
                    s.step(on, now, true);
                    s.at()
                }).collect()
            };
            let all = hz as usize;
            let (up, down) = (run(true, all), run(false, all));
            assert!(up[all - 1] == 1. && down[all - 1] == 0., "it comes to rest");
            assert!(up.windows(2).all(|w| w[1] >= w[0]) && down.windows(2).all(|w| w[1] <= w[0]), "never back and forth");
            // The height, in pixels, from one frame to the next.
            let steps: Vec<f32> = std::iter::once(1.).chain(down.iter().copied()).collect::<Vec<_>>().windows(2).map(|w| (w[0] - w[1]) * 4. * k).collect();
            let most = steps.iter().fold(0f32, |a, b| a.max(*b));
            println!("{hz} Hz, {k}x: leaves with {:.2}, at most {most:.2}, the old way {:.2}", steps[0], 4. * k * (1. - (-1. / hz as f32 / 0.07).exp()));
            assert!(steps[0] < most * 0.5, "it sets off gently");
            assert!(most < 0.62 * k * 60. / hz as f32 * 1.1, "{most}");
            // Turning around goes on from where it is.
            let half = run(true, all / 12);
            let back = run(false, 3);
            assert!((half[half.len() - 1] - back[0]).abs() < 0.2, "{half:?} {back:?}");
            run(false, all);
            // The middle never moves, and at rest the edges are sharp.
            let middle = |hot: f32| { let b = bar((22., 356.), 473.5, hot, k); b.1 + b.3 / 2. };
            assert!((0..=20).all(|i| (middle(i as f32 / 20.) - middle(0.)).abs() < 1e-3));
            let b = bar((22., 356.), 473.5, 0., k);
            assert_eq!((b.1.fract(), b.3.fract()), (0., 0.));
        }
    }

    #[test]
    fn motion_can_be_redirected_without_a_jump() {
        let mut a = Anim::still(0.);
        a.go(1., 5., 0.2);
        let mid = a.at(5.05);
        assert!(mid > 0.3 && mid < 1.);
        a.go(0., 5.05, 0.2);
        assert!((a.at(5.05) - mid).abs() < 1e-4);
        assert_eq!(a.at(9.), 0.);
        assert!(!a.busy(9.));
    }

    #[test]
    fn the_highlight_glides_over_gaps_and_never_blinks() {
        let row = |i: i32| Rect::xywh(6, 60 + i * 47, 250, 36);
        let (mut g, mut now) = (Glow::default(), 1.);
        let mut run = |g: &mut Glow, secs: f64| {
            let (mut far, end, mut last) = (0f32, now + secs, g.now.at[1].x);
            while now < end {
                now += 1. / 240.;
                g.step(now, &[]);
                far = far.max((g.now.at[1].x - last).abs());
                last = g.now.at[1].x;
            }
            far
        };
        g.aim(Some((row(0), true)), 15., true);
        run(&mut g, 0.6);
        assert!(!g.moving() && g.level(row(0)) == 1.);
        // Off the first row, briefly between the two, then onto the second.
        g.aim(None, 15., true);
        run(&mut g, 0.03);
        assert!(g.now.a > 0.5, "still there in the gap");
        g.aim(Some((row(1), true)), 15., true);
        let far = run(&mut g, 0.6);
        assert!(far > 0. && far < 5., "glides, at most {far} pixels at a time");
        assert_eq!((g.level(row(0)), g.level(row(1))), (0., 1.));
        // Somewhere far away: one fades as the other appears, nothing flies across.
        g.aim(Some((row(9), true)), 15., true);
        assert_eq!(run(&mut g, 0.02), 0.);
        assert!(g.level(row(1)) > 0. && g.level(row(9)) > 0.);
        g.aim(None, 15., true);
        run(&mut g, 1.);
        assert!(!g.moving() && g.level(row(9)) == 0.);
    }

    #[test]
    fn gliding_never_jumps() {
        for hz in [60., 144.] {
            let mut a = Anim::gliding(0.);
            a.go(80., 1., 0.42);
            let steps: Vec<f32> = (0..=(0.42 * hz) as i32 + 1).map(|i| a.at(1. + i as f64 / hz)).collect();
            let most = steps.windows(2).map(|w| w[1] - w[0]).fold(0., f32::max);
            assert!(steps.windows(2).all(|w| w[1] >= w[0]) && *steps.last().unwrap() == 80.);
            assert!(most < 80. * 9.5 / hz as f32, "at most {most} pixels in one frame");
            assert!(steps[1] < 6., "sets off gently: {}", steps[1]);
        }
    }

    #[test]
    fn springs_settle_whatever_the_frame_rate() {
        for dt in [1. / 280., 1. / 60., 0.05] {
            let mut s = Spring::default();
            let mut top = 0f32;
            for _ in 0..(1.2 / dt) as i32 {
                s.step(100., dt, 0.34, 0.8);
                top = top.max(s.x);
            }
            assert!(s.resting(100.), "{dt}: {s:?}");
            assert!(top < 104., "overshoot stays slight: {top}");
        }
    }

    #[test]
    fn white_text_stays_readable_on_the_brightest_glass() {
        let g = glass(&vec![0xFFFF_FFFF; 100 * 100], 100, 100, Rect::new(-20, 60, 60, 120));
        assert_eq!((g.w, g.h), (80, 60));
        let lum = |p: u32| {
            let f = |v: u32| (v as f64 / 255.).powf(2.2);
            f(p >> 16 & 255) * 0.2126 + f(p >> 8 & 255) * 0.7152 + f(p & 255) * 0.0722
        };
        let worst = g.px.iter().map(|p| 1.05 / (lum(*p) + 0.05)).fold(99., f64::min);
        assert!(worst > 4.5, "contrast is {worst:.1}");
    }
}
