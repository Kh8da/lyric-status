//! The window: the lyrics as they are sung, finding other ones, and settings.

use crate::{
    app::{self, Now, Words},
    card::{self, Card},
    clip, config,
    discord,
    field::{Did, Field},
    float::{self, Float, Panel},
    flow::{Flow, Kind},
    geom::Rect,
    gfx::{self, Align, Canvas, Icon},
    list::Scroll,
    lrc::Line,
    lrclib::Trouble,
    media::Repeat,
    matching::{self, Found},
    menu::{self, Entry},
    pixels::Image,
    setup,
    sync::Take,
    ui::{self, Anim, Glow, Sheet, Swell, HAIR, SOFT, WHITE},
    win,
};
use std::{cell::Cell, ptr::null_mut, rc::Rc};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const CLASS: &str = "LyricStatusWindow";
const SIZE: (f32, f32) = (400., 640.);

/// Timers.
const TIME: usize = 1;
const BLINK: usize = 2;
const GLANCE: usize = 3;

/// Heights at 100%.
const HIT: f32 = 54.;
const ROW: f32 = 48.;
const TALL: f32 = 58.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Now,
    Find,
    Settings,
    Sync,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Id {
    Back,
    Find,
    Settings,
    Close,
    /// The button shown when there are no lyrics.
    Help,
    /// Shows such songs on Discord all the same.
    Anyway,
    /// Gives the lyrics their times.
    Sync,
    /// By line or by word.
    Mode,
    Undo,
    Tap,
    Done,
    Time,
    Shuffle,
    Previous,
    Play,
    Next,
    Repeat,
    Mute,
    Loud,
    OnOff,
    Field,
    Hit(usize),
    /// A line of the lyrics, to jump to.
    Line(usize),
    Bar,
    Paste,
    Remove,
    Way,
    Token,
    Pause,
    Title,
    Always,
    Startup,
    Tint,
    Words,
    Code,
    Donate,
}

/// A switch, and how far over it was last drawn.
struct Switch {
    id: Id,
    on: bool,
    anim: Anim,
    drawn: f32,
}

/// The song as the window shows it, with what depends on the time worked out.
#[derive(Clone, Default)]
struct Shown {
    now: Now,
    at: String,
    /// What is left of it. Empty when nobody knows.
    left: String,
    part: f32,
    how: String,
    line: String,
    /// False when `line` says why there is none.
    live: bool,
}

/// A small movement of its own, from 0 to 1, and how far it was last drawn.
struct Move {
    anim: Anim,
    drawn: f32,
}

/// Which is which: the button being pressed, the skip arrows moving on, the
/// lights of shuffle and repeat, and the loudness opening up.
const PUSH: usize = 0;
const BACK: usize = 1;
const NEXT: usize = 2;
const MIXED: usize = 3;
const ROUND: usize = 4;
const LOUD: usize = 5;

/// Lyrics that are being given their times.
struct Desk {
    take: Take,
    flow: Flow,
    /// From lines, 0, to words, 1.
    mode: Anim,
    mode_drawn: f32,
}

/// What the search has brought.
#[derive(Clone, Copy, PartialEq)]
enum Hunt {
    Idle,
    Asking,
    Done,
    Lost,
}

struct State {
    card: Card,
    page: Page,
    /// The page before and the new one as pictures, while one slides over the other.
    slide: Option<[Image; 2]>,
    enter: Anim,
    /// How far along that is, and whether it goes back to the lyrics.
    t: f32,
    back: bool,
    was: Page,
    hover: Option<Id>,
    /// Where the mouse is, and since when. Lines that glide past a mouse nobody moves
    /// should not light up one after the other.
    mouse: Option<(i32, i32)>,
    stir: f64,
    /// Where the mouse button went down.
    from: (i32, i32),
    glow: Glow,
    down: Option<Id>,
    focus: Option<Id>,
    motion: bool,
    /// The time or the loudness, while the mouse has hold of it.
    held: Option<(Id, f32)>,
    /// How far the time and the loudness have swollen.
    swell: [Swell; 2],
    moves: [Move; 6],
    /// The button that `PUSH` is about.
    pushed: Option<Id>,
    /// Whether the loudness is open, and since when nobody needs it to be.
    wide: bool,
    idle: Option<f64>,

    /// From paused, 0, to playing, 1.
    beat: Anim,
    beat_drawn: f32,
    /// How loud it was before the speaker was pressed.
    before: f32,

    /// Other windows hide it, so moving would be for nobody.
    hidden: bool,
    last: f64,

    shown: Shown,
    /// The song before this one, fading out.
    gone: Option<Shown>,
    swap: Anim,
    swapped: f32,
    cover: Option<Image>,
    old_cover: Option<Image>,
    flow: Flow,
    old_flow: Option<Flow>,
    desk: Option<Desk>,
    /// When the last tap was.
    tapped: f64,
    /// The empty card before and after its colours change, and how far between.
    back_from: Rc<Image>,
    back_to: Rc<Image>,
    back_t: Anim,
    back_at: f64,
    tint: bool,

    field: Field,
    asked: String,
    caret: bool,
    hits: Vec<Found>,
    hunt: Hunt,
    scroll: Scroll,

    switches: Vec<Switch>,
    way: Anim,
    way_drawn: f32,
    /// How far the token's row is open.
    token: Anim,
    token_drawn: f32,
    cfg: config::Config,
}

thread_local!(static OPEN: Cell<HWND> = const { Cell::new(null_mut()) });

pub fn is_open() -> bool {
    !OPEN.get().is_null()
}

fn state<'a>() -> Option<&'a mut State> {
    unsafe { win::state::<State>(OPEN.get()) }
}

/// Opens the window, or brings it to the front, on a page.
pub fn open(page: Page) {
    if let Some(s) = state() {
        s.card.f.stay();
        s.go(page, OPEN.get());
        unsafe {
            if IsIconic(OPEN.get()) != 0 {
                ShowWindow(OPEN.get(), SW_RESTORE);
            }
        }
    } else {
        let c = config::get();
        let card = Card::new(SIZE.0, SIZE.1, c.place);
        let r = card.f.rect;
        let s = State::new(card, snapshot(&app::now()), c, setup::starts_with_windows());
        let h = win::create(CLASS, "Lyric Status", proc_, card::EX_STYLE, card::STYLE, r, s);
        if h.is_null() {
            return;
        }
        OPEN.set(h);
        // Discord may have been opened since the last try.
        discord::look();
        app::listen();
        if let Some(s) = state() {
            s.set_page(page, h);
            s.timers(h);
        }
    }
    present(OPEN.get());
    card::reveal(OPEN.get());
}

/// Shows whatever has changed about the song or the settings.
pub fn refresh() {
    if let Some(s) = state() {
        s.hidden = !win::in_sight(OPEN.get(), s.card.f.rect);
        s.take(snapshot(&app::now()), config::get());
        s.timers(OPEN.get());
        s.card.f.ask(OPEN.get());
    }
}

/// Shows what a search has found.
pub fn hits(r: Result<Vec<Found>, Trouble>) {
    if let Some(s) = state() {
        s.set_hits(r);
        s.card.f.ask(OPEN.get());
    }
}

fn clock_text(ms: f64) -> String {
    let s = (ms / 1000.).max(0.) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The time that is left. It counts down in step with the time that has passed.
fn left_text(at: f64, all: f64) -> String {
    if all > 0. { format!("-{}", clock_text((all / 1000.).floor() * 1000. - (at / 1000.).max(0.).floor() * 1000.)) } else { String::new() }
}

fn snapshot(now: &Now) -> Shown {
    use discord::State::*;
    let c = config::get();
    let (line, live) = app::shown(now);
    let trouble = match &now.discord {
        _ if !c.on => None,
        Some(Closed) => Some("Discord is not open on this PC"),
        Some(NoToken) => Some("Add your token in Settings"),
        Some(BadToken) => Some("Your token no longer works"),
        Some(Offline) => Some("Discord could not be reached"),
        Some(Refused(_)) => Some("Discord turned this down"),
        _ => None,
    };
    let how = match () {
        _ if trouble.is_some() || !live => "On Discord",
        _ if c.status => "Your custom status",
        _ => "Listening to",
    };
    let mut s = Shown {
        how: how.into(), live: live && trouble.is_none(), line: trouble.map_or(line, Into::into), now: now.clone(),
        ..Default::default()
    };
    s.time();
    s
}

impl Shown {
    /// Works out the time again. True when it looks different.
    fn time(&mut self) -> bool {
        let at = app::position(&self.now);
        let all = self.now.song.secs * 1000.;
        let (text, part) = (clock_text(at), if all > 0. { (at / all) as f32 } else { 0. });
        let new = text != self.at || (part - self.part).abs() > 0.0003;
        if new {
            self.left = left_text(at, all);
            (self.at, self.part) = (text, part);
        }
        new
    }
    fn quiet(&self) -> bool {
        self.now.words == Words::Quiet
    }
}

/// What stands in the place of lyrics that are not there.
fn empty(w: Words) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match w {
        Words::Here | Words::Untimed => return None,
        Words::Quiet => ("Play a song", "Any player works, and so does your browser.", ""),
        Words::Looking => ("Looking for lyrics", "", ""),
        Words::Missing => ("No lyrics found", "Search under another name, or paste your own.", "Find lyrics"),
        Words::Removed => ("Lyrics removed", "They stay away until you search again.", "Search again"),
        Words::Offline => ("LRCLib did not answer", "The search starts again by itself in a moment.", "Search again"),
    })
}

// ---- the colours behind everything ----

/// The backdrop, coloured by the cover.
fn backdrop(w: i32, h: i32, cover: Option<&Image>) -> Image {
    let mut img = card::backdrop(w, h);
    let Some(c) = cover else { return img };
    // A few broad patches of colour, blended into each other.
    const N: i32 = 6;
    let few = c.fitted(N, N);
    let cells: Vec<[f32; 3]> = (0..N * N).map(|i| {
        let mut s = [0f32; 3];
        let mut n = 0.;
        for (dx, dy) in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))) {
            let (x, y) = (i % N + dx, i / N + dy);
            if (0..N).contains(&x) && (0..N).contains(&y) {
                let p = few.px[(y * N + x) as usize];
                [16, 8, 0].iter().zip(&mut s).for_each(|(sh, s)| *s += (p >> sh & 255) as f32);
                n += 1.;
            }
        }
        let m = s.map(|v| v / n);
        let grey = m[0] * 0.3 + m[1] * 0.59 + m[2] * 0.11;
        m.map(|v| (grey + (v - grey) * 1.35).clamp(0., 255.))
    }).collect();
    let spot = |v: i32, n: i32| {
        let f = ((v as f32 + 0.5) / n as f32 * N as f32 - 0.5).clamp(0., N as f32 - 1.);
        let i = (f as i32).min(N - 2);
        let t = f - i as f32;
        (i, t * t * (3. - 2. * t))
    };
    let xs: Vec<_> = (0..w).map(|x| spot(x, w)).collect();
    // A fine pattern hides the steps between such close shades.
    const GRAIN: [f32; 16] = [0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.];
    for y in 0..h {
        let (y0, ty) = spot(y, h);
        // The colours along this row, a fifth of their strength.
        let row: [[f32; 3]; N as usize] = std::array::from_fn(|i| {
            let (a, b) = (cells[y0 as usize * N as usize + i], cells[(y0 as usize + 1) * N as usize + i]);
            std::array::from_fn(|c| (a[c] + (b[c] - a[c]) * ty) * 0.2)
        });
        let grain: [f32; 4] = std::array::from_fn(|x| GRAIN[(y as usize & 3) * 4 + x] / 16.);
        let out = &mut img.px[(y * w) as usize..((y + 1) * w) as usize];
        for (x, (p, (x0, tx))) in out.iter_mut().zip(&xs).enumerate() {
            let (a, b) = (row[*x0 as usize], row[*x0 as usize + 1]);
            let one = |c: usize| ((*p >> (16 - 8 * c) & 255) as f32 * 0.8 + a[c] + (b[c] - a[c]) * tx + grain[x & 3]) as i32 as u32;
            *p = 0xFF00_0000 | one(0) << 16 | one(1) << 8 | one(2);
        }
    }
    img
}

fn switch(id: Id, on: bool) -> Switch {
    Switch { id, on, anim: Anim::gliding(on as u8 as f32), drawn: on as u8 as f32 }
}

