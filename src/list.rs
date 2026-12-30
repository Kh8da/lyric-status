//! Scrolling: where a long list stands, and the bar beside it.

use crate::{geom::Rect, gfx::Canvas, ui::{self, Anim, Spring}};

#[derive(Default)]
pub struct Scroll {
    /// How much there is, and how much of it fits.
    all: f32,
    room: f32,
    y: Spring,
    to: f32,
    /// Where on the thumb it was grabbed.
    grab: Option<f32>,
    /// Shows while it moves or the mouse is near.
    show: Anim,
    wide: Anim,
    /// How visible and how wide it was at the last step.
    drawn: (f32, f32),
    rest: f64,
    more: bool,
}

impl Scroll {
    pub fn fit(&mut self, all: i32, room: i32) {
        (self.all, self.room) = (all as f32, room as f32);
        self.to = self.to.clamp(0., self.most());
        self.y = Spring { x: self.y.x.clamp(0., self.most()), v: 0. };
    }
    pub fn top(&mut self) {
        (self.to, self.y) = (0., Spring::default());
    }
    fn most(&self) -> f32 {
        (self.all - self.room).max(0.)
    }
    pub fn needed(&self) -> bool {
        self.most() > 0.
    }
    /// How far the list has moved up, in whole pixels.
    pub fn at(&self) -> i32 {
        self.y.x.round() as i32
    }
    pub fn by(&mut self, d: f32) {
        self.to = (self.to + d).clamp(0., self.most());
        self.wake();
    }
    /// Brings a row into sight.
    pub fn reveal(&mut self, top: f32, bottom: f32) {
        self.to = self.to.min(top).max(bottom - self.room).clamp(0., self.most());
        self.wake();
    }
    fn wake(&mut self) {
        if self.needed() {
            self.show.go(1., ui::now(), 0.12);
            self.rest = ui::now() + 1.1;
            self.more = true;
        }
    }

    /// The thumb within `track`, as left, top, width and height.
    fn thumb(&self, track: Rect, k: f32) -> (f32, f32, f32, f32) {
        let (n, h) = (track.h() as f32, (3. + 3. * self.drawn.1) * k);
        let len = (n * self.room / self.all.max(1.)).max(28. * k).min(n);
        let y = track.t as f32 + (n - len) * self.y.x / self.most().max(1.);
        (track.r as f32 - h, y, h, len)
    }

    /// The mouse is over the track, or not.
    pub fn near(&mut self, on: bool) {
        self.wide.go((on || self.grab.is_some()) as u8 as f32, ui::now(), 0.14);
        self.more = true;
        if on {
            self.wake();
        }
    }
    /// Pressed on the track: takes the thumb, which comes over if it is elsewhere.
    pub fn grab(&mut self, y: i32, track: Rect, k: f32) {
        let (_, t, _, len) = self.thumb(track, k);
        let y = y as f32;
        self.grab = Some(if (t..t + len).contains(&y) { y - t } else { len / 2. });
        self.drag(y as i32, track, k);
    }
    pub fn drag(&mut self, y: i32, track: Rect, k: f32) -> bool {
        let Some(g) = self.grab else { return false };
        let len = self.thumb(track, k).3;
        let t = (y as f32 - g - track.t as f32) / (track.h() as f32 - len).max(1.);
        self.to = (t * self.most()).clamp(0., self.most());
        // Stays right under the mouse.
        self.y = Spring { x: self.to, v: 0. };
        self.wake();
        true
    }
    pub fn let_go(&mut self) -> bool {
        self.grab.take().is_some()
    }

    /// Moves along by `dt` seconds. True while there is more to come.
    pub fn step(&mut self, now: f64, dt: f32, motion: bool) -> bool {
        if motion {
            self.y.step(self.to, dt, 0.26, 1.);
            self.y.land(self.to);
        } else {
            self.y = Spring { x: self.to, v: 0. };
        }
        let held = self.grab.is_some() || self.wide.at(now) > 0.5;
        if now > self.rest && !held {
            self.show.go(0., now, 0.3);
        }
        self.drawn = (self.show.at(now), self.wide.at(now));
        self.more = self.y.x != self.to || self.show.busy(now) || self.wide.busy(now) || (self.show.at(now) > 0. && !held);
        self.more
    }

    /// True while the last step said there is more to come.
    pub fn busy(&self) -> bool {
        self.more
    }

    pub fn draw(&self, c: &Canvas, track: Rect, k: f32) {
        let (a, wide) = self.drawn;
        if self.needed() && a > 0. {
            let t = self.thumb(track, k);
            c.round_at(t, t.2 / 2., ((a * (90. + 60. * wide)) as u32) << 24 | 0xFF_FFFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_within_the_list_and_follows_the_mouse() {
        let (mut s, track) = (Scroll::default(), Rect::xywh(0, 0, 10, 200));
        s.fit(1000, 200);
        s.by(9e9);
        for _ in 0..400 {
            s.step(ui::now(), 0.004, true);
        }
        assert_eq!(s.at(), 800);
        // The thumb is 40 long and at the bottom now.
        s.grab(180, track, 1.);
        s.drag(100, track, 1.);
        assert_eq!(s.at(), 400);
        s.drag(-50, track, 1.);
        assert_eq!(s.at(), 0);
        assert!(s.let_go() && !s.drag(90, track, 1.));
        s.reveal(500., 550.);
        s.step(ui::now(), 0., false);
        assert_eq!(s.at(), 350);
        s.fit(100, 200);
        assert!(s.at() == 0 && !s.needed());
    }
}
