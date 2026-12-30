//! The lyrics as they flow past, the line being sung lit up in its place.

use crate::{geom::Rect, gfx::{self, Mask}, lrc::{self, Line}, ui::{self, Spring}};

/// Height of the letters, at 100%.
const SIZE: f32 = 25.;
/// Between two lines, at 100%.
const GAP: f32 = 13.;
/// How large the lines around the one being sung are.
const SMALL: f32 = 0.94;
/// Where the line being sung rests, from the top.
const REST: f32 = 0.4;
/// How long a glance ahead lasts before it goes back.
const GLANCE: f64 = 3.;

struct Verse {
    text: String,
    rtl: bool,
    /// From the top of the song to its middle, and how high it is.
    mid: f32,
    high: f32,
    /// How brightly it shows, and how large.
    a: f32,
    k: f32,
    mask: Option<Mask>,
}

pub struct Flow {
    /// Where on the window it is.
    pub at: Rect,
    k: f32,
    list: Vec<Verse>,
    on: Option<usize>,
    y: Spring,
    /// Where it was when it was drawn last, and how far lines have changed since.
    drawn: f32,
    faded: f32,
    /// Looking elsewhere with the wheel, by this much and until then.
    away: f32,
    until: f64,
    last: f64,
    busy: bool,
    leaving: bool,
}

/// The colour of the letters, multiplied by each alpha there is.
static WHITE_LIT: [u32; 256] = {
    let (mut t, mut a) = ([0; 256], 0);
    while a < 256 {
        t[a] = (a as u32) << 24 | lit(ui::WHITE >> 16, a) << 16 | lit(ui::WHITE >> 8, a) << 8 | lit(ui::WHITE, a);
        a += 1;
    }
    t
};

const fn lit(channel: u32, a: usize) -> u32 {
    ((channel & 255) * a as u32 + 127) / 255
}

/// How bright a line rests, `d` lines after the one being sung.
fn level(d: i32) -> f32 {
    match d {
        0 => 1.,
        1 => 0.42,
        ..0 => 0.2,
        _ => 0.26,
    }
}

impl Flow {
    pub fn new(at: Rect, k: f32, lines: &[Line], on: Option<usize>) -> Self {
        // Breaks have no letters of their own, so they stand where the other lines do.
        let song = lines.iter().filter(|l| lrc::rtl(&l.text)).count() * 2 > lines.len();
        let mut y = 0f32;
        let list = lines.iter().map(|l| {
            // Measuring draws nothing, so even long songs open at once.
            let high = gfx::verse_height(&l.text, SIZE * k, at.w());
            let rtl = if l.text == lrc::BREAK { song } else { lrc::rtl(&l.text) };
            let v = Verse { text: l.text.clone(), rtl, mid: y + high / 2., high, a: 0., k: SMALL, mask: None };
            y += high + (GAP * k).round();
            v
        }).collect();
        let mut f = Self { at, k, list, on, y: Spring::default(), drawn: 0., faded: 0., away: 0., until: 0., last: 0., busy: true, leaving: false };
        f.y.x = f.goal();
        f.settle();
        f
    }

    /// Everything where it belongs, at once.
    pub fn settle(&mut self) {
        self.y = Spring { x: self.goal(), v: 0. };
        for i in 0..self.list.len() {
            (self.list[i].a, self.list[i].k) = self.rest(i);
        }
    }

    /// Fades in from nothing.
    pub fn enter(&mut self) {
        self.list.iter_mut().for_each(|v| v.a = 0.);
        self.busy = true;
    }