impl State {
    fn new(card: Card, shown: Shown, cfg: config::Config, startup: bool) -> Self {
        let b = card.bounds();
        let custom = cfg.status as u8 as f32;
        let beat = shown.now.clock.playing as u8 as f32;
        let none = Rc::new(Image::default());
        let mut s = Self {
            card, page: Page::Now, slide: None, enter: Anim::still(1.), t: 1., back: false, was: Page::Now,
            hover: None, mouse: None, stir: 0., from: (0, 0), glow: Glow::default(), down: None, focus: None, motion: ui::motion(),
            held: None, swell: Default::default(), pushed: None, wide: false, idle: None,
            moves: [false, false, false, shown.now.can.shuffle == Some(true), shown.now.can.repeat.is_some_and(|r| r != Repeat::Off), false].map(|on| {
                Move { anim: Anim::still(on as u8 as f32), drawn: on as u8 as f32 }
            }),
            beat: Anim::gliding(beat), beat_drawn: beat, before: 0.5, hidden: false, last: ui::now(),
            shown: Shown::default(), gone: None, swap: Anim::still(1.), swapped: 1., cover: None, old_cover: None,
            flow: Flow::new(b, 1., &[], None), old_flow: None, desk: None, tapped: 0.,
            back_from: none.clone(), back_to: none, back_t: Anim::still(1.), back_at: 0., tint: cfg.tint,
            field: Field::default(), asked: String::new(), caret: false, hits: vec![], hunt: Hunt::Idle, scroll: Scroll::default(),
            switches: vec![
                switch(Id::OnOff, cfg.on), switch(Id::Pause, cfg.clear_on_pause), switch(Id::Title, cfg.title),
                switch(Id::Always, cfg.always), switch(Id::Startup, startup), switch(Id::Tint, cfg.tint), switch(Id::Words, cfg.words),
            ],
            way: Anim::gliding(custom), way_drawn: custom, token: Anim::gliding(custom), token_drawn: custom, cfg,
        };
        s.shown = shown;
        s.field = Field::new(s.field_at(), 14. * s.card.k, &s.name(), "Title, artist or a line");
        s.build();
        s
    }

