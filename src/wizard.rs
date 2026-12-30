//! The installer and uninstaller windows.

use crate::{
    card::{self, Card},
    clip,
    field::{Did, Field},
    float::{self, Float, Panel},
    geom::Rect,
    gfx::{self, Align, Canvas, Icon},
    menu::{self, Entry},
    pixels::Image,
    setup::{self, Plan},
    ui::{self, Anim, Glow, Sheet, HAIR, SOFT, WHITE},
    win,
};
use std::{path::PathBuf, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const CLASS: &str = "LyricStatusSetup";
const WM_STEP: u32 = WM_APP + 1;
const WM_ENDED: u32 = WM_APP + 2;
const BLINK: usize = 1;
const SIZE: (f32, f32) = (420., 452.);
const WRONG: u32 = 0xFFFF_8A73;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Id {
    Folder,
    /// Start with Windows, or keep the data when removing.
    Choice,
    Go,
    Close,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Choose,
    Work,
    Done,
    Failed,
}

type Outcome = Result<Option<String>, String>;

struct State {
    card: Card,
    /// The folder being cleaned, when removing the program.
    from: Option<PathBuf>,
    update: bool,
    field: Field,
    /// The folder does not work out.
    wrong: bool,
    caret: bool,
    on: bool,
    choice: Anim,
    page: Page,
    /// Fades the page's contents in, over what was there before.
    enter: Anim,
    old: Option<Image>,
    t: f32,
    hover: Option<Id>,
    glow: Glow,
    down: Option<Id>,
    focus: Option<Id>,
    step: String,
    progress: Anim,
    /// How it ended, kept until the bar has filled up.
    outcome: Option<Outcome>,
    note: String,
    since: f64,
    motion: bool,
}

thread_local!(static OPEN: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) });

/// Shows the window and runs until it is closed. `from` is the folder to clean
/// when removing the program.
pub fn run(from: Option<PathBuf>) {
    unsafe {
        let open = FindWindowW(win::wide(CLASS).as_ptr(), null());
        if !open.is_null() {
            SetForegroundWindow(open);
            return;
        }
        let title = if from.is_some() { "Remove Lyric Status" } else { "Install Lyric Status" };
        let c = Card::new(SIZE.0, SIZE.1, None);
        let at = c.f.rect;
        let s = State::new(c, from, setup::home().is_some(), Plan::suggest());
        let h = win::create(CLASS, title, proc_, card::EX_STYLE, card::STYLE, at, s);
        if h.is_null() {
            return;
        }
        OPEN.set(h);
        present(h);
        card::reveal(h);
        win::run_messages();
        // Not left to Windows, which would end the threads this needs first.
        gfx::stop();
    }
}

impl State {
    fn new(card: Card, from: Option<PathBuf>, update: bool, plan: Plan) -> Self {
        let on = from.is_some() || plan.startup;
        let mut s = Self {
            card, from, update, wrong: false, caret: false, on, choice: Anim::gliding(on as u8 as f32), motion: ui::motion(),
            field: Field::default(), page: Page::Choose, enter: Anim::still(1.), old: None, t: 1.,
            hover: None, glow: Glow::default(), down: None, focus: None,
            step: String::new(), progress: Anim::still(0.), outcome: None, note: String::new(), since: ui::now(),
        };
        s.field = Field::new(s.field_at(), 13.5 * s.card.k, &plan.dir.display().to_string(), "Folder");
        s
    }