    /// Fades away. It is gone once it stops moving.
    pub fn leave(&mut self) {
        (self.leaving, self.busy) = (true, true);
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The middle of the song's line `i`, or just above the first one.
    fn mid(&self, i: Option<usize>) -> f32 {
        match (i, self.list.first()) {
            (Some(i), _) => self.list.get(i).map_or(0., |v| v.mid),
            (None, Some(v)) => v.mid - v.high * 0.6,
            _ => 0.,
        }
    }

    fn goal(&self) -> f32 {
        let last = self.list.last().map_or(0., |v| v.mid);
        (self.mid(self.on) + self.away).clamp(self.mid(None).min(last), last).round()
    }

    fn rest(&self, i: usize) -> (f32, f32) {
        let d = i as i32 - self.on.map_or(-1, |o| o as i32);
        if self.leaving {
            return (0., self.list[i].k);
        }
        // While looking around, every line can be read.
        let a = if self.away != 0. { level(d).max(0.5) } else { level(d) };
        (a, if d == 0 { 1. } else { SMALL })
    }

    /// Another line is being sung.
    pub fn sing(&mut self, on: Option<usize>) {
        if on != self.on {
            if self.away != 0. {
                // Keeps looking at the same words.
                self.away += self.mid(self.on) - self.mid(on);
            }
            self.on = on;
            self.busy = true;
        }
    }

    /// Looks ahead or back by some pixels.
    pub fn look(&mut self, by: f32, now: f64) {
        let here = self.mid(self.on);
        self.away += by;
        self.away = self.goal() - here;
        self.until = now + GLANCE;
        self.busy = true;
    }

    /// When a glance ends, if there is one.
    pub fn ends(&self) -> Option<f64> {
        (self.away != 0.).then_some(self.until)
    }

    /// Moves everything along. True when the picture has changed.
    pub fn step(&mut self, now: f64, motion: bool) -> bool {
        if self.away != 0. && now >= self.until {
            self.away = 0.;
            self.busy = true;
        }
        if !self.busy {
            return false;
        }
        if !motion {
            self.settle();
            self.busy = false;
            return true;
        }
        let dt = if self.last > 0. { (now - self.last).clamp(0., 0.05) as f32 } else { 0.004 };
        self.last = now;
        let to = self.goal();
        self.y.step(to, dt, 0.62, 1.);
        if (self.y.x - to).abs() < 0.05 && self.y.v.abs() < 1. {
            self.y = Spring { x: to, v: 0. };
        }
        let mut busy = self.y.x != to;
        let f = 1. - (-dt / 0.11).exp();
        let mut most = 0f32;
        for i in 0..self.list.len() {
            let (a, k) = self.rest(i);
            let v = &mut self.list[i];
            // A line grows by about as many pixels as it fades steps of brightness.
            most = most.max((a - v.a).abs() * f).max((k - v.k).abs() * f * 4.);
            v.a += (a - v.a) * f;
            v.k += (k - v.k) * f;
            if (v.a - a).abs() < 0.003 && (v.k - k).abs() < 0.0002 {
                (v.a, v.k) = (a, k);
            }
            busy |= (v.a, v.k) != (a, k);
        }
        self.busy = busy;
        if !busy {
            self.last = 0.;
        }
        // Gliding to a stop, it moves too little to see from one frame to the next.
        self.faded += most;
        let seen = !busy || (self.y.x - self.drawn).abs() >= 0.08 || self.faded >= 0.006;
        if seen {
            (self.drawn, self.faded) = (self.y.x, 0.);
        }
        seen
    }

    pub fn moving(&self) -> bool {
        self.busy
    }

    /// Where line `i` is now: its middle on the window.
    fn place(&self, i: usize) -> f32 {
        self.at.t as f32 + (self.at.h() as f32 * REST).round() + self.list[i].mid - self.y.x
    }

    /// The line at a point.
    pub fn line_at(&self, p: (i32, i32)) -> Option<usize> {
        let near = |i: &usize| (self.place(*i) - p.1 as f32).abs() <= self.list[*i].high / 2. + GAP * self.k / 2.;
        (0..self.list.len()).find(near).filter(|_| self.at.has(p))
    }

    /// Makes the pictures of the lines in sight and forgets the others.
    pub fn prepare(&mut self) {
        let room = self.at.h() as f32 * 0.4;
        for i in 0..self.list.len() {
            let (mid, half) = (self.place(i), self.list[i].high / 2.);
            let seen = mid + half > self.at.t as f32 && mid - half < self.at.b as f32;
            let near = mid + half > self.at.t as f32 - room && mid - half < self.at.b as f32 + room;
            let v = &mut self.list[i];
            if seen && v.mask.is_none() {
                let (size, all) = (SIZE * self.k, self.at.w());
                // Just as wide as the note itself, so it can stand on either side.
                let room = if v.text == lrc::BREAK { gfx::width(&v.text, size, true).ceil() as i32 + 2 } else { all };
                v.mask = Some(gfx::mask(&v.text, size, room.min(all)));
            } else if !near {
                v.mask = None;
            }
        }
    }

    /// Lays the lines over some pixels, whose rows are `row` long and start at `from`.
    pub fn draw(&self, px: &mut [u32], row: i32, from: (i32, i32), area: Rect) {
        let clip = area.and(&self.at);
        if clip.empty() {
            return;
        }
        // Fades out towards the top and the bottom.
        let edge = |y: i32| {
            let t = (y - self.at.t) as f32 / self.at.h() as f32;
            (t / 0.22).min((1. - t) / 0.34).clamp(0., 1.)
        };
        for (i, v) in self.list.iter().enumerate() {
            let Some(m) = &v.mask else { continue };
            let mid = self.place(i);
            // Two steps in the mask are one pixel at full size.
            let step = 2. / v.k;
            let (w, h) = (m.w as f32 / step, m.h as f32 / step);
            // Shrinks towards the side where the line starts.
            let left = if v.rtl { self.at.r as f32 - w } else { self.at.l as f32 };
            let top = mid - h / 2.;
            let r = Rect::new(left.floor() as i32, top.floor() as i32, (left + w).ceil() as i32, (top + h).ceil() as i32).and(&clip);
            for y in r.t..r.b {
                let a = v.a * edge(y);
                if a < 0.004 {
                    continue;
                }
                let sy = (y as f32 + 0.5 - top) * step - 0.5;
                let (y0, fy) = (sy.floor() as i32, ((sy - sy.floor()) * 256.) as u32);
                let inside = |y: i32| (0..m.h).contains(&y);
                let line = |y: i32| if inside(y) { &m.px[(y * m.w) as usize..((y + 1) * m.w) as usize] } else { &[][..] };
                let (up, low) = (line(y0), line(y0 + 1));
                // Only from the first letter to the last.
                let ink = |y: i32| if inside(y) { m.ink[y as usize] } else { (m.w, 0) };
                let (a0, a1) = (ink(y0), ink(y0 + 1));
                let (first, last) = (a0.0.min(a1.0), a0.1.max(a1.1));
                let l = r.l.max((left + (first - 1) as f32 / step).floor() as i32);
                let end = r.r.min((left + (last + 1) as f32 / step).ceil() as i32);
                if l >= end {
                    continue;
                }
                let start = ((y - from.1) * row - from.0) as isize;
                let out = &mut px[(start + l as isize) as usize..(start + end as isize) as usize];
                let fade = (a * 256.) as u32;
                // Counts in 1/65536 steps of the mask, which is plenty for a line.
                let mut sx = (((l as f32 + 0.5 - left) * step - 0.5) * 65536.) as i32;
                let by = (step * 65536.) as i32;
                for o in out {
                    let (x0, fx) = (sx >> 16, (sx >> 8 & 255) as u32);
                    sx += by;
                    let at = |l: &[u8], x: i32| *l.get(x as usize).unwrap_or(&0) as u32;
                    let [a, b, c, d] = [at(up, x0), at(up, x0 + 1), at(low, x0), at(low, x0 + 1)];
                    if a | b | c | d == 0 {
                        continue;
                    }
                    let (above, below) = (a * (256 - fx) + b * fx, c * (256 - fx) + d * fx);
                    let a = ((above * (256 - fy) + below * fy) >> 16) * fade >> 8;
                    // White, as solid as the letters are here.
                    *o = ui::over(*o, WHITE_LIT[a as usize], 256);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: usize) -> Vec<Line> {
        (0..n).map(|i| Line { at: i as u32 * 3000, text: format!("Line {i} of a song that was made up for this") }).collect()
    }
    fn run(f: &mut Flow, now: &mut f64, secs: f64, hz: f64) -> f32 {
        let (mut most, end) = (0f32, *now + secs);
        while *now < end {
            let y = f.y.x;
            *now += 1. / hz;
            f.step(*now, true);
            most = most.max((f.y.x - y).abs());
        }
        most
    }

    #[test]
    fn glides_to_the_next_line_and_rests_on_a_whole_pixel() {
        for hz in [60., 280.] {
            let mut f = Flow::new(Rect::xywh(20, 132, 360, 389), 1., &song(30), Some(3));
            let mut now = 10.;
            run(&mut f, &mut now, 0.1, hz);
            assert!(!f.moving(), "still when there is nothing to do");
            let before = f.y.x;
            f.sing(Some(4));
            let most = run(&mut f, &mut now, 1.8, hz);
            assert!(!f.moving() && f.y.x.fract() == 0. && f.y.x > before);
            assert!(most < 340. / hz as f32, "{most} pixels in one frame at {hz} Hz");
            assert_eq!((f.list[4].a, f.list[4].k, f.list[3].a, f.list[5].a), (1., 1., 0.2, 0.42));
        }
    }

    #[test]
    fn a_glance_ends_by_itself() {
        let mut f = Flow::new(Rect::xywh(0, 0, 360, 389), 1., &song(30), Some(3));
        let (mut now, home) = (10., f.y.x);
        f.look(300., now);
        run(&mut f, &mut now, 1.5, 144.);
        assert!((f.y.x - home - 300.).abs() < 1.);
        // The song goes on meanwhile, without moving what is being read.
        let there = f.y.x;
        f.sing(Some(4));
        run(&mut f, &mut now, 0.5, 144.);
        assert!((f.y.x - there).abs() <= 1.);
        run(&mut f, &mut now, 3., 144.);
        assert_eq!(f.y.x, f.mid(Some(4)).round());
        assert_eq!(f.ends(), None);
        // Never past either end.
        f.look(1e6, now);
        run(&mut f, &mut now, 2., 144.);
        assert_eq!(f.y.x, f.list[29].mid.round());
    }

    #[test]
    fn only_lines_in_sight_take_memory() {
        let mut f = Flow::new(Rect::xywh(0, 0, 360, 389), 1., &song(200), Some(100));
        f.prepare();
        let n = f.list.iter().filter(|v| v.mask.is_some()).count();
        assert!((4..16).contains(&n), "{n}");
        f.sing(Some(10));
        f.settle();
        f.prepare();
        assert!(f.list[100].mask.is_none() && f.list[10].mask.is_some());
    }

    #[test]
    fn nothing_to_sing() {
        let mut f = Flow::new(Rect::xywh(0, 0, 360, 389), 1., &[], None);
        f.look(50., 1.);
        f.step(1., true);
        f.prepare();
        f.draw(&mut [0; 400], 20, (0, 0), Rect::new(0, 0, 20, 20));
        assert_eq!(f.line_at((5, 5)), None);
    }
}