    fn u(&self, v: f32) -> i32 {
        (v * self.card.k).round() as i32
    }
    /// A rectangle given at 100%: left, top, width, height.
    fn r(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.u(x), self.u(y), self.u(x + w), self.u(y + h))
    }

    /// Makes everything that depends on the size of the window.
    fn build(&mut self) {
        self.flow = self.new_flow(&self.shown.now.lines, self.shown.now.on);
        self.old_flow = None;
        if let Some(mut d) = self.desk.take() {
            d.flow = self.desk_flow(&d.take);
            self.desk = Some(d);
        }
        self.cover = self.fit_cover();
        (self.gone, self.old_cover, self.slide) = (None, None, None);
        self.back_to = self.empty_card();
        self.back_from = self.back_to.clone();
        self.back_t = Anim::still(1.);
        self.card.lay((*self.back_to).clone());
        let text = self.field.text();
        self.field = Field::new(self.field_at(), 14. * self.card.k, &text, "Title, artist or a line");
        self.fit_hits();
    }

    /// The card with nothing on it but the colours of the cover.
    fn empty_card(&self) -> Rc<Image> {
        let b = self.card.bounds();
        Rc::new(self.card.filled(&backdrop(b.r, b.b, self.shown.now.cover.as_deref().filter(|_| self.tint))).img)
    }
    fn new_flow(&self, lines: &[Line], on: Option<usize>) -> Flow {
        let mut f = Flow::new(self.flow_at(), self.card.k, lines, on);
        f.song = self.moment();
        let loose = self.shown.now.words == Words::Untimed;
        f.set_by_word(self.cfg.words && !loose);
        f.set_kind(if loose { Kind::Loose } else { Kind::Sung });
        f
    }
    fn desk_flow(&self, t: &Take) -> Flow {
        let on = t.place(self.moment().0);
        let mut f = Flow::new(self.r(20., 108., 360., 344.), self.card.k, t.texts(), on);
        f.set_by_word(true);
        f.set_kind(Kind::Tapped);
        f
    }
    fn fit_cover(&self) -> Option<Image> {
        let n = self.u(58.);
        self.shown.now.cover.as_ref().map(|c| c.fitted(n, n))
    }
    /// Where in the song it is, and whether it plays.
    fn moment(&self) -> (f64, bool) {
        (app::position(&self.shown.now), self.shown.now.clock.playing)
    }
    /// What to search for when nothing has been typed.
    fn name(&self) -> String {
        // Fewer words find more: no guests, and nothing in brackets.
        let (title, artist) = matching::readings(&self.shown.now.song).swap_remove(0);
        format!("{artist} {title}").trim().into()
    }

    // ---- places ----

    fn song_at(&self) -> Rect {
        self.r(12., 58., 376., 66.)
    }
    /// Where the lyrics go, or what is said about them.
    fn stage_at(&self) -> Rect {
        self.r(20., 132., 360., 322.)
    }
    fn flow_at(&self) -> Rect {
        // Leaves room for the buttons below.
        self.r(20., 132., 360., if self.shown.now.words == Words::Untimed { 270. } else { 322. })
    }
    fn sync_at(&self) -> Rect {
        if self.offers() { self.r(20., 410., 174., 36.) } else { self.r(100., 410., 200., 36.) }
    }
    fn mode_at(&self) -> Rect {
        self.r(18., 62., 364., 34.)
    }
    fn tap_at(&self) -> Rect {
        self.r(84., 562., 232., 60.)
    }
    fn time_at(&self) -> Rect {
        self.r(12., 460., 376., 43.)
    }
    /// The player's buttons.
    fn keys_at(&self) -> Rect {
        self.r(12., 505., 376., 50.)
    }
    /// The speaker next to the song's name. It opens to the left.
    fn mute_at(&self) -> Rect {
        self.r(346., 74., 34., 34.)
    }
    /// The bar of a slider, as left and width at 100%.
    fn slot(&self, id: Id) -> (f32, f32) {
        if id == Id::Time { (22., 356.) } else { (244., 100.) }
    }
    fn help_at(&self) -> Rect {
        self.r(100., 318., 200., 36.)
    }
    fn anyway_at(&self) -> Rect {
        if self.shown.now.words == Words::Untimed { self.r(206., 410., 174., 36.) } else { self.r(100., 362., 200., 36.) }
    }
    /// Whether to offer showing this song without lyrics.
    fn offers(&self) -> bool {
        self.cfg.on && !self.cfg.always && app::bare(&self.shown.now)
    }
    fn strip_at(&self) -> Rect {
        self.r(18., 562., 364., 60.)
    }
    fn field_at(&self) -> Rect {
        self.r(58., 60., 312., 38.)
    }
    fn hits_at(&self) -> Rect {
        self.r(18., 112., 364., 370.)
    }
    fn bar_at(&self) -> Rect {
        let l = self.hits_at();
        Rect::new(l.r - self.u(11.), l.t + self.u(8.), l.r - self.u(4.), l.b - self.u(8.))
    }
    fn hit_at(&self, i: usize) -> Rect {
        let l = self.hits_at();
        let h = self.u(HIT);
        Rect::xywh(l.l, l.t + i as i32 * h - self.scroll.at(), l.w(), h)
    }
    /// Where the rows of the settings start. Two of them are only for the custom status.
    fn rows(&self) -> [f32; 8] {
        let token = 88. + ROW;
        let title = token + TALL * self.token_drawn;
        let pause = title + ROW * self.token_drawn;
        let app = pause + ROW * 2. + 44.;
        [88., token, title, pause, pause + ROW, app, app + ROW, app + ROW * 2.]
    }

    /// Everything on the page that can be clicked, in the order Tab visits it.
    fn items(&self) -> Vec<(Rect, Id)> {
        let mut o = vec![];
        let row = |y: f32| self.r(18., y, 364., ROW);
        match self.page {
            Page::Now => {
                let n = &self.shown.now;
                if empty(n.words).is_some_and(|e| !e.2.is_empty()) {
                    o.push((self.help_at(), Id::Help));
                }
                if n.words == Words::Untimed {
                    o.push((self.sync_at(), Id::Sync));
                }
                if self.offers() {
                    o.push((self.anyway_at(), Id::Anyway));
                }
                self.player(&mut o);
                o.push((self.strip_at(), Id::OnOff));
            }
            Page::Sync => {
                o.push((self.mode_at(), Id::Mode));
                self.player(&mut o);
                o.extend([(self.r(18., 562., 58., 60.), Id::Undo), (self.tap_at(), Id::Tap), (self.r(324., 562., 58., 60.), Id::Done)]);
            }
            Page::Find => {
                o.push((self.r(18., 58., 364., 42.), Id::Field));
                let l = self.hits_at();
                if self.scroll.needed() {
                    o.push((Rect::new(l.r - self.u(16.), l.t, l.r, l.b), Id::Bar));
                }
                let seen = (0..self.hits.len()).map(|i| (self.hit_at(i).and(&l), Id::Hit(i)));
                o.extend(seen.filter(|i| !i.0.empty()));
                if !self.shown.quiet() {
                    o.push((self.r(296., 536., 72., 32.), Id::Paste));
                    if empty(self.shown.now.words).is_none() {
                        o.extend([(self.r(216., 585., 72., 32.), Id::Sync), (self.r(296., 585., 72., 32.), Id::Remove)]);
                    }
                }
            }
            Page::Settings => {
                let [way, token, title, pause, always, startup, tint, words] = self.rows();
                o.push((self.r(160., way + 8., 208., 32.), Id::Way));
                if self.token_drawn > 0.99 {
                    o.extend([(self.r(290., token + 13., 78., 32.), Id::Token), (row(title), Id::Title)]);
                }
                o.extend([(row(pause), Id::Pause), (row(always), Id::Always), (row(startup), Id::Startup), (row(tint), Id::Tint)]);
                o.push((self.r(18., words, 364., TALL), Id::Words));
                o.extend([(self.r(182., 590., 98., 32.), Id::Code), (self.r(288., 590., 94., 32.), Id::Donate)]);
            }
        }
        if self.page != Page::Now {
            o.push((self.r(12., 12., 34., 34.), Id::Back));
        }
        o.extend([(self.r(266., 12., 34., 34.), Id::Find), (self.r(310., 12., 34., 34.), Id::Settings), (self.r(354., 12., 34., 34.), Id::Close)]);
        o
    }

    /// The player's buttons, as far as it has them.
    fn player(&self, o: &mut Vec<(Rect, Id)>) {
        let n = &self.shown.now;
        if self.shown.quiet() {
            return;
        }
        // Giving times is about the song that plays, so that page has no more than it needs.
        let all = self.page == Page::Now;
        if all && n.loud.is_some() {
            if self.wide {
                o.push((self.r(218., 74., 127., 34.), Id::Loud));
            }
            o.push((self.mute_at(), Id::Mute));
        }
        if n.can.seek && n.song.secs > 0. {
            o.push((self.r(16., 462., 368., 23.), Id::Time));
        }
        let keys = [
            (all && n.can.shuffle.is_some(), 40., Id::Shuffle), (n.can.back, 120., Id::Previous), (n.can.toggle, 200., Id::Play),
            (n.can.next, 280., Id::Next), (all && n.can.repeat.is_some(), 360., Id::Repeat),
        ];
        o.extend(keys.into_iter().filter(|b| b.0).map(|(_, x, id)| (self.r(x - 24., 506., 48., 48.), id)));
    }

    fn at(&self, p: (i32, i32)) -> Option<Id> {
        self.items().iter().find(|i| i.0.has(p)).map(|i| i.1).or_else(|| self.line_at(p).map(Id::Line))
    }

    /// The line at a point, if pressing it leads anywhere.
    fn line_at(&self, p: (i32, i32)) -> Option<usize> {
        let n = &self.shown.now;
        (self.page == Page::Now && self.slide.is_none() && n.can.seek && n.words == Words::Here).then(|| self.flow.seen_at(p))?
    }

    /// Lights up the line under the mouse.
    fn point(&mut self, now: f64) {
        if let (Some(p), None | Some(Id::Line(_))) = (self.mouse, self.hover) {
            let still = self.stir == 0. || self.shown.now.clock.playing && now - self.stir > 2.5;
            self.hover = if still { None } else { self.at(p) };
        }
        let line = |id: Option<Id>| if let Some(Id::Line(i)) = id { Some(i) } else { None };
        // Held down, it stays the same line even while they glide on.
        let held = line(self.down);
        self.flow.point(held.or(line(self.hover)), held.is_some());
    }

    // ---- changes ----

    /// Takes over the song and the settings as they are now.
    fn take(&mut self, new: Shown, cfg: config::Config) {
        let now = ui::now();
        let old = std::mem::replace(&mut self.shown, new);
        let (a, b) = (&old.now, &self.shown.now);
        let other_song = a.turn != b.turn;
        let other_cover = match (&a.cover, &b.cover) {
            (Some(a), Some(b)) => !Rc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if !Rc::ptr_eq(&a.lines, &b.lines) || a.words != b.words {
            let mut flow = self.new_flow(&b.lines, b.on);
            flow.enter();
            let mut gone = std::mem::replace(&mut self.flow, flow);
            gone.leave();
            self.old_flow = Some(gone).filter(|g| self.moves() && !g.is_empty());
        } else if a.on != b.on {
            self.flow.sing(b.on);
        }
        if other_song || other_cover || a.words != b.words {
            let cover = self.fit_cover();
            self.old_cover = std::mem::replace(&mut self.cover, cover);
            self.swap = if self.moves() { Anim::play(0., 1., now, 0.32) } else { Anim::still(1.) };
            self.swapped = self.swap.at(now);
            self.gone = Some(old).filter(|_| self.moves());
            let parts = [self.song_at(), self.stage_at(), self.time_at(), self.keys_at(), self.strip_at()];
            self.card.f.touch(parts);
            if self.page != Page::Now {
                self.card.f.stale();
            }
        } else {
            if (&old.at, &old.left, old.part) != (&self.shown.at, &self.shown.left, self.shown.part) {
                self.card.f.touch([self.time_at()]);
            }
            if (&old.how, &old.line, old.live) != (&self.shown.how, &self.shown.line, self.shown.live) {
                self.card.f.touch([self.strip_at()]);
            }
            if (old.now.can, old.now.loud) != (self.shown.now.can, self.shown.now.loud) {
                self.card.f.touch([self.song_at(), self.time_at(), self.keys_at()]);
            }
        }
        let can = self.shown.now.can;
        for (i, on) in [(MIXED, can.shuffle == Some(true)), (ROUND, can.repeat.is_some_and(|r| r != Repeat::Off))] {
            self.moves[i].anim.go(on as u8 as f32, now, if self.moves() { 0.22 } else { 0. });
        }
        self.beat.go(self.shown.now.clock.playing as u8 as f32, now, if self.moves() { 0.22 } else { 0. });
        // Another song needs its own times. Players may say nothing for a moment
        // while they start a song again.
        let left = |t: &Take| !self.shown.quiet() && (&t.song.title, &t.song.artist) != (&self.shown.now.song.title, &self.shown.now.song.artist);
        if self.desk.as_ref().is_some_and(|d| left(&d.take)) {
            self.go(Page::Now, OPEN.get());
        }
        if other_cover || cfg.tint != self.tint {
            self.tint = cfg.tint;
            let next = self.empty_card();
            let at = self.back_t.at(now);
            self.back_from = if at < 1. { Rc::new(ui::between(&self.back_from, &self.back_to, at)) } else { self.back_to.clone() };
            self.back_to = next;
            self.back_t = if self.moves() { Anim::play(0., 1., now, 0.7) } else { Anim::still(1.) };
        }
        if cfg != self.cfg {
            if cfg.words != self.cfg.words {
                self.flow.set_by_word(cfg.words && self.shown.now.words != Words::Untimed);
            }
            self.cfg = cfg;
            self.card.f.touch([self.stage_at()]);
            let c = &self.cfg;
            for (id, on) in [
                (Id::OnOff, c.on), (Id::Pause, c.clear_on_pause), (Id::Title, c.title), (Id::Always, c.always), (Id::Tint, c.tint), (Id::Words, c.words),
            ] {
                self.turn(id, on);
            }
            let (to, secs) = (self.cfg.status as u8 as f32, if self.motion { 0.36 } else { 0. });
            self.way.go(to, now, secs);
            self.token.go(to, now, secs);
            if self.page == Page::Settings {
                self.card.f.stale();
            }
        }
        self.fresh_slide();
    }

    fn turn(&mut self, id: Id, on: bool) {
        if let Some(s) = self.switches.iter_mut().find(|s| s.id == id && s.on != on) {
            s.on = on;
            s.anim.go(on as u8 as f32, ui::now(), if self.motion { 0.32 } else { 0. });
        }
    }

    fn go(&mut self, page: Page, h: HWND) {
        if page == self.page {
            return;
        }
        self.finish_slide();
        let old = self.motion.then(|| self.layer());
        self.was = self.page;
        self.back = page == Page::Now || self.page == Page::Sync || (self.page == Page::Settings && page == Page::Find);
        self.set_page(page, h);
        if let Some(old) = old {
            self.slide = Some([old, self.layer()]);
            self.enter = Anim::gliding(0.);
            self.enter.go(1., ui::now(), 0.4);
            self.t = 0.;
        }
    }

    /// Something changed on the page that is sliding in as a picture.
    fn fresh_slide(&mut self) {
        if let Some([old, _]) = self.slide.take() {
            self.slide = Some([old, self.layer()]);
        }
    }

    fn finish_slide(&mut self) {
        (self.slide, self.t, self.enter) = (None, 1., Anim::still(1.));
        self.card.f.stale();
    }

    fn set_page(&mut self, page: Page, h: HWND) {
        self.page = page;
        self.card.f.stale();
        if let Some(d) = self.desk.take_if(|_| page != Page::Sync) {
            app::keep(&d.take);
        }
        (self.hover, self.down, self.focus) = (None, None, None);
        if page == Page::Find {
            // Something typed before stays, unless it was only the last song's name.
            if self.field.is_empty() || self.field.text() == self.asked {
                let name = self.name();
                self.field.set(&name);
            }
            self.field.all();
            self.focus = Some(Id::Field);
            if self.field.text() != self.asked {
                self.search();
            }
        }
        self.timers(h);
    }

    fn search(&mut self) {
        let words = self.field.text().trim().to_string();
        if words.is_empty() {
            return;
        }
        self.asked = self.field.text();
        self.hunt = Hunt::Asking;
        self.card.f.touch([self.hits_at()]);
        if !cfg!(test) {
            app::search(words);
        }
    }

    fn set_hits(&mut self, r: Result<Vec<Found>, Trouble>) {
        self.hunt = if r.is_ok() { Hunt::Done } else { Hunt::Lost };
        self.hits = r.unwrap_or_default();
        self.scroll.top();
        self.fit_hits();
        self.fresh_slide();
        self.card.f.touch([self.hits_at()]);
    }

    fn fit_hits(&mut self) {
        let (all, room) = (self.hits.len() as i32 * self.u(HIT), self.hits_at().h());
        self.scroll.fit(all, room);
    }

    /// Sets the timers this page needs, and only those.
    fn timers(&self, h: HWND) {
        unsafe {
            if self.sings() && self.shown.now.clock.playing {
                SetTimer(h, TIME, 125, None);
            } else {
                KillTimer(h, TIME);
            }
            match GetCaretBlinkTime() {
                t @ 100..=5000 if self.focus == Some(Id::Field) => SetTimer(h, BLINK, t, None),
                _ => KillTimer(h, BLINK) as usize,
            };
            match self.flow.ends() {
                Some(t) => SetTimer(h, GLANCE, ((t - ui::now()) * 1000.).max(1.) as u32 + 10, None),
                None => KillTimer(h, GLANCE) as usize,
            };
        }
    }

    // ---- motion ----

    /// Moves everything along and marks what has to be drawn again.
    fn tick(&mut self) {
        let now = ui::now();
        let dt = (now - self.last).clamp(0., 0.05) as f32;
        self.last = now;
        if self.slide.is_some() {
            self.t = self.enter.at(now);
            if self.enter.busy(now) {
                self.card.f.stale();
            } else {
                self.finish_slide();
            }
        }
        let on_now = self.page == Page::Now;
        let song = self.moment();
        if let Some(d) = &mut self.desk {
            d.flow.song = song;
            let on = d.take.place(song.0);
            if let Some(i) = on {
                d.flow.mark(i, d.take.marks(i));
            }
            d.flow.sing(on);
            let r = d.flow.step(now, self.motion && !self.hidden);
            d.flow.prepare();
            self.card.f.touch([r]);
            let mode = d.mode.at(now);
            if mode != d.mode_drawn {
                d.mode_drawn = mode;
                let r = self.mode_at();
                self.card.f.touch([r]);
            }
        }
        let moves = self.moves();
        self.flow.song = song;
        self.point(now);
        let flows = self.flow.step(now, moves).or(&self.old_flow.as_mut().map_or(Rect::default(), |f| f.step(now, moves)));
        self.flow.prepare();
        // They may have moved on under the mouse.
        self.point(now);
        if self.old_flow.as_ref().is_some_and(|f| !f.moving()) {
            self.old_flow = None;
        }
        let mut parts = vec![];
        if on_now && !flows.empty() {
            parts.push(flows);
        }
        let beat = self.beat.at(now);
        if beat != self.beat_drawn {
            self.beat_drawn = beat;
            if self.sings() {
                parts.push(self.keys_at());
                parts.extend(self.desk.as_ref().map(|_| self.tap_at()));
            }
        }
        self.widen(now);
        for i in 0..self.moves.len() {
            let at = self.moves[i].anim.at(now);
            if at != self.moves[i].drawn {
                self.moves[i].drawn = at;
                if self.sings() {
                    parts.extend([self.keys_at(), self.song_at()]);
                }
            }
        }
        let swapped = self.swap.at(now);
        if swapped != self.swapped {
            self.swapped = swapped;
            if on_now {
                parts.extend([self.song_at(), self.stage_at(), self.time_at()]);
            }
            if swapped == 1. {
                (self.gone, self.old_cover) = (None, None);
            }
        }
        // Colours change slowly, so sixty steps a second look perfectly smooth.
        let t = self.back_t.at(now);
        if !Rc::ptr_eq(&self.back_from, &self.back_to) && (now - self.back_at > 0.015 || t == 1.) {
            self.back_at = now;
            if t == 1. {
                self.back_from = self.back_to.clone();
                self.card.lay((*self.back_to).clone());
            } else {
                self.card.lay(ui::between(&self.back_from, &self.back_to, t));
            }
        }
        if self.page == Page::Find {
            let was = self.scroll.at();
            if self.scroll.step(now, dt, self.motion) || self.scroll.at() != was {
                parts.push(self.hits_at());
            }
        }
        let items = self.items();
        for i in 0..self.switches.len() {
            let at = self.switches[i].anim.at(now);
            if at != self.switches[i].drawn {
                self.switches[i].drawn = at;
                parts.extend(items.iter().filter(|r| r.1 == self.switches[i].id).map(|r| r.0));
            }
        }
        let (way, token) = (self.way.at(now), self.token.at(now));
        if (way, token) != (self.way_drawn, self.token_drawn) {
            (self.way_drawn, self.token_drawn) = (way, token);
            if self.page == Page::Settings {
                self.card.f.stale();
            }
        }
        if !parts.is_empty() {
            self.fresh_slide();
        }
        let on = self.hover.and_then(|h| items.iter().find(|i| i.1 == h));
        self.glow.aim(on.map(|(r, id)| (*r, matches!(id, Id::Back | Id::Find | Id::Settings | Id::Close | Id::Hit(_) | Id::Previous | Id::Play | Id::Next))), 15. * self.card.k, self.motion);
        let rects: Vec<Rect> = items.iter().map(|i| i.0).collect();
        let lit = self.glow.step(now, &rects);
        for (i, r) in [self.time_at(), self.song_at()].into_iter().enumerate() {
            if self.swell[i].step(self.swells(i), now, self.motion) && self.sings() {
                parts.push(r);
            }
        }
        parts.extend(lit);
        self.card.f.touch(parts);
    }

    /// Whether the time, 0, or the loudness, 1, is under the mouse or held.
    fn swells(&self, i: usize) -> bool {
        let id = [Id::Time, Id::Loud][i];
        self.hover == Some(id) || self.held.is_some_and(|h| h.0 == id)
    }

    /// Opens the loudness while the mouse or the keyboard is on it, and closes it
    /// a moment later, so a slip of the hand does not.
    fn widen(&mut self, now: f64) {
        let about = |id: Option<Id>| matches!(id, Some(Id::Mute | Id::Loud));
        let here = self.page == Page::Now && !self.shown.quiet() && self.shown.now.loud.is_some();
        let want = here && (about(self.hover) || about(self.focus) || about(self.held.map(|h| h.0)));
        let was = self.wide;
        if want {
            (self.wide, self.idle) = (true, None);
        } else if self.wide {
            let since = *self.idle.get_or_insert(now);
            if !here || now - since > 0.35 {
                (self.wide, self.idle) = (false, None);
            }
        }
        if self.wide != was {
            self.moves[LOUD].anim.go(self.wide as u8 as f32, now, if self.motion { 0.34 } else { 0. });
        }
    }

    /// Whether the page has the player's buttons.
    fn sings(&self) -> bool {
        matches!(self.page, Page::Now | Page::Sync)
    }

    /// Whether anyone would see things move.
    fn moves(&self) -> bool {
        self.motion && !self.hidden
    }

    fn moving(&self) -> bool {
        let now = ui::now();
        let on_now = self.page == Page::Now && (self.flow.moving() || self.old_flow.is_some() || self.swap.busy(now));
        on_now
            || self.sings() && (self.beat.busy(now) || self.idle.is_some() || self.moves.iter().any(|m| m.anim.busy(now)))
            || self.desk.as_ref().is_some_and(|d| d.flow.moving() || d.mode.busy(now))
            || self.slide.is_some()
            || !Rc::ptr_eq(&self.back_from, &self.back_to)
            || self.glow.moving()
            || (0..2).any(|i| !self.swell[i].rests(self.swells(i)))
            || self.way.busy(now)
            || self.switches.iter().any(|s| s.anim.busy(now))
            || self.page == Page::Find && self.scroll.busy()
    }

    // ---- looks ----

    /// The page without the header, on a clear sheet.
    fn layer(&self) -> Image {
        let b = self.card.bounds();
        let mut img = Image::new(b.r, b.b);
        self.contents(&mut Sheet { px: &mut img.px, at: b, area: b });
        img
    }

    fn contents(&self, s: &mut Sheet) {
        match self.page {
            Page::Now => {
                self.now_page(s);
                let (row, from) = (s.at.w(), (s.at.l, s.at.t));
                for f in self.old_flow.iter().chain([&self.flow]) {
                    f.draw(s.px, row, from, s.area);
                }
            }
            Page::Find => s.draw(|c| self.find_page(c)),
            Page::Settings => s.draw(|c| self.settings_page(c)),
            Page::Sync => {
                self.sync_page(s);
                if let Some(d) = &self.desk {
                    d.flow.draw(s.px, s.at.w(), (s.at.l, s.at.t), s.area);
                }
            }
        }
    }

    fn title(p: Page) -> &'static str {
        match p {
            Page::Now => "Lyric Status",
            Page::Find => "Find lyrics",
            Page::Settings => "Settings",
            Page::Sync => "Sync lyrics",
        }
    }

    fn header(&self, c: &Canvas) {
        let k = self.card.k;
        let bar = self.r(0., 0., 400., 58.);
        self.glow.draw(c, bar, 9. * k);
        // The logo makes way for an arrow back.
        let home = |p: Page| p == Page::Now;
        let away = match (home(self.was), home(self.page)) {
            (true, true) => 0.,
            (false, false) => 1.,
            (true, false) => self.t,
            (false, true) => 1. - self.t,
        };
        if away < 1. {
            gfx::logo(c, self.r(18., 16., 26., 26.), 1. - away, 0.);
        }
        let name = |p: Page, a: f32| c.label(Self::title(p), self.r(54., 0., 200., 58.), 14.5 * k, true, ui::fade(WHITE, a), Align::Left);
        // One name is gone before the next one comes.
        name(self.was, 1. - self.t * 2.);
        name(self.page, self.t * 2. - 1.);
        for (r, id) in self.items() {
            let hot = self.glow.level(r);
            let icon = match id {
                Id::Back => Icon::Back,
                Id::Find => Icon::Find,
                Id::Settings => Icon::Sliders,
                Id::Close => Icon::Close,
                _ => continue,
            };
            let here = matches!((id, self.page), (Id::Find, Page::Find) | (Id::Settings, Page::Settings));
            let (n, a) = (18. * k, if id == Id::Back { away } else { 1. });
            let (x, y) = ((r.l + r.r) as f32 / 2., (r.t + r.b) as f32 / 2.);
            let color = if here { WHITE } else { ui::mix(SOFT, 0xFFFF_FFFF, hot) };
            c.icon(icon, x - n / 2., y - n / 2., n, ui::fade(color, a));
            self.ring(c, id, r, 9.);
        }
    }

    fn ring(&self, c: &Canvas, id: Id, r: Rect, radius: f32) {
        if self.focus == Some(id) {
            card::focus_ring(c, r.grow(-self.u(3.)), radius * self.card.k, self.card.k);
        }
    }

    fn small_button(&self, c: &Canvas, id: Id, text: &str) {
        let Some((r, _)) = self.items().into_iter().find(|i| i.1 == id) else { return };
        let k = self.card.k;
        let r2 = if self.down == Some(id) { r.grow(-(k.round() as i32)) } else { r };
        c.round(r2, 9. * k, ui::mix(0x0DFF_FFFF, 0x24FF_FFFF, self.glow.level(r)), HAIR);
        c.label(text, r2, 13. * k, false, WHITE, Align::Center);
        if self.focus == Some(id) {
            card::focus_ring(c, r, 9. * k, k);
        }
    }

    fn switch_at(&self, c: &Canvas, id: Id, y: f32) {
        let level = self.items().iter().find(|i| i.1 == id).map_or(0., |i| self.glow.level(i.0));
        let t = self.switches.iter().find(|s| s.id == id).map_or(0., |s| s.drawn);
        card::toggle(c, self.r(326., y - 12., 42., 24.), t, level, self.card.k);
    }

    fn now_page(&self, sheet: &mut Sheet) {
        let k = self.card.k;
        let t = self.swapped;
        let songs = |c: &Canvas| {
            // The song before fades out while this one fades in.
            if let Some(g) = &self.gone {
                self.song(c, g, self.old_cover.as_ref(), 1. - t);
            }
            self.song(c, &self.shown, self.cover.as_ref(), if self.gone.is_some() { t } else { 1. });
        };
        let bare = |s: &Shown| empty(s.now.words).is_some();
        sheet.part(self.r(0., 50., 400., 82.), songs);
        if !self.shown.quiet() && self.shown.now.loud.is_some() {
            sheet.part(self.song_at(), |c| self.loudness(c));
        }
        if bare(&self.shown) || self.gone.as_ref().is_some_and(bare) {
            sheet.part(self.stage_at(), songs);
        }
        if self.shown.now.words == Words::Untimed {
            let r = self.r(0., 402., 400., 52.);
            sheet.part(r, |c| {
                self.wide_button(c, Id::Sync, "Sync with the song", self.sync_at(), true);
                if self.offers() {
                    self.wide_button(c, Id::Anyway, "Show on Discord", self.anyway_at(), false);
                }
            });
        }
        self.controls(sheet);
        let s = &self.shown;
        let strip = self.strip_at();
        sheet.part(strip.grow(self.u(4.)), |c| {
            self.panel(c, strip);
            c.label(&s.how, self.r(32., 572., 284., 17.), 11.5 * k, false, SOFT, Align::Left);
            c.label(&s.line, self.r(32., 588., 284., 22.), 13.5 * k, false, if s.live { WHITE } else { SOFT }, Align::Left);
            self.switch_at(c, Id::OnOff, 592.);
            self.ring(c, Id::OnOff, strip, 11.);
        });
    }

    /// The time and the player's buttons.
    fn controls(&self, sheet: &mut Sheet) {
        if !self.shown.quiet() {
            sheet.part(self.time_at(), |c| self.time(c));
            sheet.part(self.keys_at(), |c| self.keys(c));
        }
    }

    fn wide_button(&self, c: &Canvas, id: Id, text: &str, r: Rect, main: bool) {
        let k = self.card.k;
        card::big_button(c, text, r, main, self.glow.level(r), self.down == Some(id), k * 0.95);
        self.ring(c, id, r, 12.);
    }

    fn sync_page(&self, sheet: &mut Sheet) {
        let k = self.card.k;
        let Some(d) = &self.desk else { return };
        let track = self.mode_at();
        sheet.part(track.grow(self.u(4.)), |c| {
            c.round(track, 11. * k, 0x990E_0F12, HAIR);
            let half = |x: f32| self.r(21. + x, 65., 179., 28.);
            let t = d.mode_drawn;
            ui::tabs(c, [half(0.), half(179.)], ["Line by line", "Word by word"], (t, t * (1. - t) * 40. * k), 8. * k, 13. * k, k);
            self.ring(c, Id::Mode, track, 8.);
        });
        self.controls(sheet);
        sheet.part(self.r(12., 556., 376., 74.), |c| {
            for (r, id) in self.items() {
                let icon = match id {
                    Id::Undo => Icon::Undo,
                    Id::Done => Icon::Check,
                    _ => continue,
                };
                let hot = self.glow.level(r);
                let r2 = if self.down == Some(id) { r.grow(-(k.round() as i32)) } else { r };
                c.round(r2, 14. * k, ui::mix(0x14FF_FFFF, 0x2AFF_FFFF, hot), 0);
                c.round_edge(r2, 14. * k, 0x2EFF_FFFF, 0x12FF_FFFF);
                let n = 21. * k;
                c.icon(icon, (r.l + r.r) as f32 / 2. - n / 2., (r.t + r.b) as f32 / 2. - n / 2., n, ui::mix(SOFT, 0xFFFF_FFFF, hot));
                self.ring(c, id, r, 14.);
            }
            let plays = self.shown.now.clock.playing;
            let (what, how) = match (plays, d.take.by_word) {
                (false, _) => ("Play", "Then tap along with the singing"),
                (_, false) => ("Tap", "or press Space as each line starts"),
                (_, true) => ("Tap", "or press Space as each word starts"),
            };
            let r = self.tap_at();
            let hot = self.glow.level(r);
            let r2 = if self.down == Some(Id::Tap) { r.grow(-self.u(2.)) } else { r };
            c.round(r2.shift(0, self.u(2.)), 15. * k, 0x4D00_0000, 0);
            c.round(r2, 15. * k, ui::mix(0xFFE9_E9ED, 0xFFFF_FFFF, hot), 0);
            c.label(what, Rect { t: r.t + self.u(9.), b: r.t + self.u(33.), ..r }, 16. * k, true, ui::INK, Align::Center);
            c.label(how, Rect { t: r.t + self.u(32.), b: r.t + self.u(50.), ..r }, 12. * k, false, 0xB3000000 | ui::INK & 0xFF_FFFF, Align::Center);
            self.ring(c, Id::Tap, r, 15.);
        });
    }

    /// Marks the line or word that begins now. Paused, it starts the music instead.
    fn tap(&mut self, h: HWND) -> After {
        if !self.shown.now.clock.playing {
            return after(app::play_or_pause);
        }
        let ms = self.moment().0;
        self.tapped = ui::now();
        if self.desk.as_mut().is_some_and(|d| d.take.tap(ms)) {
            self.go(Page::Now, h);
        }
        None
    }

    fn undo(&mut self) -> After {
        let was = self.desk.as_mut()?.take.undo()?;
        // Back to just before it, to try again.
        self.shown.now.can.seek.then(|| Box::new(move || app::seek(was as f64 - 2500.)) as Box<dyn FnOnce()>)
    }

    /// How much the mouse is on something, or has hold of it.
    fn lit(&self, id: Id) -> f32 {
        if let Some(i) = [Id::Time, Id::Loud].iter().position(|s| *s == id) {
            return self.swell[i].at();
        }
        self.items().iter().find(|i| i.1 == id).map_or(0., |i| self.glow.level(i.0))
    }

    /// A thick bar that is filled up to `part`. It swells under the mouse.
    fn slider(&self, c: &Canvas, (x, w): (f32, f32), y: f32, part: f32, hot: f32, solid: f32) {
        let k = self.card.k;
        // It grows to the sides too, as if it came closer.
        let (l, top, w, h) = ui::bar((x, w), y, hot, k);
        c.round_at((l, top, w, h), h / 2., ui::fade(ui::mix(0x2EFF_FFFF, 0x3DFF_FFFF, hot), solid));
        let full = w * part.clamp(0., 1.);
        if full > 0.2 {
            c.within((l, top, w, h), h / 2., || c.round_at((l, top, full, h), 0., ui::fade(ui::mix(0xD9FF_FFFF, 0xFFFF_FFFF, hot), solid)));
        }
    }

    fn time(&self, c: &Canvas) {
        let (s, k) = (&self.shown, self.card.k);
        let all = s.now.song.secs * 1000.;
        let held = self.held.filter(|h| h.0 == Id::Time).map(|h| h.1);
        let hot = self.lit(Id::Time);
        let color = ui::mix(SOFT, 0xFFFF_FFFF, hot);
        let (at, left) = match held {
            Some(p) => (clock_text(p as f64 * all), left_text(p as f64 * all, all)),
            None => (s.at.clone(), s.left.clone()),
        };
        c.label(&at, self.r(22., 484., 100., 17.), 12. * k, false, color, Align::Left);
        if !left.is_empty() {
            c.label(&left, self.r(278., 484., 100., 17.), 12. * k, false, color, Align::Right);
            self.slider(c, self.slot(Id::Time), 473.5, held.unwrap_or(s.part), hot, 1.);
        }
        for (r, id) in self.items().into_iter().filter(|i| i.1 == Id::Time) {
            self.ring(c, id, r, 8.);
        }
    }

    /// How large a button is drawn while it is pressed.
    fn size(&self, id: Id) -> f32 {
        if self.pushed == Some(id) { 1. - 0.14 * self.moves[PUSH].drawn } else { 1. }
    }

    fn keys(&self, c: &Canvas) {
        let k = self.card.k;
        self.glow.draw(c, self.keys_at(), 24. * k);
        for (r, id) in self.items() {
            let hot = self.glow.level(r);
            let (mx, my) = ((r.l + r.r) as f32 / 2., (r.t + r.b) as f32 / 2.);
            let size = self.size(id) * k;
            let icon = |i: Icon, n: f32, color: u32| c.icon(i, mx - n * size / 2., my - n * size / 2., n * size, color);
            let main = ui::mix(0xF2FF_FFFF, 0xFFFF_FFFF, hot);
            match id {
                Id::Play => {
                    // One shrinks away while the other grows in its place.
                    let t = self.beat_drawn;
                    for (i, a) in [(Icon::Play, 1. - t), (Icon::Pause, t)] {
                        let a = ((a - 0.3) / 0.7).max(0.);
                        if a > 0. {
                            icon(i, 35. * (0.6 + 0.4 * a), ui::fade(main, a));
                        }
                    }
                }
                Id::Previous | Id::Next => {
                    let forward = id == Id::Next;
                    let n = 31. * size;
                    c.skip(forward, mx - n / 2., my - n / 2., n, self.moves[if forward { NEXT } else { BACK }].drawn, main);
                }
                Id::Shuffle | Id::Repeat => {
                    let on = self.moves[if id == Id::Shuffle { MIXED } else { ROUND }].drawn;
                    let light = 0.17 * on + 0.08 * hot;
                    if light > 0. {
                        c.dot(mx, my, 17. * size, ui::fade(0xFFFF_FFFF, light));
                    }
                    let i = match (id, self.shown.now.can.repeat) {
                        (Id::Shuffle, _) => Icon::Shuffle,
                        (_, Some(Repeat::One)) => Icon::Once,
                        _ => Icon::Repeat,
                    };
                    icon(i, 21., ui::mix(ui::mix(0x99FF_FFFF, 0xE6FF_FFFF, hot), 0xFFFF_FFFF, on));
                }
                _ => continue,
            }
            self.ring(c, id, r.grow(-self.u(3.)), 21.);
        }
    }

    /// A round button with a speaker. The mouse opens it into a bar like the time's, with
    /// a smaller speaker at its quiet end.
    fn loudness(&self, c: &Canvas) {
        let k = self.card.k;
        let (t, m) = (self.moves[LOUD].drawn, self.mute_at());
        let (over, hot) = (self.glow.level(m), self.lit(Id::Loud));
        // The button makes way for the bar, and only shows again under the mouse.
        c.round(m, 17. * k, ui::fade(0xFFFF_FFFF, 0.09 * (1. - t) + 0.07 * over), 0);
        if t > 0. {
            // It grows out of the speaker.
            let (x, w) = self.slot(Id::Loud);
            let l = x + w * (1. - t);
            let solid = (t * 1.6).min(1.);
            self.slider(c, (l, w * t), 91., self.loud(), hot, solid);
            let shown = ((t - 0.5) * 2.).max(0.);
            let color = ui::mix(0x99FF_FFFF, 0xFFFF_FFFF, hot);
            c.icon(Icon::Soft, (l - 16. - 2. * hot) * k, 83. * k, 16. * k, ui::fade(color, shown));
        }
        let i = match self.loud() {
            v if v < 0.005 => Icon::Quiet,
            v if v < 0.5 => Icon::Low,
            _ => Icon::Loud,
        };
        let n = 18. * k * self.size(Id::Mute);
        let (mx, my) = ((m.l + m.r) as f32 / 2., (m.t + m.b) as f32 / 2.);
        c.icon(i, mx - n / 2., my - n / 2., n, ui::mix(0xCCFF_FFFF, 0xFFFF_FFFF, over.max(hot)));
        self.ring(c, Id::Mute, m.grow(-self.u(1.)), 16.);
        if self.focus == Some(Id::Loud) {
            self.ring(c, Id::Loud, self.r(219., 77., 126., 28.), 12.);
        }
    }

    /// A line about the song. Its end dissolves where the loudness opens.
    fn about(&self, c: &Canvas, text: &str, r: Rect, size: f32, bold: bool, color: u32) {
        let t = self.moves[LOUD].drawn;
        if t <= 0. || self.shown.now.loud.is_none() {
            return c.label(text, r, size, bold, color, Align::Left);
        }
        let step = self.u(3.).max(1);
        // The letters themselves fade, so whatever is behind them stays as it is.
        // They are out of the way before the bar gets there.
        let from = self.u(344. - 162. * (t * 1.4).min(1.));
        c.inside(Rect { r: from.min(r.r), ..r }, || c.label(text, r, size, bold, color, Align::Left));
        for i in 0..10 {
            let l = from + i * step;
            let part = Rect { l, r: (l + step).min(r.r), ..r };
            if part.l < part.r {
                c.inside(part, || c.label(text, r, size, bold, ui::fade(color, 1. - (i as f32 + 0.5) / 10.), Align::Left));
            }
        }
    }

    fn loud(&self) -> f32 {
        self.held.filter(|h| h.0 == Id::Loud).map(|h| h.1).or(self.shown.now.loud).unwrap_or(0.)
    }

    /// Where the mouse has a slider now, from 0 to 1.
    fn slid(&self, id: Id, x: i32) -> f32 {
        let (l, w) = self.slot(id);
        ((x as f32 / self.card.k - l) / w).clamp(0., 1.)
    }

    /// Takes hold of a slider, or moves it along.
    fn hold(&mut self, id: Id, x: i32) -> After {
        let v = self.slid(id, x);
        self.held = Some((id, v));
        self.card.f.touch([self.time_at(), self.song_at()]);
        // The song only jumps once it is let go, but loudness should be heard.
        if id == Id::Loud { after(move || app::set_loud(v)) } else { None }
    }

    /// Moves a slider by a little, with a key or the wheel.
    fn nudge(&self, id: Id, up: bool) -> After {
        let by = if up { 1. } else { -1. };
        let n = &self.shown.now;
        match id {
            Id::Time if n.can.seek => {
                let to = app::position(n) + by * 5000.;
                after(move || app::seek(to))
            }
            Id::Loud | Id::Mute if n.loud.is_some() => {
                let to = self.loud() + by as f32 * 0.05;
                after(move || app::set_loud(to))
            }
            _ => None,
        }
    }

    /// The song's name and cover, and a word about missing lyrics.
    fn song(&self, c: &Canvas, s: &Shown, cover: Option<&Image>, a: f32) {
        let k = self.card.k;
        if a <= 0. {
            return;
        }
        if !s.quiet() {
            let at = self.r(20., 62., 58., 58.);
            if c.sees(self.song_at()) {
                for (g, dy, dark) in [(5., 5., 0x0Au32), (3., 4., 0x12), (1., 2., 0x1C)] {
                    c.round(at.grow(self.u(g)).shift(0, self.u(dy)), (12. + g) * k, ui::fade(dark << 24, a), 0);
                }
                match cover {
                    Some(i) => c.round_image(at, 12. * k, i, a),
                    None => {
                        c.round(at, 12. * k, ui::fade(0xFF2C_2D33, a), 0);
                        c.icon(Icon::Music, at.l as f32 + 16. * k, at.t as f32 + 16. * k, 26. * k, ui::fade(0x80FF_FFFF, a));
                    }
                }
                c.round(at, 12. * k, 0, ui::fade(0x24FF_FFFF, a));
            }
            let named = !s.now.song.artist.is_empty();
            let room = if s.now.loud.is_some() { 244. } else { 288. };
            self.about(c, &s.now.song.title, self.r(92., if named { 69. } else { 79. }, room, 24.), 17. * k, true, ui::fade(WHITE, a));
            self.about(c, &s.now.song.artist, self.r(92., 92., room, 19.), 13. * k, false, ui::fade(SOFT, a));
        }
        if let Some((title, about, button)) = empty(s.now.words) {
            // Quiet has the whole window to itself, so it sits a little higher.
            let y = if s.quiet() { 252. } else { 238. };
            c.label(title, self.r(20., y, 360., 32.), 21. * k, true, ui::fade(WHITE, a), Align::Center);
            c.paragraph(about, self.r(60., y + 37., 280., 40.), 13. * k, false, ui::fade(SOFT, a), Align::Center);
            let old = self.gone.as_ref().is_some_and(|g| std::ptr::eq(g, s));
            let both = [
                (Id::Help, button, self.help_at(), true, !button.is_empty()),
                (Id::Anyway, "Show on Discord anyway", self.anyway_at(), false, self.offers()),
            ];
            for (id, text, r, main, _) in both.into_iter().filter(|b| b.4 && !old) {
                self.wide_button(c, id, text, r, main);
            }
        }
    }

    /// A raised, slightly see-through group.
    fn panel(&self, c: &Canvas, r: Rect) {
        let k = self.card.k;
        c.round(r.shift(0, 1), 13. * k, 0x4000_0000, 0);
        c.round(r, 13. * k, 0x9923_2428, 0);
        c.round_edge(r, 13. * k, 0x24FF_FFFF, 0x0DFF_FFFF);
    }

    fn find_page(&self, c: &Canvas) {
        let k = self.card.k;
        let live = self.focus == Some(Id::Field);
        let at = self.r(18., 58., 364., 42.);
        if c.sees(at) {
            c.round(at, 12. * k, 0x990E_0F12, if live { 0x99FF_FFFF } else { HAIR });
            c.icon(Icon::Find, at.l as f32 + 13. * k, at.t as f32 + 12. * k, 18. * k, SOFT);
            self.field.draw(c, live, self.caret);
        }

        let l = self.hits_at();
        if c.sees(l) {
            let high = (self.hits.len() as i32 * self.u(HIT)).min(l.h());
            if self.hits.is_empty() || self.hunt == Hunt::Lost {
                let text = match self.hunt {
                    Hunt::Idle => "Type a title, an artist or a line you remember, then press Enter.",
                    Hunt::Asking => "Searching…",
                    Hunt::Lost => "LRCLib did not answer. Press Enter to try again.",
                    Hunt::Done => "Nothing found. Fewer words often find more.",
                };
                c.paragraph(text, self.r(70., 262., 260., 60.), 13. * k, false, SOFT, Align::Center);
            } else {
                self.panel(c, Rect { b: l.t + high, ..l });
                let area = (l.l as f32, l.t as f32, l.w() as f32, high as f32);
                c.within(area, 13. * k, || {
                    self.glow.draw(c, l, 0.);
                    let dim = if self.hunt == Hunt::Asking { 0.45 } else { 1. };
                    for (i, f) in self.hits.iter().enumerate() {
                        let r = self.hit_at(i);
                        if !r.touches(&l) {
                            continue;
                        }
                        if i > 0 {
                            c.fill(Rect::xywh(r.l + self.u(14.), r.t, r.w() - self.u(28.), 1), 0x12FF_FFFF);
                        }
                        let line = |x: f32, y: f32, right: f32, h: f32| Rect::new(r.l + self.u(x), r.t + self.u(y), r.r - self.u(right), r.t + self.u(y + h));
                        c.label(&f.title, line(14., 8., 122., 20.), 13.5 * k, false, ui::fade(WHITE, dim), Align::Left);
                        c.label(&f.artist, line(14., 27., 122., 18.), 12. * k, false, ui::fade(SOFT, dim), Align::Left);
                        let times = if f.words.is_some() { "By word" } else if f.synced.is_some() { "Synced" } else { "No times" };
                        c.label(times, line(200., 0., 62., HIT), 12. * k, false, ui::fade(SOFT, dim), Align::Right);
                        if f.secs > 0. {
                            c.label(&clock_text(f.secs * 1000.), line(200., 0., 18., HIT), 12. * k, false, ui::fade(SOFT, dim), Align::Right);
                        }
                        self.ring(c, Id::Hit(i), r, 9.);
                    }
                    self.scroll.draw(c, self.bar_at(), k);
                });
            }
        }

        c.label("Your own lyrics", self.r(22., 496., 300., 20.), 13. * k, true, SOFT, Align::Left);
        self.panel(c, self.r(18., 524., 364., 98.));
        let quiet = self.shown.quiet();
        let about = if quiet { "Play the song first" } else { "Copy them anywhere, with or without times" };
        self.row(c, 524., 56., "Paste lyrics", about);
        c.fill(Rect::xywh(self.u(32.), self.u(579.), self.u(336.), 1), 0x12FF_FFFF);
        let here = empty(self.shown.now.words).is_none();
        self.row(c, 579., 43., if here { "Lyrics for this song" } else { "No lyrics for this song" }, "");
        self.small_button(c, Id::Paste, "Paste");
        self.small_button(c, Id::Sync, "Sync");
        self.small_button(c, Id::Remove, "Remove");
    }

    /// A row's name, with a word about it underneath.
    fn row(&self, c: &Canvas, y: f32, h: f32, name: &str, about: &str) {
        let k = self.card.k;
        if about.is_empty() {
            c.label(name, self.r(32., y, 260., h), 13.5 * k, false, WHITE, Align::Left);
        } else {
            let top = y + (h - 39.) / 2.;
            c.label(name, self.r(32., top, 260., 21.), 13.5 * k, false, WHITE, Align::Left);
            c.label(about, self.r(32., top + 20., 262., 18.), 12. * k, false, SOFT, Align::Left);
        }
    }

    fn settings_page(&self, c: &Canvas) {
        let k = self.card.k;
        let [way, token, title, pause, always, startup, tint, words] = self.rows();
        let rule = |y: f32| c.fill(Rect::xywh(self.u(32.), self.u(y), self.u(336.), 1), 0x12FF_FFFF);
        let head = |s: &str, y: f32| c.label(s, self.r(22., y, 300., 20.), 13. * k, true, SOFT, Align::Left);
        let flip = |id: Id, y: f32, h: f32, name: &str, about: &str| {
            if y != startup {
                rule(y);
            }
            self.row(c, y, h, name, about);
            self.switch_at(c, id, y + h / 2.);
            self.ring(c, id, self.r(18., y, 364., h), 9.);
        };

        head("Discord", way - 28.);
        self.panel(c, self.r(18., way, 364., always + ROW - way));
        self.row(c, way, ROW, "Show as", "");
        let track = self.r(160., way + 8., 208., 32.);
        c.round(track, 10. * k, 0xFF16_171A, 0x12FF_FFFF);
        let half = |x: f32| self.r(163. + x, way + 11., 101., 26.);
        // Stretches a little on its way over.
        let pull = (self.way_drawn * (1. - self.way_drawn)) * 40. * k;
        ui::tabs(c, [half(0.), half(101.)], ["Activity", "Custom status"], (self.way_drawn, pull), 8. * k, 12.5 * k, k);
        self.ring(c, Id::Way, track, 7.);

        if self.token_drawn > 0. {
            // The rows below uncover these two as they move down.
            c.inside(self.r(18., token, 364., pause - token), || {
                rule(token);
                let saved = !self.cfg.token.is_empty();
                c.label(if saved { "Discord token, encrypted" } else { "Discord token" }, self.r(32., token + 9., 250., 21.), 13.5 * k, false, WHITE, Align::Left);
                c.label("Can get your account banned", self.r(32., token + 29., 250., 18.), 12. * k, false, 0xFFFF_B86B, Align::Left);
                self.small_button(c, Id::Token, if saved { "Remove" } else { "Paste" });
                flip(Id::Title, title.max(token + TALL), ROW, "Song title before each line", "");
            });
        }
        flip(Id::Pause, pause, ROW, "Clear when paused", "");
        flip(Id::Always, always, ROW, "Show songs without lyrics", "");

        head("App", startup - 28.);
        self.panel(c, self.r(18., startup, 364., ROW * 2. + TALL));
        flip(Id::Startup, startup, ROW, "Start with Windows", "");
        flip(Id::Tint, tint, ROW, "Colour from the cover", "");
        flip(Id::Words, words, TALL, "Word by word", "Exact for some songs, a good guess for others");
        let beta = Rect::xywh(self.u(38.) + gfx::width("Word by word", 13.5 * k, false).ceil() as i32, self.u(words + 12.), self.u(36.), self.u(17.));
        c.round(beta, 5. * k, 0x1FFF_FFFF, 0);
        c.label("Beta", beta, 11. * k, true, WHITE, Align::Center);

        c.label("Made by Kh8da", self.r(22., 588., 170., 20.), 13.5 * k, true, WHITE, Align::Left);
        c.label(concat!("Version ", env!("CARGO_PKG_VERSION")), self.r(22., 606., 170., 18.), 12. * k, false, SOFT, Align::Left);
        self.small_button(c, Id::Code, "My GitHub");
        self.small_button(c, Id::Donate, "");
        let r = self.r(288., 590., 94., 32.);
        c.icon(Icon::Heart, r.l as f32 + 13. * k, r.t as f32 + 8. * k, 16. * k, WHITE);
        c.label("Donate", Rect { l: r.l + self.u(36.), ..r }, 13. * k, false, WHITE, Align::Left);
    }
}