    fn u(&self, v: f32) -> i32 {
        (v * self.card.k).round() as i32
    }
    fn r(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.u(x), self.u(y), self.u(x + w), self.u(y + h))
    }
    fn field_at(&self) -> Rect {
        self.r(42., 250., 336., 38.)
    }

    /// Everything that can be clicked, in the order Tab visits it.
    fn items(&self) -> Vec<(Rect, Id)> {
        let mut o = vec![];
        if self.page == Page::Work {
            return o;
        }
        if self.page == Page::Choose {
            if self.from.is_none() {
                o.push((self.r(28., 248., 364., 42.), Id::Folder));
            }
            o.push((self.r(28., 304., 364., 58.), Id::Choice));
        }
        o.push((self.r(28., 380., 364., 46.), Id::Go));
        o.push((self.r(376., 12., 32., 32.), Id::Close));
        o
    }

    fn at(&self, p: (i32, i32)) -> Option<Id> {
        self.items().iter().find(|i| i.0.has(p)).map(|i| i.1)
    }

    fn go_to(&mut self, p: Page) {
        // What is on the card now fades away as the new page arrives.
        self.old = self.motion.then(|| self.layer());
        self.page = p;
        self.enter = if self.motion { Anim::play(0., 1., ui::now(), 0.34) } else { Anim::still(1.) };
        (self.hover, self.down, self.focus) = (None, None, None);
        self.card.f.stale();
    }

    fn logo_y(&self, p: Page) -> f32 {
        if p == Page::Choose { 88. } else { 150. }
    }

    /// Moves on when the work is over.
    fn tick(&mut self) {
        let now = ui::now();
        if self.page == Page::Work && self.outcome.is_some() && !self.progress.busy(now) {
            let (page, note) = match self.outcome.take().unwrap() {
                Ok(note) => (Page::Done, note.unwrap_or_default()),
                Err(e) => (Page::Failed, e),
            };
            self.note = note;
            self.go_to(page);
        }
        self.t = self.enter.at(now);
        if !self.enter.busy(now) {
            self.old = None;
        }
        let items = self.items();
        let on = self.hover.and_then(|h| items.iter().find(|i| i.1 == h));
        self.glow.aim(on.map(|(r, id)| (*r, *id == Id::Close)), 15. * self.card.k, self.motion);
        self.glow.step(now, &[]);
        if self.moving() {
            self.card.f.stale();
        }
    }

    fn moving(&self) -> bool {
        let now = ui::now();
        self.page == Page::Work || self.enter.busy(now) || self.old.is_some() || self.choice.busy(now) || self.glow.moving()
    }

    fn layer(&self) -> Image {
        let b = self.card.bounds();
        let mut img = Image::new(b.r, b.b);
        self.contents(&Canvas::new(&mut img.px, b.r, b, (0, 0)));
        img
    }

    fn contents(&self, c: &Canvas) {
        let k = self.card.k;
        let line = |s: &str, y: f32, size: f32, bold: bool, color: u32| c.label(s, self.r(20., y, 380., size * 1.5), size * k, bold, color, Align::Center);
        let removing = self.from.is_some();
        let below = self.logo_y(self.page) + 62.;
        let paragraph = |s: &str| c.paragraph(s, self.r(50., below + 40., 320., 100.), 13. * k, false, SOFT, Align::Center);
        let now = ui::now();
        match self.page {
            Page::Choose => {
                let (title, about) = match (removing, self.update) {
                    (true, _) => ("Remove Lyric Status?", "It closes first, and your Discord status goes back to normal"),
                    (_, true) => ("Update Lyric Status", concat!("To version ", env!("CARGO_PKG_VERSION"))),
                    _ => ("Lyric Status", "The song you play, line by line on Discord"),
                };
                line(title, 146., 26., true, WHITE);
                line(about, 186., 13., false, SOFT);
                if !removing {
                    let (name, color) = if self.wrong { ("Type a whole path, such as D:\\Apps", WRONG) } else { ("Folder", SOFT) };
                    c.label(name, self.r(32., 223., 340., 20.), 13. * k, true, color, Align::Left);
                    let at = self.r(28., 248., 364., 42.);
                    let live = self.focus == Some(Id::Folder);
                    let edge = if self.wrong { WRONG } else if live { 0x99FF_FFFF } else { HAIR };
                    c.round(at, 12. * k, 0x990E_0F12, edge);
                    self.field.draw(c, live, self.caret);
                }
                let at = self.r(28., 304., 364., 58.);
                card::group(c, at, k);
                let (name, about) = if removing { ("Keep my lyrics and settings", "Handy if you might come back") } else { ("Start with Windows", "It waits in the tray") };
                c.label(name, self.r(42., 313., 270., 21.), 13.5 * k, false, WHITE, Align::Left);
                c.label(about, self.r(42., 333., 270., 18.), 12. * k, false, SOFT, Align::Left);
                card::toggle(c, self.r(336., 321., 42., 24.), self.choice.at(now), self.glow.level(at), k);
            }
            Page::Work => {
                line(if removing { "Removing" } else if self.update { "Updating" } else { "Installing" }, below, 21., true, WHITE);
                line(&self.step, below + 36., 13., false, SOFT);
                let bar = self.r(110., below + 76., 200., 4.);
                c.round(bar, 2. * k, 0x24FF_FFFF, 0);
                let w = bar.w() as f32 * self.progress.at(now);
                if w > 1. {
                    c.round_at((bar.l as f32, bar.t as f32, w, bar.h() as f32), 2. * k, WHITE);
                }
            }
            Page::Done if removing => {
                line("Lyric Status is removed", below, 21., true, WHITE);
                paragraph("Thanks for giving it a try.");
            }
            Page::Done => {
                line("Lyric Status is ready", below, 21., true, WHITE);
                paragraph(if self.note.is_empty() { "Play a song to see its lyrics. It stays in the tray." } else { &self.note });
            }
            Page::Failed => {
                line("That did not work", below, 21., true, WHITE);
                paragraph(&self.note);
            }
        }
        self.glow.draw(c, self.card.bounds(), 9. * k);
        for (r, id) in self.items() {
            let (hot, down) = (self.glow.level(r), self.down == Some(id));
            match id {
                Id::Folder | Id::Choice => {}
                Id::Go => {
                    let text = match self.page {
                        Page::Choose if removing => "Remove",
                        Page::Choose if self.update => "Update",
                        Page::Choose => "Install",
                        Page::Failed => "Back",
                        _ => "Done",
                    };
                    card::big_button(c, text, r, true, hot, down, k);
                }
                Id::Close => {
                    let n = 16. * k;
                    c.icon(Icon::Close, (r.l + r.r) as f32 / 2. - n / 2., (r.t + r.b) as f32 / 2. - n / 2., n, ui::mix(SOFT, 0xFFFF_FFFF, hot));
                }
            }
            if self.focus == Some(id) && id != Id::Folder {
                card::focus_ring(c, r, 12. * k, k);
            }
        }
    }
}

