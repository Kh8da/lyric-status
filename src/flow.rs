//! The lyrics as they flow past, the line being sung lit up in its place.

use crate::{geom::Rect, gfx::{self, Mask, Stretch}, lrc::{self, Line}, ui::{self, Spring}};

/// Height of the letters, at 100%.
const SIZE: f32 = 25.;
/// Between two lines, at 100%.
const GAP: f32 = 13.;
/// How large the lines around the one being sung are.
const SMALL: f32 = 0.94;
/// Where the line being sung rests, from the top.
const REST: f32 = 0.4;
/// The same for lines that are only there to read, which start near the top.
const READ: f32 = 0.15;
/// How long a glance ahead lasts before it goes back.
const GLANCE: f64 = 3.;
/// How bright the words still to come are, in the line being sung.
const AHEAD: f32 = 0.42;
/// How bright a line is under the mouse, how large, and how much it gives way to a press.
const NEAR: f32 = 0.92;
const CLOSER: f32 = 0.965;
const GIVES: f32 = 0.02;
/// How far the glow behind it reaches to the sides, at 100%.
const WIDER: f32 = 10.;
/// How soft the edge of the light is as it moves over the words, at 100%.
const SOFT: f32 = 16.;

/// What the lines are there for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Kind {
    #[default]
    Sung,
    /// Nobody knows their times, so none of them stands out.
    Loose,
    /// They are being given their times, so the next one matters most.
    Tapped,
}

struct Verse {
    text: String,
    rtl: bool,
    /// From the top of the song to its middle, and how high it is.
    mid: f32,
    high: f32,
    /// How brightly it shows, and how large.
    a: f32,
    k: f32,
    /// How much the glow behind it shows.
    h: f32,
    /// The same as it was drawn last.
    was: (f32, f32, f32),
    mask: Option<Mask>,
    marks: Vec<(u32, usize)>,
}

/// A stretch of the line being sung, and when the light moves over it.
struct Beat {
    at: Stretch,
    from: f64,
    to: f64,
}

/// One row of the line being sung: its top and bottom, and how lit each pixel is.
type Row = (f32, f32, Vec<u16>);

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
    pub kind: Kind,
    /// Lights up the words one by one.
    pub by_word: bool,
    /// Where in the song it is, in milliseconds, and whether it plays.
    pub song: (f64, bool),
    beats: Vec<Beat>,
    /// The moment that was drawn last. None shows the line whole.
    lit: Option<f64>,
    singing: bool,
    /// Looking elsewhere with the wheel, by this much and until then.
    away: f32,
    until: f64,
    last: f64,
    busy: bool,
    leaving: bool,
    /// The line under the mouse, and whether it is held down.
    near: Option<usize>,
    down: bool,
}