impl Panel for State {
    fn float(&mut self) -> &mut Float {
        &mut self.card.f
    }

    fn paint(&self, s: &mut Sheet) {
        if let Some([old, new]) = &self.slide {
            let far = 34. * self.card.k;
            let sign = if self.back { 1. } else { -1. };
            let t = self.t;
            s.lay(old, ((sign * far * t).round() as i32, 0), (1. - t * 2.2).max(0.));
            s.lay(new, ((-sign * far * (1. - t)).round() as i32, 0), ((t - 0.25) / 0.75).max(0.));
        } else {
            self.contents(s);
        }
        s.part(self.r(0., 0., 400., 58.), |c| self.header(c));
    }
}

fn present(h: HWND) {
    let Some(s) = (unsafe { win::state::<State>(h) }) else { return };
    s.tick();
    let more = s.moving();
    if float::present(s, h, more) {
        unsafe { DestroyWindow(h) };
    }
}

// ---- what clicks and keys do ----

/// Runs something that may change this very window, after the state is let go of.
type After = Option<Box<dyn FnOnce()>>;

fn after(f: impl FnOnce() + 'static) -> After {
    Some(Box::new(f))
}

fn press(s: &mut State, h: HWND, id: Id) -> After {
    let toggled = |s: &State, id: Id| s.switches.iter().find(|x| x.id == id).is_some_and(|x| !x.on);
    match id {
        Id::Back => s.go(Page::Now, h),
        // Pressing the same button again goes back.
        Id::Find => s.go(if s.page == Page::Find { Page::Now } else { Page::Find }, h),
        Id::Settings => s.go(if s.page == Page::Settings { Page::Now } else { Page::Settings }, h),
        Id::Close => s.card.f.leave(),
        Id::Line(i) => {
            let Some(at) = s.shown.now.lines.get(i).map(|l| l.at as f64) else { return None };
            s.flow.home();
            // Until the mouse moves again, the lines gliding past it stay dark.
            (s.stir, s.hover) = (0., None);
            return after(move || app::play_from(at));
        }
        Id::Help if s.shown.now.words == Words::Missing => s.go(Page::Find, h),
        Id::Help => return after(app::search_again),
        Id::Anyway => return after(|| app::change(|c| c.always = true)),
        Id::Sync => return after(sync),
        Id::Mode => {
            if let Some(d) = &mut s.desk {
                d.take.by_word = !d.take.by_word;
                d.mode.go(d.take.by_word as u8 as f32, ui::now(), if s.motion { 0.36 } else { 0. });
            }
        }
        Id::Undo => return s.undo(),
        Id::Tap => return s.tap(h),
        Id::Done => s.go(Page::Now, h),
        Id::Play => return after(app::play_or_pause),
        Id::Previous | Id::Next => {
            let forward = id == Id::Next;
            if s.moves() {
                s.moves[if forward { NEXT } else { BACK }].anim = Anim::play(0., 1., ui::now(), 0.45);
            }
            return after(move || app::skip(forward));
        }
        Id::Shuffle => return after(app::shuffle),
        Id::Repeat => return after(app::repeat),
        Id::Mute => {
            let v = s.loud();
            let to = if v > 0.005 { 0. } else { s.before };
            if v > 0.005 {
                s.before = v;
            }
            return after(move || app::set_loud(to));
        }
        Id::OnOff => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.on = on));
        }
        Id::Pause => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.clear_on_pause = on));
        }
        Id::Title => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.title = on));
        }
        Id::Always => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.always = on));
        }
        Id::Words => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.words = on));
        }
        Id::Tint => {
            let on = toggled(s, id);
            return after(move || app::change(|c| c.tint = on));
        }
        Id::Startup => {
            let on = toggled(s, id);
            if setup::set_start_with_windows(on) {
                s.turn(id, on);
            } else {
                return after(|| crate::note::show("Windows did not allow that change."));
            }
        }
        Id::Way => {
            let custom = !s.cfg.status;
            return after(move || app::change(|c| c.status = custom));
        }
        Id::Token if s.cfg.token.is_empty() => return after(app::paste_token),
        Id::Token => return after(|| app::change(|c| c.token.clear())),
        Id::Hit(i) => {
            let Some(f) = s.hits.get(i).cloned() else { return None };
            if !s.shown.quiet() {
                s.go(Page::Now, h);
            }
            return after(move || app::use_found(&f));
        }
        Id::Paste => {
            return after(|| {
                if app::paste_lyrics() {
                    open(Page::Now);
                }
            })
        }
        Id::Remove => return after(app::remove_lyrics),
        Id::Code => return after(|| app::browse(setup::MAKER)),
        Id::Donate => return after(|| app::browse(setup::DONATE)),
        Id::Field | Id::Bar | Id::Time | Id::Loud => {}
    }
    None
}