impl Panel for State {
    fn float(&mut self) -> &mut Float {
        &mut self.card.f
    }

    fn paint(&self, s: &mut Sheet) {
        let (t, k) = (self.t, self.card.k);
        let mut y = self.logo_y(self.page);
        if let Some(old) = &self.old {
            let drift = |v: f32| (0, (v * 10. * k).round() as i32);
            // Gone by the halfway point, so the two never tangle.
            s.lay(old, drift(-t), (1. - t * 2.).max(0.));
            if t > 0.5 {
                s.lay(&self.layer(), drift(1. - t), t * 2. - 1.);
            }
            // The logo travels between the first page and the others.
            let from = match self.page {
                Page::Work => self.logo_y(Page::Choose),
                Page::Choose => self.logo_y(Page::Work),
                _ => y,
            };
            y = from + (y - from) * t;
        } else {
            s.draw(|c| self.contents(c));
        }
        // While it works, the light runs through the lines of the logo.
        let glow = if self.page == Page::Work && self.motion { -((ui::now() - self.since) as f32 * 4.2).sin() } else { 0. };
        let n = self.u(84.);
        let r = Rect::xywh((self.card.bounds().r - n) / 2, (y * k) as i32 - n / 2, n, n);
        s.draw(|c| {
            for (g, a) in [(15., 0x0Bu32), (9., 0x10), (4., 0x1A)] {
                c.round(r.grow((g * k) as i32).shift(0, (5. * k) as i32), (22. + g) * k, a << 24, 0);
            }
            gfx::logo(c, r, 1., glow);
        });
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

fn begin(h: HWND, s: &mut State) {
    let Some(dir) = setup::dir_in(&s.field.text()) else {
        s.wrong = true;
        s.focus = Some(Id::Folder);
        return;
    };
    s.go_to(Page::Work);
    (s.progress, s.outcome, s.since) = (Anim::still(0.), None, ui::now());
    let (plan, keep, from, main) = (Plan { dir, startup: s.on }, s.on, s.from.clone(), h as usize);
    std::thread::spawn(move || unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(null(), 2);
        let say = |t: f32, what: &str| {
            PostMessageW(main as HWND, WM_STEP, (t * 1000.) as usize, Box::into_raw(Box::new(what.to_string())) as LPARAM);
        };
        let r: Outcome = match from {
            Some(d) => setup::uninstall(&d, keep, say).map(|_| None),
            None => setup::install(&plan, false, say),
        };
        PostMessageW(main as HWND, WM_ENDED, 0, Box::into_raw(Box::new(r)) as LPARAM);
    });
}

fn press(h: HWND, s: &mut State, id: Id) {
    match (id, s.page) {
        (Id::Choice, _) => {
            s.on = !s.on;
            s.choice.go(s.on as u8 as f32, ui::now(), if s.motion { 0.32 } else { 0. });
        }
        (Id::Folder, _) => {}
        (Id::Go, Page::Choose) => begin(h, s),
        (Id::Go, Page::Failed) => s.go_to(Page::Choose),
        _ => s.card.f.leave(),
    }
}

/// Does something to the folder's text box from its menu.
fn edit(f: fn(&mut Field, HWND) -> Did) {
    let h = OPEN.get();
    if let Some(s) = unsafe { win::state::<State>(h) } {
        f(&mut s.field, h);
        (s.focus, s.caret, s.wrong) = (Some(Id::Folder), true, false);
        s.card.f.stale();
        present(h);
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(s) = win::state::<State>(h) else {
        return DefWindowProcW(h, msg, w, l);
    };
    let me: *const State = s;
    let k = s.card.k;
    if let Some(r) = s.card.handle(h, msg, l, |_, p| (*me).at(p).is_some()) {
        if s.card.k != k {
            let text = s.field.text();
            s.field = Field::new(s.field_at(), 13.5 * s.card.k, &text, "Folder");
        }
        if msg == WM_EXITSIZEMOVE || msg == WM_DPICHANGED {
            present(h);
        }
        return r;
    }
    let typing = s.focus == Some(Id::Folder);
    match msg {
        win::WM_FRAME => {
            s.card.f.frame();
            present(h);
            return 0;
        }
        WM_TIMER => {
            let t = GetCaretBlinkTime().max(100) as f64 / 1000.;
            s.caret = ((ui::now() - s.field.since) / t + 0.1) as i64 % 2 == 0;
        }
        WM_STEP => {
            s.step = *Box::from_raw(l as *mut String);
            s.progress.go(w as f32 / 1000., ui::now(), 0.45);
        }
        WM_ENDED => {
            s.outcome = Some(*Box::from_raw(l as *mut Outcome));
            s.progress.go(1., ui::now(), 0.4);
        }
        WM_MOUSEMOVE => {
            let p = s.card.f.local(l);
            win::watch_leave(h);
            if s.down == Some(Id::Folder) {
                s.field.drag_to(p.0);
                s.caret = true;
                s.card.f.stale();
            }
            s.hover = s.at(p);
            s.card.f.ask(h);
            return 0;
        }
        WM_MOUSELEAVE => {
            s.hover = None;
            s.card.f.ask(h);
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let p = s.card.f.local(l);
            (s.focus, s.down) = (None, s.at(p));
            if s.down == Some(Id::Folder) {
                s.focus = s.down;
                s.field.press_at(p.0, msg == WM_LBUTTONDBLCLK);
                s.caret = true;
                SetCapture(h);
            }
        }
        WM_LBUTTONUP => {
            let on = s.at(s.card.f.local(l));
            let down = s.down.take();
            if down == Some(Id::Folder) {
                ReleaseCapture();
            } else if let Some(id) = down.filter(|d| on == Some(*d)) {
                press(h, s, id);
            }
        }
        WM_RBUTTONUP if s.at(s.card.f.local(l)) == Some(Id::Folder) => {
            s.focus = Some(Id::Folder);
            s.card.f.stale();
            let mut v = vec![];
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
            v.push(Entry::new(Icon::All, "Select all", || edit(|f, _| {
                f.all();
                Did::Moved
            })).keys("Ctrl+A"));
            present(h);
            menu::open(v);
            return 0;
        }
        WM_CHAR if typing => {
            if s.field.char(w as u16) == Did::Nothing {
                return 0;
            }
            (s.caret, s.wrong) = (true, false);
        }
        WM_KEYDOWN => {
            let vk = w as u16;
            let used = typing && match s.field.key(h, vk) {
                Did::Nothing => false,
                did => {
                    s.caret = true;
                    s.wrong &= did == Did::Moved;
                    true
                }
            };
            let again = l & (1 << 30) != 0;
            match vk {
                _ if used => {}
                VK_TAB => {
                    let ids: Vec<Id> = s.items().iter().map(|i| i.1).collect();
                    s.focus = win::next_focus(&ids, s.focus);
                }
                // Holding a key down counts once.
                _ if again => return 0,
                VK_ESCAPE if s.page != Page::Work => s.card.f.leave(),
                VK_SPACE if !typing => {
                    if let Some(id) = s.focus {
                        press(h, s, id);
                    }
                }
                VK_RETURN if s.page != Page::Work => {
                    let id = s.focus.filter(|f| *f != Id::Folder).unwrap_or(Id::Go);
                    press(h, s, id);
                }
                _ => return 0,
            }
        }
        WM_SETCURSOR => {
            let shape = match s.hover {
                Some(Id::Folder) => IDC_IBEAM,
                None => IDC_ARROW,
                _ => IDC_HAND,
            };
            SetCursor(LoadCursorW(null_mut(), shape));
            return 1;
        }
        WM_SIZE => {}
        WM_CLOSE => {
            // Half an installation helps nobody, so this waits until it is over.
            if s.page != Page::Work {
                s.card.f.leave();
            }
        }
        WM_NCDESTROY => {
            drop(win::take::<State>(h));
            PostQuitMessage(0);
            return 0;
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    match GetCaretBlinkTime() {
        t @ 100..=5000 if s.focus == Some(Id::Folder) => {
            // Not started over by its own message.
            if msg != WM_TIMER {
                SetTimer(h, BLINK, t, None);
            }
        }
        _ => {
            KillTimer(h, BLINK);
        }
    }
    s.card.f.stale();
    present(h);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels;

    #[test]
    fn looks() {
        for (name, k, from, page, note) in [
            ("setup-1", 1., None, Page::Choose, ""),
            ("setup-1.5", 1.5, None, Page::Choose, ""),
            ("setup-2", 1., None, Page::Work, ""),
            ("setup-3", 1., None, Page::Done, ""),
            ("setup-4", 1., None, Page::Failed, "Lyric Status is still running. Quit it from the tray, then try again."),
            ("remove-1", 1., Some(PathBuf::from("x")), Page::Choose, ""),
        ] {
            let plan = Plan { dir: r"C:\Users\You\AppData\Local\Programs\Lyric Status".into(), startup: true };
            let c = Card::at(Rect::xywh(0, 0, (SIZE.0 * k) as i32, (SIZE.1 * k) as i32), k, SIZE);
            let mut s = State::new(c, from, false, plan);
            (s.page, s.note, s.step, s.progress) = (page, note.into(), "Copying files".into(), Anim::still(0.45));
            let b = s.card.bounds();
            let items = s.items();
            for (i, a) in items.iter().enumerate() {
                assert_eq!(a.0.and(&b), a.0, "{:?} fits", a.1);
                assert!(items[i + 1..].iter().all(|z| !z.0.touches(&a.0)), "{:?} overlaps nothing", a.1);
            }
            pixels::look(&pixels::on_desk(&float::picture(&mut s)), name);
        }
    }
}