impl Beat {
    /// How much of it is done at a moment, from 0 to 1.
    fn done(&self, ms: f64) -> f32 {
        if ms >= self.to { 1. } else { ((ms - self.from) / (self.to - self.from)).clamp(0., 1.) as f32 }
    }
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
            let v = Verse { text: l.text.clone(), rtl, mid: y + high / 2., high, a: 0., k: SMALL, h: 0., was: (0., SMALL, 0.), mask: None, marks: l.marks.clone() };
            y += high + (GAP * k).round();
            v
        }).collect();
        let mut f = Self { at, k, list, on, y: Spring::default(), drawn: 0., faded: 0., kind: Kind::Sung, by_word: false, song: (0., false), beats: vec![], lit: None, singing: false, away: 0., until: 0., last: 0., busy: true, leaving: false, near: None, down: false };
        f.settle();
        f
    }

    /// Takes everything as it is now for drawing.
    fn keep(&mut self) {
        (self.drawn, self.faded) = (self.y.x, 0.);
        self.list.iter_mut().for_each(|v| v.was = (v.a, v.k, v.h));
    }

    /// Lights up words from now on, or whole lines.
    pub fn set_by_word(&mut self, on: bool) {
        self.by_word = on;
        self.find_beats();
        self.busy = true;
    }

    /// Shows lines of another kind than those that are sung.
    pub fn set_kind(&mut self, kind: Kind) {
        self.kind = kind;
        self.settle();
    }

    /// Changes when the words of a line are sung.
    pub fn mark(&mut self, i: usize, marks: Vec<(u32, usize)>) {
        let new = self.list.get(i).is_some_and(|v| v.marks != marks);
        if new {
            self.list[i].marks = marks;
            self.find_beats();
            self.busy = true;
        }
    }

    /// Works out when the light passes each stretch of the line being sung.
    fn find_beats(&mut self) {
        self.beats.clear();
        self.lit = None;
        let Some(v) = self.on.and_then(|i| self.list.get(i)).filter(|v| self.by_word && v.marks.len() > 1) else { return };
        let places: Vec<usize> = v.marks.iter().map(|m| m.1).collect();
        for (at, m) in gfx::stretches(&v.text, SIZE * self.k, self.at.w(), &places).into_iter().zip(v.marks.windows(2)) {
            let (from, to) = (m[0].0 as f64, m[1].0 as f64);
            // A word that wraps shares its time between its rows.
            let all: f32 = at.iter().map(|s| s.r - s.l).sum();
            let mut done = 0.;
            for s in at {
                let t = |x: f32| from + (to - from) * (x / all) as f64;
                self.beats.push(Beat { at: s, from: t(done), to: t(done + s.r - s.l) });
                done += s.r - s.l;
            }
        }
        self.lit = (!self.beats.is_empty()).then_some(self.song.0);
    }

    /// How many pixels of the line the light has passed at a moment.
    fn passed(&self, ms: f64) -> f32 {
        self.beats.iter().map(|b| b.at.r - b.at.l + SOFT * self.k).zip(&self.beats).map(|(w, b)| w * b.done(ms)).sum()
    }

    /// How lit every pixel of the line being sung is.
    fn rows(&self, ms: f64) -> Vec<Row> {
        let (soft, w) = (SOFT * self.k, self.at.w().max(1) as usize);
        let mut rows: Vec<Row> = vec![];
        for b in &self.beats {
            let s = &b.at;
            let i = rows.iter().position(|r| (r.0 - s.t).abs() < 2.).unwrap_or_else(|| {
                rows.push((s.t, s.b, vec![0; w]));
                rows.len() - 1
            });
            let edge = b.done(ms) * (s.r - s.l + soft);
            for x in (s.l.floor().max(0.) as usize)..(s.r.ceil() as usize).min(w) {
                let far = if s.rtl { s.r - x as f32 - 0.5 } else { x as f32 + 0.5 - s.l };
                rows[i].2[x] = rows[i].2[x].max((((edge - far.max(0.)) / soft).clamp(0., 1.) * 256.) as u16);
            }
        }
        rows
    }

    /// Everything where it belongs, at once.
    pub fn settle(&mut self) {
        self.y = Spring { x: self.goal(), v: 0. };
        for i in 0..self.list.len() {
            (self.list[i].a, self.list[i].k) = self.rest(i);
            self.list[i].h = self.glow(i);
        }
        self.keep();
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
        let first = self.mid(None);
        let last = self.list.last().map_or(0., |v| match self.kind {
            // The page stays full to the end.
            Kind::Loose => (v.mid + v.high / 2. - self.at.h() as f32 * (1. - READ - 0.16)).max(first),
            _ => v.mid,
        });
        (self.mid(self.on) + self.away).clamp(first.min(last), last).round()
    }

    /// Where a line comes to rest: how bright and how large.
    fn rest(&self, i: usize) -> (f32, f32) {
        let (a, k) = self.apart(i);
        if self.near != Some(i) || self.leaving {
            return (a, k);
        }
        (a.max(NEAR), k.max(CLOSER) - if self.down { GIVES } else { 0. })
    }

    /// How much the glow behind a line should show.
    fn glow(&self, i: usize) -> f32 {
        match self.near == Some(i) && !self.leaving {
            true if self.down => 1.,
            true => 0.7,
            _ => 0.,
        }
    }

    /// The mouse is on this line, or on none.
    pub fn point(&mut self, near: Option<usize>, down: bool) {
        if (near, down) != (self.near, self.down) {
            (self.near, self.down, self.busy) = (near, down, true);
        }
    }

    /// Goes back to the line being sung.
    pub fn home(&mut self) {
        (self.away, self.busy) = (0., true);
    }

    /// The same as `rest`, without the mouse.
    fn apart(&self, i: usize) -> (f32, f32) {
        let d = i as i32 - self.on.map_or(-1, |o| o as i32);
        if self.leaving {
            return (0., self.list[i].k);
        }
        match (self.kind, d) {
            (Kind::Loose, _) => return (0.8, SMALL),
            (Kind::Tapped, 1) => return (0.66, SMALL),
            _ => {}
        }
        // While looking around, every line can be read.
        let a = if self.away != 0. { level(d).max(0.5) } else { level(d) };
        (a, if d == 0 { 1. } else { SMALL })
    }

    /// Another line is being sung.
    pub fn sing(&mut self, on: Option<usize>) {
        if on != self.on {
            // Where the times are made up, it moves on from wherever someone has scrolled to.
            if self.away != 0. && self.kind != Kind::Loose {
                // Keeps looking at the same words.
                self.away += self.mid(self.on) - self.mid(on);
            }
            self.on = on;
            self.busy = true;
            self.find_beats();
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
        (self.away != 0. && self.kind != Kind::Loose).then_some(self.until)
    }

    /// Moves the light over the words. True when that can be seen.
    fn light(&mut self, motion: bool) -> bool {
        let last = self.beats.last().map_or(0., |b| b.to);
        // How far the tapping has got has to show, even without motion.
        let shows = (motion || self.kind == Kind::Tapped) && !self.beats.is_empty();
        let (ms, plays) = self.song;
        self.singing = motion && plays && !self.beats.is_empty() && ms < last;
        let new = shows.then_some(ms);
        let seen = match (self.lit, new) {
            (Some(a), Some(b)) => {
                let (a, b) = (self.passed(a), self.passed(b));
                // The edge is so soft that a smaller step cannot be seen.
                (a - b).abs() >= 1.2 || (a != b && !self.singing)
            }
            (a, b) => a.is_some() != b.is_some(),
        };
        if seen {
            self.lit = new;
        }
        seen
    }

    /// Moves everything along. Returns the part of the picture that has changed.
    pub fn step(&mut self, now: f64, motion: bool) -> Rect {
        let lit = self.light(motion);
        let glows = |f: &Self| f.list.iter().any(|v| v.h.max(v.was.2) > 0.);
        let glowed = glows(self);
        if self.moved(now, motion) {
            let all = if glowed || glows(self) { self.reach() } else { self.at };
            self.keep();
            return all;
        }
        match self.on.filter(|_| lit) {
            Some(i) => {
                let (mid, half) = (self.place(i), self.list[i].high / 2. + 2.);
                Rect::new(self.at.l, (mid - half).floor() as i32, self.at.r, (mid + half).ceil() as i32).and(&self.at)
            }
            None => Rect::default(),
        }
    }

    fn moved(&mut self, now: f64, motion: bool) -> bool {
        if self.ends().is_some_and(|t| now >= t) {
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
            let ((a, k), h) = (self.rest(i), self.glow(i));
            // The mouse is answered at once. What it leaves behind goes slowly.
            let f = if h > 0. { 1. - (-dt / 0.05).exp() } else { f };
            let v = &mut self.list[i];
            // A line grows by about as many pixels as it fades steps of brightness.
            most = most.max((a - v.a).abs() * f).max((k - v.k).abs() * f * 4.).max((h - v.h).abs() * f * 0.3);
            v.a += (a - v.a) * f;
            v.k += (k - v.k) * f;
            v.h += (h - v.h) * f;
            if (v.a - a).abs() < 0.003 && (v.k - k).abs() < 0.0002 {
                (v.a, v.k) = (a, k);
            }
            if (v.h - h).abs() < 0.01 {
                v.h = h;
            }
            busy |= (v.a, v.k, v.h) != (a, k, h);
        }
        self.busy = busy;
        if !busy {
            self.last = 0.;
        }
        // Gliding to a stop, it moves too little to see from one frame to the next.
        self.faded += most;
        !busy || (self.y.x - self.drawn).abs() >= 0.08 || self.faded >= 0.006
    }

    pub fn moving(&self) -> bool {
        self.busy || self.singing
    }

    /// Where line `i` is now: its middle on the window.
    fn place(&self, i: usize) -> f32 {
        self.at.t as f32 + (self.at.h() as f32 * if self.kind == Kind::Loose { READ } else { REST }).round() + self.list[i].mid - self.drawn
    }

    /// All it may draw on: the glow behind a line is wider than the words.
    fn reach(&self) -> Rect {
        let by = (WIDER * self.k).round() as i32;
        Rect::new(self.at.l - by, self.at.t, self.at.r + by, self.at.b)
    }

    /// How much shows at a height. It fades out towards the top and the bottom.
    fn edge(&self, y: i32) -> f32 {
        let t = (y - self.at.t) as f32 / self.at.h() as f32;
        let (top, bottom) = if self.kind == Kind::Loose { (0.07, 0.16) } else { (0.22, 0.34) };
        (t / top).min((1. - t) / bottom).clamp(0., 1.)
    }

    /// The same for a line the mouse is on, which should be easy to read.
    fn clear(&self, y: i32, h: f32) -> f32 {
        let e = self.edge(y);
        if h > 0. { e.powf(1. - 0.75 * h.min(1.)) } else { e }
    }

    /// The line at a point, if it can be seen well enough to be pressed.
    pub fn seen_at(&self, p: (i32, i32)) -> Option<usize> {
        self.line_at(p).filter(|_| self.edge(p.1) > 0.15)
    }

    /// The glow behind the line under the mouse.
    fn draw_glow(&self, px: &mut [u32], row: i32, from: (i32, i32), area: Rect) {
        let (reach, k) = (self.reach(), self.k);
        let clip = area.and(&reach);
        for (i, v) in self.list.iter().enumerate().filter(|(_, v)| v.was.2 > 0.004) {
            let h = v.was.2;
            // It opens up a little as it appears.
            let inside = 5. * k * (1. - h.min(0.7) / 0.7);
            let (l, r) = (reach.l as f32 + inside, reach.r as f32 - inside);
            let half = v.high / 2. + 6. * k - inside * 0.4;
            let (mid, round) = (self.place(i), (12. * k).min(half));
            for y in ((mid - half).floor() as i32).max(clip.t)..((mid + half).ceil() as i32).min(clip.b) {
                let light = 0.13 * h * self.clear(y, h) * 255.;
                let dy = ((y as f32 + 0.5 - mid).abs() - (half - round)).max(0.);
                for x in clip.l..clip.r {
                    let cx = x as f32 + 0.5;
                    let dx = (l + round - cx).max(cx - (r - round)).max(0.);
                    let cover = (round + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                    let a = (light * cover) as usize;
                    if a > 0 {
                        let o = &mut px[((y - from.1) * row + x - from.0) as usize];
                        *o = ui::over(*o, WHITE_LIT[a], 256);
                    }
                }
            }
        }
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
        self.draw_glow(px, row, from, area);
        let clip = area.and(&self.at);
        if clip.empty() {
            return;
        }
        let rows = self.lit.map(|ms| self.rows(ms)).unwrap_or_default();
        for (i, v) in self.list.iter().enumerate() {
            let Some(m) = &v.mask else { continue };
            let (solid, size, glow) = v.was;
            let edge = |y: i32| self.clear(y, glow);
            let rows = if self.on == Some(i) && !self.leaving { &rows[..] } else { &[] };
            let mid = self.place(i);
            // Two steps in the mask are one pixel at full size.
            let step = 2. / size;
            let (w, h) = (m.w as f32 / step, m.h as f32 / step);
            // Shrinks towards the side where the line starts.
            let left = if v.rtl { self.at.r as f32 - w } else { self.at.l as f32 };
            let top = mid - h / 2.;
            let r = Rect::new(left.floor() as i32, top.floor() as i32, (left + w).ceil() as i32, (top + h).ceil() as i32).and(&clip);
            for y in r.t..r.b {
                let a = solid * edge(y);
                if a < 0.004 {
                    continue;
                }
                let ahead = (solid.min(AHEAD) * edge(y) * 256.) as u32;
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
                let row_y = sy / 2.;
                let shine = rows.iter().find(|r| row_y < r.1).or(rows.last()).map(|r| &r.2[..]);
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
                    let fade = match shine {
                        Some(s) => ahead + ((fade - ahead) * s[(x0 as usize >> 1).min(s.len() - 1)] as u32 >> 8),
                        None => fade,
                    };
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
        (0..n).map(|i| Line { at: i as u32 * 3000, text: format!("Line {i} of a song that was made up for this"), ..Default::default() }).collect()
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
    fn lyrics_to_read_fill_the_page_and_stay_where_they_are_put() {
        let mut f = Flow::new(Rect::xywh(20, 132, 360, 290), 1., &song(30), Some(3));
        f.set_kind(Kind::Loose);
        let mut now = 10.;
        run(&mut f, &mut now, 0.1, 60.);
        f.look(100., now);
        run(&mut f, &mut now, 6., 60.);
        assert!(f.away == 100. && f.ends().is_none());
        f.sing(Some(29));
        run(&mut f, &mut now, 2., 60.);
        let low = f.place(29) + f.list[29].high / 2.;
        assert!((330. ..422.).contains(&low), "the last line is at the bottom: {low}");
        let mut short = Flow::new(Rect::xywh(20, 132, 360, 290), 1., &song(2), Some(1));
        let top = |f: &Flow| f.place(0);
        short.set_kind(Kind::Loose);
        let before = top(&short);
        short.sing(None);
        run(&mut short, &mut now, 2., 60.);
        assert_eq!(before, top(&short), "nothing to scroll");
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

    #[test]
    fn words_light_up_in_the_order_they_are_sung() {
        for text in ["So I hung paper lanterns by the pier, one for every year", "پس کنار آب فانوس کاغذی آویختم، یکی برای هر سال"] {
            let mut lines = vec![Line { at: 1000, text: text.into(), ..Default::default() }, Line { at: 7000, text: "next".into(), ..Default::default() }];
            crate::words::guess(&mut lines, 9000);
            let at = Rect::xywh(0, 0, 360, 200);
            let mut f = Flow::new(at, 1., &lines, Some(0));
            f.set_by_word(true);
            let (mut now, mut before, mut seen) = (1., 0., 0);
            for ms in (1000..7000).step_by(4) {
                now += 0.004;
                f.song = (ms as f64, true);
                seen += !f.step(now, true).empty() as i32;
                let here = f.passed(ms as f64);
                assert!(here >= before && here - before < 9., "{before} {here}");
                before = here;
            }
            let rows = f.rows(1200.);
            assert!(rows.len() > 1, "it wraps");
            let ends = |r: &Row| (r.2[..90].iter().map(|v| *v as u32).sum::<u32>(), r.2[270..].iter().map(|v| *v as u32).sum::<u32>());
            let (left, right) = ends(&rows[0]);
            assert!(if lrc::rtl(text) { right > left } else { left > right }, "it starts where reading starts");
            assert!(rows[1].2.iter().all(|v| *v == 0), "the second row waits");
            assert!(f.rows(7000.).iter().all(|r| r.2.iter().filter(|v| **v == 256).count() > 40));
            assert!(seen > 100 && !f.moving(), "at rest once all of it is sung");
            // Paused, it stays where it is.
            f.song = (2000., false);
            f.step(now + 0.1, true);
            assert!(!f.moving() && f.step(now + 0.2, true).empty());
        }
    }
}