/// Opens the page where lyrics get their times.
fn sync() {
    let (h, take) = (OPEN.get(), app::take());
    let (Some(s), Some(take)) = (state(), take) else { return };
    let mut flow = s.desk_flow(&take);
    flow.song = s.moment();
    s.desk = Some(Desk { take, flow, mode: Anim::gliding(0.), mode_drawn: 0. });
    s.go(Page::Sync, h);
    s.card.f.stale();
    present(h);
}

fn all_lines(lines: &[Line]) -> String {
    lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\r\n")
}

/// Does something to the text box from a menu.
fn edit(f: fn(&mut Field, HWND) -> Did) {
    let h = OPEN.get();
    if let Some(s) = state() {
        f(&mut s.field, h);
        s.focus = Some(Id::Field);
        s.caret = true;
        s.card.f.stale();
        s.timers(h);
        present(h);
    }
}

/// The menu for whatever is at `p`.
fn entries(s: &State, p: (i32, i32)) -> Vec<Entry> {
    let on = s.at(p);
    let mut v = vec![];
    let copy = |name: &str, text: String| Entry::new(Icon::Copy, name, move || app::copy(&text));
    let n = &s.shown.now;
    match (s.page, on) {
        (Page::Find, Some(Id::Field)) => {
            if s.field.has_selection() {
                v.push(Entry::new(Icon::Cut, "Cut", || edit(Field::cut)).keys("Ctrl+X"));
                v.push(Entry::new(Icon::Copy, "Copy", || edit(|f, h| {
                    f.copy(h);
                    Did::Nothing
                })).keys("Ctrl+C"));
            }
            if clip::has_text() {
                v.push(Entry::new(Icon::Paste, "Paste", || edit(Field::paste)).keys("Ctrl+V"));
            }
            if !s.field.is_empty() {
                v.push(Entry::new(Icon::All, "Select all", || edit(|f, _| {
                    f.all();
                    Did::Moved
                })).keys("Ctrl+A"));
            }
            if !v.is_empty() {
                return v;
            }
        }
        (Page::Find, Some(Id::Hit(i))) => {
            if let Some(f) = s.hits.get(i).cloned() {
                let words = all_lines(&f.lines());
                let name = format!("{} {}", f.artist, f.title);
                if !s.shown.quiet() {
                    v.push(Entry::new(Icon::Check, "Use for this song", move || {
                        app::use_found(&f);
                        open(Page::Now);
                    }));
                }
                v.push(copy("Copy lyrics", words));
                v.push(copy("Copy artist and title", name));
                return v;
            }
        }
        (Page::Now, _) if !s.shown.quiet() && s.song_at().has(p) => {
            v.push(copy("Copy title", n.song.title.clone()));
            if !n.song.artist.is_empty() {
                v.push(copy("Copy artist and title", s.name()));
            }
            v.push(Entry::new(Icon::Again, "Search again", app::search_again).split());
            return v;
        }
        (Page::Now, Some(Id::OnOff)) => {
            if s.shown.live {
                v.push(copy("Copy line", s.shown.line.clone()));
            }
            v.push(app::switch_entry());
            return v;
        }
        (Page::Sync, _) => {
            v.push(Entry::new(Icon::Undo, "Take back the last tap", || {
                if let Some(f) = state().and_then(|s| s.undo()) {
                    f();
                }
                refresh();
            }).keys("Backspace"));
            v.push(Entry::new(Icon::Check, "Save and go back", || open(Page::Now)).keys("Esc"));
            v.push(Entry::new(Icon::Close, "Go back without saving", || {
                if let Some(d) = state().and_then(|s| s.desk.as_mut()) {
                    d.take.forget();
                }
                open(Page::Now);
            }).split());
            return v;
        }
        (Page::Now, _) if empty(n.words).is_none() && s.flow_at().has(p) => {
            if let Some(i) = s.flow.line_at(p) {
                let at = n.lines[i].at as f64;
                if n.can.seek && n.words == Words::Here {
                    v.push(Entry::new(Icon::Play, "Play from here", move || app::play_from(at)));
                }
                v.push(copy("Copy line", n.lines[i].text.clone()));
            }
            v.push(copy("Copy all lyrics", all_lines(&n.lines)));
            v.push(Entry::new(Icon::Wave, if n.words == Words::Here { "Sync again by tapping" } else { "Sync with the song" }, sync));
            v.push(Entry::new(Icon::Find, "Find other lyrics", || open(Page::Find)).split());
            v.push(Entry::new(Icon::Trash, "Remove lyrics", app::remove_lyrics));
            return v;
        }
        _ => {}
    }
    if s.sings() && n.can.toggle {
        v.push(app::play_entry());
        if n.can.next {
            v.push(Entry::new(Icon::Next, "Next song", || app::skip(true)));
        }
        if n.can.back {
            v.push(Entry::new(Icon::Previous, "Previous song", || app::skip(false)));
        }
    }
    v.push(app::switch_entry().split());
    if s.page != Page::Find {
        v.push(Entry::new(Icon::Find, "Find lyrics", || open(Page::Find)).split());
    }
    if s.page != Page::Settings {
        v.push(Entry::new(Icon::Sliders, "Settings", || open(Page::Settings)));
    }
    v.push(Entry::new(Icon::Close, "Close window", || unsafe {
        PostMessageW(OPEN.get(), WM_CLOSE, 0, 0);
    }).split());
    v.push(Entry::new(Icon::Power, "Quit Lyric Status", app::quit));
    v
}

/// Keys that move between the results. True when one was used.
fn arrows(s: &mut State, vk: u16) -> bool {
    let n = s.hits.len();
    let to = match (s.focus, vk) {
        (Some(Id::Field) | None, VK_DOWN) if n > 0 => Some(0),
        (Some(Id::Hit(i)), VK_DOWN) if i + 1 < n => Some(i + 1),
        (Some(Id::Hit(0)), VK_UP) => None,
        (Some(Id::Hit(i)), VK_UP) => Some(i - 1),
        _ => return false,
    };
    s.focus = to.map_or(Some(Id::Field), |i| Some(Id::Hit(i)));
    if let Some(i) = to {
        let h = s.u(HIT) as f32;
        s.scroll.reveal(i as f32 * h, (i + 1) as f32 * h);
    }
    true
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = win::state::<State>(h) else {
        return DefWindowProcW(h, msg, w, l);
    };
    let menu_at = match msg {
        // The parts that move the window have a menu too.
        WM_NCRBUTTONUP => {
            let p = win::point(l);
            Some((p.0 - s.card.f.rect.l, p.1 - s.card.f.rect.t))
        }
        WM_RBUTTONUP => Some(s.card.f.local(l)),
        WM_KEYDOWN if w as u16 == VK_APPS => {
            let r = s.items().into_iter().find(|i| Some(i.1) == s.focus).map_or(s.flow_at(), |i| i.0);
            Some(((r.l + r.r) / 2, (r.t + r.b) / 2))
        }
        _ => None,
    };
    if let Some(p) = menu_at {
        if s.at(p) == Some(Id::Field) && s.focus != Some(Id::Field) {
            s.focus = Some(Id::Field);
            s.card.f.stale();
            present(h);
        }
        let v = entries(win::state::<State>(h).unwrap(), p);
        menu::open(v);
        return 0;
    }
    let me: *const State = s;
    let k = s.card.k;
    if let Some(r) = s.card.handle(h, msg, l, |_, p| (*me).at(p).is_some()) {
        if s.card.k != k {
            s.build();
        }
        if msg == WM_EXITSIZEMOVE || msg == WM_DPICHANGED {
            let r = s.card.f.rect;
            present(h);
            let _ = config::update(|c| c.place = Some((r.l, r.t)));
        }
        return r;
    }
    let mut then: After = None;
    match msg {
        win::WM_FRAME => {
            s.card.f.frame();
            present(h);
            return 0;
        }
        WM_TIMER => {
            match w {
                TIME if s.shown.time() => {
                    s.hidden = !win::in_sight(h, s.card.f.rect);
                    s.card.f.touch([s.time_at()]);
                }
                BLINK => {
                    let t = GetCaretBlinkTime().max(100) as f64 / 1000.;
                    s.caret = ((ui::now() - s.field.since) / t + 0.1) as i64 % 2 == 0;
                    s.card.f.touch([s.field_at()]);
                }
                GLANCE => s.timers(h),
                _ => return 0,
            }
            present(h);
            return 0;
        }
        WM_MOUSEMOVE => {
            s.hidden = false;
            let p = s.card.f.local(l);
            win::watch_leave(h);
            // Windows also says this when only the picture has changed.
            if s.mouse != Some(p) {
                (s.mouse, s.stir) = (Some(p), ui::now());
            }
            let far = (p.0 - s.from.0).abs().max((p.1 - s.from.1).abs()) as f32;
            if matches!(s.down, Some(Id::Line(_))) && far > 5. * s.card.k {
                // Pulling at a line moves the window, as it does everywhere else.
                (s.down, s.hover, s.mouse) = (None, None, None);
                let at = win::point(l);
                let at = (at.0 - p.0 + s.from.0, at.1 - p.1 + s.from.1);
                s.card.f.ask(h);
                PostMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, (at.1 << 16 | at.0 & 0xFFFF) as LPARAM);
                return 0;
            }
            if let Some((id, _)) = s.held {
                let then = s.hold(id, p.0);
                s.card.f.ask(h);
                if let Some(f) = then {
                    f();
                }
                return 0;
            }
            if s.down == Some(Id::Field) {
                s.field.drag_to(p.0);
                s.caret = true;
                s.card.f.touch([s.field_at()]);
                s.card.f.ask(h);
            } else if s.scroll.drag(p.1, s.bar_at(), s.card.k) {
                s.card.f.touch([s.hits_at()]);
                s.card.f.ask(h);
            }
            let on = s.at(p);
            if on != s.hover {
                if (on == Some(Id::Bar)) != (s.hover == Some(Id::Bar)) {
                    s.scroll.near(on == Some(Id::Bar));
                }
                s.hover = on;
                s.card.f.ask(h);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            if s.hover == Some(Id::Bar) {
                s.scroll.near(false);
            }
            (s.hover, s.mouse) = (None, None);
            s.card.f.ask(h);
            return 0;
        }
        WM_MOUSEWHEEL => {
            let turn = (w >> 16) as i16 as f32 / 120.;
            if let Some(id @ (Id::Loud | Id::Mute)) = s.hover {
                if let Some(f) = s.nudge(id, turn > 0.) {
                    f();
                }
                return 0;
            }
            match s.page {
                Page::Now if !s.flow.is_empty() => {
                    s.stir = ui::now();
                    s.flow.look(-turn * 96. * s.card.k, ui::now());
                    s.timers(h);
                }
                Page::Find => {
                    s.scroll.by(-turn * 108. * s.card.k);
                    s.hover = None;
                }
                _ => return 0,
            }
            s.card.f.ask(h);
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let p = s.card.f.local(l);
            (s.down, s.from) = (s.at(p), p);
            if let Some(Id::Shuffle | Id::Previous | Id::Play | Id::Next | Id::Repeat | Id::Mute) = s.down {
                s.pushed = s.down;
                s.moves[PUSH].anim.go(1., ui::now(), if s.motion { 0.1 } else { 0. });
            }
            s.focus = s.focus.filter(|f| *f == Id::Field && s.down != Some(Id::Close) && s.page == Page::Find);
            match s.down {
                Some(Id::Field) => {
                    s.focus = Some(Id::Field);
                    s.field.press_at(p.0, msg == WM_LBUTTONDBLCLK);
                    s.caret = true;
                    SetCapture(h);
                }
                Some(Id::Bar) => {
                    s.scroll.grab(p.1, s.bar_at(), s.card.k);
                    SetCapture(h);
                }
                Some(id @ (Id::Time | Id::Loud)) => {
                    SetCapture(h);
                    then = s.hold(id, p.0);
                }
                // At once, so it is on the beat.
                Some(Id::Tap) => then = s.tap(h),
                _ => {}
            }
            s.timers(h);
        }
        WM_LBUTTONUP => {
            let p = s.card.f.local(l);
            let on = s.at(p);
            if s.scroll.let_go() {
                s.scroll.near(on == Some(Id::Bar));
            }
            let down = s.down.take();
            s.moves[PUSH].anim.go(0., ui::now(), if s.motion { 0.35 } else { 0. });
            if let Some((id, v)) = s.held.take() {
                ReleaseCapture();
                s.hover = on;
                if id == Id::Time {
                    let to = v as f64 * s.shown.now.song.secs * 1000.;
                    then = after(move || app::seek(to));
                }
            } else if matches!(down, Some(Id::Field | Id::Bar)) {
                ReleaseCapture();
            } else if let Some(id) = down.filter(|d| (on == Some(*d) || matches!(d, Id::Line(_))) && *d != Id::Tap) {
                then = press(s, h, id);
            }
        }
        WM_CAPTURECHANGED => {
            s.scroll.let_go();
            (s.down, s.held) = (None, None);
            s.moves[PUSH].anim.go(0., ui::now(), 0.);
        }
        WM_CHAR if s.focus == Some(Id::Field) => {
            if s.field.char(w as u16) == Did::Nothing {
                return 0;
            }
            s.caret = true;
        }
        WM_KEYDOWN => {
            let vk = w as u16;
            let again = l & (1 << 30) != 0;
            let in_field = s.focus == Some(Id::Field);
            if in_field {
                if s.field.key(h, vk) != Did::Nothing {
                    s.caret = true;
                    s.timers(h);
                    s.card.f.stale();
                    present(h);
                    return 0;
                }
            }
            match vk {
                VK_TAB => {
                    let ids: Vec<Id> = s.items().iter().map(|i| i.1).filter(|i| *i != Id::Bar).collect();
                    s.focus = win::next_focus(&ids, s.focus);
                    if s.focus == Some(Id::Field) {
                        s.field.all();
                    }
                }
                VK_UP | VK_DOWN if s.page == Page::Find => {
                    if !arrows(s, vk) {
                        return 0;
                    }
                }
                VK_UP | VK_DOWN if matches!(s.focus, Some(Id::Loud | Id::Mute)) => then = s.nudge(Id::Loud, vk == VK_UP),
                VK_UP | VK_DOWN if s.page == Page::Now => {
                    s.flow.look(if vk == VK_UP { -48. } else { 48. } * s.card.k, ui::now());
                }
                VK_LEFT | VK_RIGHT if s.sings() && s.focus != Some(Id::Mode) => {
                    then = s.nudge(s.focus.filter(|f| matches!(f, Id::Loud | Id::Mute)).unwrap_or(Id::Time), vk == VK_RIGHT);
                }
                VK_LEFT | VK_RIGHT if matches!(s.focus, Some(Id::Way | Id::Mode)) && !again => then = s.focus.and_then(|f| press(s, h, f)),
                // Holding any of these down counts once.
                _ if again => return 0,
                VK_SPACE if s.page == Page::Sync => {
                    s.down = Some(Id::Tap);
                    then = s.tap(h);
                }
                VK_BACK if s.page == Page::Sync => {
                    s.down = Some(Id::Undo);
                    then = s.undo();
                }
                VK_ESCAPE if s.page == Page::Now => s.card.f.leave(),
                VK_ESCAPE => s.go(Page::Now, h),
                VK_RETURN if in_field => s.search(),
                VK_RETURN | VK_SPACE if !in_field => {
                    let play = Id::Play;
                    // One tap too many at the end of a song should not pause it.
                    let free = vk == VK_SPACE && s.page == Page::Now && s.shown.now.can.toggle && ui::now() - s.tapped > 2.;
                    let Some(id) = s.focus.or(free.then_some(play)) else { return 0 };
                    then = press(s, h, id);
                }
                _ if win::held(VK_CONTROL) && vk == b'F' as u16 => s.go(Page::Find, h),
                _ => return 0,
            }
            s.timers(h);
        }
        WM_KEYUP if s.page == Page::Sync && matches!((w as u16, s.down), (VK_SPACE, Some(Id::Tap)) | (VK_BACK, Some(Id::Undo))) => s.down = None,
        WM_IME_STARTCOMPOSITION if s.focus == Some(Id::Field) => {
            let at = s.card.f.blank.at;
            s.field.place_ime(h, (at.l, at.t));
            return DefWindowProcW(h, msg, w, l);
        }
        WM_SETCURSOR => {
            let shape = match s.hover {
                Some(Id::Field) => IDC_IBEAM,
                Some(Id::Bar) | None => IDC_ARROW,
                _ => IDC_HAND,
            };
            SetCursor(LoadCursorW(null_mut(), shape));
            return 1;
        }
        // Drawn again when it comes back from being minimized.
        WM_SIZE => {}
        WM_CLOSE => s.card.f.leave(),
        WM_NCDESTROY => {
            if let Some(d) = s.desk.take() {
                app::keep(&d.take);
            }
            OPEN.set(null_mut());
            drop(win::take::<State>(h));
            app::rest_soon();
            return 0;
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    s.card.f.stale();
    present(h);
    if let Some(f) = then {
        f();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clock::{Clock, Report}, lrc, matching::Song, media, pixels};

    /// A made-up cover: a low sun over water.
    fn cover(warm: bool) -> Rc<Image> {
        let n = 176;
        let mut img = Image::new(n, n);
        for (i, p) in img.px.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % n) as f32 / n as f32, (i as i32 / n) as f32 / n as f32);
            let sun = ((x - 0.62).powi(2) + (y - 0.42).powi(2)).sqrt() < 0.2 && y < 0.6;
            let (r, g, b) = match (sun, warm) {
                (true, true) => (255., 214., 150.),
                (true, false) => (232., 240., 255.),
                (_, true) => (210. - y * 150., 96. - y * 40., 80. + y * 60.),
                (_, false) => (30. + x * 30., 70. + y * 90., 120. + y * 60.),
            };
            *p = 0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
        }
        Rc::new(img)
    }

    fn song(persian: bool) -> Now {
        let en = "The harbour lights went out before the rain\nI kept your number written on my hand\n♪\nSo I hung paper lanterns by the pier, one for every year\nAnd the water learned to carry them alone\nTell the morning I will be there soon\nTell the tide it never took my shoes";
        let fa = "چراغ بندر پیش از باران خاموش شد\nنامت را کف دستم نوشته بودم\n♪\nپس کنار آب فانوس کاغذی آویختم، یکی برای هر سال\nو آب یاد گرفت آن‌ها را تنها ببرد\nبه صبح بگو زود می‌رسم\nبه موج بگو کفشم را نبرد";
        let lines: Vec<Line> = (if persian { fa } else { en }).lines().enumerate().map(|(i, t)| Line { at: 10_000 + i as u32 * 6000, text: t.into(), ..Default::default() }).collect();
        let (title, artist) = if persian { ("فانوس‌های کاغذی", "نورا وال") } else { ("Paper Lanterns", "Nora Vale") };
        let mut clock = Clock::default();
        clock.restart(Report { at: 30_000., age: 0., playing: false, rate: 1., stamp: 1 }, ui::now() * 1000., true);
        Now {
            song: Song { title: title.into(), artist: artist.into(), secs: 208., ..Default::default() },
            turn: 1 + persian as u32, cover: Some(cover(!persian)), web_cover: None, clock, piece: None,
            can: media::Can { toggle: true, next: true, back: true, seek: true, shuffle: Some(false), repeat: Some(Repeat::Off) }, loud: Some(0.6), words: Words::Here,
            on: lrc::at(&lines, 30_000.), lines: Rc::new(lines), discord: None,
        }
    }

    /// The same song, before anyone gave it its times.
    fn untimed(persian: bool) -> Now {
        let mut n = song(persian);
        let mut lines: Vec<Line> = n.lines.iter().filter(|l| l.text != lrc::BREAK).map(|l| Line { at: lrc::LATER, ..l.clone() }).collect();
        crate::words::spread(&mut lines, 208_000);
        (n.on, n.words, n.lines) = (lrc::at(&lines, 30_000.), Words::Untimed, lines.into());
        n
    }

    /// Opens the page for giving them, with a few taps done.
    fn tapping(s: &mut State, by_word: bool) {
        let lines: Vec<Line> = s.shown.now.lines.iter().map(|l| Line { at: lrc::LATER, ..l.clone() }).collect();
        let mut take = Take::new(s.shown.now.song.clone(), &lines);
        take.by_word = by_word;
        for ms in [21_000., 23_000., 25_000., 26_000., 27_000., 27_500., 28_000., 28_500.].into_iter().take(if by_word { 8 } else { 3 }) {
            take.tap(ms);
        }
        let flow = s.desk_flow(&take);
        let t = by_word as u8 as f32;
        s.desk = Some(Desk { take, flow, mode: Anim::gliding(t), mode_drawn: t });
        s.go(Page::Sync, null_mut());
    }

    fn shown(n: &Now) -> Shown {
        let mut s = snapshot(n);
        // Paused, so the time in the picture never changes, but shown as if it played.
        if let Some(i) = n.on.filter(|_| n.words == Words::Here) {
            (s.line, s.live, s.how) = (n.lines[i].text.clone(), true, "Listening to".into());
        }
        s
    }

    fn window(n: &Now, k: f32) -> State {
        let c = Card::at(Rect::xywh(0, 0, (SIZE.0 * k) as i32, (SIZE.1 * k) as i32), k, SIZE);
        State::new(c, shown(n), config::Config::default(), true)
    }

    fn found(n: usize) -> Vec<Found> {
        let names = ["Paper Lanterns", "Paper Lanterns (Live at the Old Harbour, With Everybody Singing)", "فانوس‌های کاغذی", "Lanterns"];
        (0..n).map(|i| Found {
            title: names[i % 4].into(), artist: ["Nora Vale", "Nora Vale", "نورا وال", "The Paper Kites Club"][i % 4].into(), secs: 208. - i as f64 * 3.,
            synced: (i % 3 != 2).then(|| "[00:01]x".into()), plain: Some("x".into()), ..Default::default()
        }).collect()
    }

    fn settle(s: &mut State) {
        // Everything moves on the real clock, so give it time to come to rest.
        for _ in 0..400 {
            s.tick();
            if !s.moving() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("it never comes to rest");
    }

    fn save(s: &mut State, name: &str) {
        settle(s);
        let b = s.card.bounds();
        let items = s.items();
        for (i, a) in items.iter().enumerate() {
            assert_eq!(a.0.and(&b), a.0, "{name}: {:?} fits", a.1);
            let ok = |z: &(Rect, Id)| !z.0.touches(&a.0) || matches!((a.1, z.1), (Id::Bar, Id::Hit(_)));
            assert!(items[i + 1..].iter().all(ok), "{name}: {:?} overlaps nothing", a.1);
        }
        pixels::look(&pixels::on_desk(&float::picture(s)), name);
    }

    #[test]
    fn looks() {
        let none = null_mut();
        for k in [1., 1.5] {
            let mut s = window(&song(false), k);
            save(&mut s, &format!("now-{k}"));
            s.hover = Some(Id::Settings);
            s.go(Page::Settings, none);
            save(&mut s, &format!("settings-{k}"));
            s.take(shown(&song(false)), config::Config { status: true, token: "x".into(), ..Default::default() });
            s.focus = Some(Id::Pause);
            save(&mut s, &format!("settings-token-{k}"));
            s.motion = false;
            s.go(Page::Find, none);
            (s.focus, s.caret) = (Some(Id::Field), true);
            s.field.all();
            s.set_hits(Ok(found(12)));
            s.hover = Some(Id::Hit(1));
            save(&mut s, &format!("find-{k}"));
        }
        for (persian, name) in [(false, "words"), (true, "words-fa")] {
            let mut n = song(persian);
            let mut lines = n.lines.to_vec();
            crate::words::guess(&mut lines, 208_000);
            n.lines = lines.into();
            let mut s = window(&n, 1.5);
            s.take(shown(&n), config::Config { words: true, ..Default::default() });
            s.beat = Anim::still(1.);
            s.held = Some((Id::Time, 0.4));
            save(&mut s, name);
        }
        for (persian, k, always) in [(false, 1., false), (true, 1.5, true)] {
            let n = untimed(persian);
            let mut s = window(&n, k);
            s.take(shown(&n), config::Config { always, ..Default::default() });
            save(&mut s, &format!("untimed-{k}"));
            tapping(&mut s, persian);
            s.beat = Anim::still(1.);
            s.shown.now.clock.playing = true;
            s.motion = false;
            save(&mut s, &format!("sync-{k}"));
            s.shown.now.clock.playing = false;
        }
        let mut n = song(false);
        (n.can.shuffle, n.can.repeat) = (Some(true), Some(Repeat::One));
        n.song.title = "Paper Lanterns Over the Long and Quiet Harbour".into();
        let mut s = window(&n, 1.5);
        s.beat = Anim::still(1.);
        for (down, name) in [(false, "line-hover"), (true, "line-down")] {
            on_line(&mut s, 5);
            s.down = down.then_some(Id::Line(5));
            save(&mut s, name);
        }
        (s.mouse, s.down) = (None, None);
        s.hover = Some(Id::Loud);
        save(&mut s, "loud-open");
        let mut half = window(&n, 1.5);
        half.moves[LOUD] = Move { anim: Anim::still(0.45), drawn: 0.45 };
        save(&mut half, "loud-half");
        s.hover = Some(Id::Time);
        save(&mut s, "time-hover");
        assert!(!s.wide, "the loudness closes again");
        s.hover = Some(Id::Shuffle);
        s.shown.now.can.repeat = Some(Repeat::All);
        save(&mut s, "keys-hover");
        (s.shown.now.can.shuffle, s.shown.now.can.repeat, s.shown.now.loud) = (None, None, None);
        s.card.f.stale();
        save(&mut s, "keys-few");
        let mut s = window(&song(true), 1.);
        save(&mut s, "now-fa");
        s.hover = Some(Id::Mute);
        save(&mut s, "loud-fa");
        s.hover = None;
        s.motion = false;
        s.go(Page::Find, none);
        s.focus = None;
        s.set_hits(Ok(found(3)));
        s.scroll.near(true);
        save(&mut s, "find-fa");
        s.set_hits(Ok(vec![]));
        save(&mut s, "find-none");
        for w in [Words::Quiet, Words::Looking, Words::Missing, Words::Removed, Words::Offline] {
            let n = if w == Words::Quiet { Now::default() } else { Now { words: w, lines: Rc::default(), on: None, cover: None, ..song(false) } };
            save(&mut window(&n, 1.), &format!("empty-{w:?}").to_lowercase());
        }
    }

    /// Puts the mouse on a line.
    fn on_line(s: &mut State, i: usize) {
        settle(s);
        let r = s.flow_at();
        let p = (r.t..r.b).map(|y| (r.l + 40, y)).find(|p| s.at(*p) == Some(Id::Line(i))).expect("it is in sight");
        (s.mouse, s.stir, s.hover) = (Some((p.0, p.1 + 4)), ui::now(), None);
    }

    #[test]
    fn a_line_can_be_pressed() {
        let mut s = window(&song(false), 1.);
        on_line(&mut s, 4);
        settle(&mut s);
        assert_eq!(s.hover, Some(Id::Line(4)));
        assert!(press(&mut s, null_mut(), Id::Line(4)).is_some());
        settle(&mut s);
        assert_eq!(s.hover, None, "what glides past stays dark");
        // Buttons go first, and nothing is offered that the player would not do.
        assert!(s.items().iter().all(|i| s.at((i.0.l + 2, i.0.t + 2)) == Some(i.1)));
        let p = s.mouse.unwrap();
        s.shown.now.can.seek = false;
        assert_eq!(s.at(p), None);
        assert!(press(&mut s, null_mut(), Id::Line(99)).is_none());
        // A mouse that rests does not light up line after line.
        s.shown.now.can.seek = true;
        s.shown.now.clock.playing = true;
        s.stir = ui::now() - 3.;
        s.tick();
        assert_eq!(s.hover, None);
        s.stir = ui::now();
        s.tick();
        assert!(matches!(s.hover, Some(Id::Line(_))));
    }

    /// Whatever happens, drawing only what changed leaves the right picture.
    #[test]
    fn nothing_is_left_out_of_date() {
        let mut s = window(&song(false), 1.25);
        let check = |s: &mut State| {
            for i in 0..14 {
                s.tick();
                if i % 2 == 0 {
                    float::same_as_whole(s);
                } else {
                    float::picture(s);
                }
                std::thread::sleep(std::time::Duration::from_millis(33));
            }
            settle(s);
            float::same_as_whole(s);
        };
        check(&mut s);
        for id in [Some(Id::Mute), Some(Id::Time), None, Some(Id::Time), Some(Id::Loud), None, Some(Id::Next), Some(Id::Repeat)] {
            s.hover = id;
            check(&mut s);
        }
        on_line(&mut s, 5);
        check(&mut s);
        s.down = Some(Id::Line(5));
        check(&mut s);
        (s.down, s.stir) = (None, ui::now());
        s.flow.look(60., ui::now());
        check(&mut s);
        (s.mouse, s.hover) = (None, None);
        check(&mut s);
        press(&mut s, null_mut(), Id::Next);
        check(&mut s);
        let mut other = s.shown.now.clone();
        (other.can.shuffle, other.can.repeat, other.loud) = (Some(true), Some(Repeat::One), Some(0.2));
        s.take(shown(&other), config::Config::default());
        check(&mut s);
        s.hover = Some(Id::OnOff);
        let next = Now { on: Some(4), ..s.shown.now.clone() };
        s.take(shown(&next), config::Config { on: false, ..Default::default() });
        check(&mut s);
        s.hover = Some(Id::Find);
        s.take(shown(&song(true)), config::Config::default());
        check(&mut s);
        s.go(Page::Settings, null_mut());
        s.hover = Some(Id::Title);
        check(&mut s);
        s.take(shown(&song(true)), config::Config { status: true, tint: false, ..Default::default() });
        check(&mut s);
        s.go(Page::Find, null_mut());
        s.set_hits(Ok(found(20)));
        s.hover = Some(Id::Hit(2));
        s.scroll.by(300.);
        check(&mut s);
        s.go(Page::Now, null_mut());
        check(&mut s);
        s.flow.look(120., ui::now());
        check(&mut s);
        s.take(shown(&untimed(true)), config::Config::default());
        check(&mut s);
        tapping(&mut s, true);
        check(&mut s);
        press(&mut s, null_mut(), Id::Mode);
        s.hover = Some(Id::Tap);
        s.desk.as_mut().unwrap().take.tap(29_800.);
        check(&mut s);
        assert_eq!(s.desk.as_ref().unwrap().take.last(), Some(29_800));
        // The next song has other words, so this page makes way.
        s.take(shown(&song(false)), config::Config::default());
        assert!(s.page == Page::Now && s.desk.is_none());
        check(&mut s);
        s.take(snapshot(&Now::default()), config::Config::default());
        check(&mut s);
    }

    /// How long a frame takes: `cargo test --release speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn speed() {
        let wait = || std::thread::sleep(std::time::Duration::from_millis(3));
        for k in [1., 2.] {
            let mut s = window(&song(false), k);
            settle(&mut s);
            float::picture(&mut s);
            let run = |name: &str, s: &mut State| {
                let (mut all, mut ticks) = (vec![], 0.);
                loop {
                    let t = ui::now();
                    s.tick();
                    let half = ui::now();
                    float::paint(s);
                    all.push((ui::now() - t) * 1000.);
                    ticks += (half - t) * 1000.;
                    if !s.moving() {
                        break;
                    }
                    wait();
                }
                all.sort_by(f64::total_cmp);
                println!("{k}x {name}: {} frames, middle {:.2} ms, slowest {:.2} ms, {:.2} ms moving", all.len(), all[all.len() / 2], all[all.len() - 1], ticks / all.len() as f64);
            };
            let next = Now { on: Some(4), ..s.shown.now.clone() };
            s.take(shown(&next), config::Config::default());
            run("next line", &mut s);
            s.take(shown(&song(true)), config::Config::default());
            run("next song", &mut s);
            s.go(Page::Settings, null_mut());
            run("next page", &mut s);
            s.hover = Some(Id::Title);
            run("hover", &mut s);
            s.go(Page::Now, null_mut());
            on_line(&mut s, 5);
            run("line", &mut s);
        }
    }

    #[test]
    fn times_read_well() {
        assert_eq!([0., 9_900., 61_000., 3_725_000.].map(clock_text), ["0:00", "0:09", "1:01", "1:02:05"]);
        // Both change at the same moment, and add up to the whole.
        assert_eq!([(0., 208_400.), (61_900., 208_400.), (209_000., 208_400.), (5., 0.)].map(|(at, all)| left_text(at, all)), ["-3:28", "-2:27", "-0:00", ""]);
    }
}
