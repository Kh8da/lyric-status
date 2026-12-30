//! A text box: one line, with a caret, a selection, undo and the usual keys.
//! Works for text in either direction.

use crate::{
    clip,
    geom::Rect,
    gfx::{self, Canvas, Ruler},
    lrc,
    ui::{self, SOFT, WHITE},
    win::held,
};
use windows_sys::Win32::{Foundation::HWND, UI::Input::{Ime::*, KeyboardAndMouse::*}};

/// How the text was a moment ago.
type Before = (Vec<u16>, usize, usize);

#[derive(Default)]
pub struct Field {
    /// Where the text may show.
    pub at: Rect,
    size: f32,
    /// In the units Windows counts text in.
    text: Vec<u16>,
    caret: usize,
    /// The other end of the selection.
    from: usize,
    /// How far the text has moved to the left to keep the caret in sight.
    slid: f32,
    hint: &'static str,
    undo: Vec<Before>,
    /// More typing joins the last step.
    typing: bool,
    high: Option<u16>,
    /// When the caret was last put somewhere, so it shows right then.
    pub since: f64,
}

/// What a key did.
#[derive(PartialEq, Debug)]
pub enum Did {
    Nothing,
    Moved,
    Changed,
}

impl Field {
    pub fn new(at: Rect, size: f32, text: &str, hint: &'static str) -> Self {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut f = Self { at, size, caret: text.len(), from: text.len(), text, hint, ..Default::default() };
        f.follow();
        f
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn set(&mut self, s: &str) {
        *self = Self::new(self.at, self.size, s, self.hint);
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn ruler(&self) -> Ruler {
        gfx::ruler(&self.text(), self.size)
    }

    fn chosen(&self) -> std::ops::Range<usize> {
        self.caret.min(self.from)..self.caret.max(self.from)
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.from
    }

    /// The left end of the text. Text from right to left begins at the right.
    fn left(&self) -> f32 {
        let w = gfx::width(&self.text(), self.size, false);
        let gap = self.at.w() as f32 - w - 2.;
        self.at.l as f32 + if gap > 0. && lrc::rtl(&self.text()) { gap } else { -self.slid }
    }

    /// Slides the text so the caret can be seen.
    fn follow(&mut self) {
        let (w, room) = (gfx::width(&self.text(), self.size, false), self.at.w() as f32 - 2.);
        let x = self.ruler().x(self.caret);
        self.slid = self.slid.min(x).max(x - room).clamp(0., (w - room).max(0.));
        self.since = ui::now();
    }

    fn put_caret(&mut self, at: usize, keep: bool) {
        self.caret = at.min(self.text.len());
        if !keep {
            self.from = self.caret;
        }
        self.typing = false;
        self.follow();
    }

    /// Puts `new` where the selection is.
    fn put(&mut self, new: &[u16], typing: bool) {
        if !(typing && self.typing) {
            self.undo.push((self.text.clone(), self.caret, self.from));
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
        }
        let r = self.chosen();
        self.caret = r.start + new.len();
        self.from = self.caret;
        self.text.splice(r, new.iter().copied());
        self.typing = typing;
        self.follow();
    }

    /// The start of the word before the caret, or the end of the one after it.
    fn word(&self, forward: bool) -> usize {
        let blank = |i: usize| char::from_u32(self.text[i] as u32).is_some_and(|c| !c.is_alphanumeric());
        let (n, mut i) = (self.text.len(), self.caret);
        if forward {
            while i < n && !blank(i) {
                i += 1;
            }
            while i < n && blank(i) {
                i += 1;
            }
        } else {
            while i > 0 && blank(i - 1) {
                i -= 1;
            }
            while i > 0 && !blank(i - 1) {
                i -= 1;
            }
        }
        i
    }

    /// One letter to the left or right on the screen, whatever the direction.
    fn beside(&self, right: bool) -> usize {
        if right != lrc::rtl(&self.text()) { self.after() } else { self.before() }
    }
    fn before(&self) -> usize {
        if self.caret == 0 { 0 } else { self.ruler().letter(self.caret - 1).0.min(self.caret - 1) }
    }
    fn after(&self) -> usize {
        if self.caret >= self.text.len() { self.text.len() } else { self.ruler().letter(self.caret).1.max(self.caret + 1) }
    }

    /// Handles WM_CHAR.
    pub fn char(&mut self, unit: u16) -> Did {
        if unit < 32 || unit == 127 {
            return Did::Nothing;
        }
        // Letters outside the basic set come in two halves.
        if (0xD800..0xDC00).contains(&unit) {
            self.high = Some(unit);
            return Did::Nothing;
        }
        match self.high.take().filter(|_| (0xDC00..0xE000).contains(&unit)) {
            Some(h) => self.put(&[h, unit], true),
            None => self.put(&[unit], true),
        }
        Did::Changed
    }

    /// Handles WM_KEYDOWN.
    pub fn key(&mut self, h: HWND, vk: u16) -> Did {
        let (ctrl, shift) = (held(VK_CONTROL) && !held(VK_MENU), held(VK_SHIFT));
        self.press(h, vk, ctrl, shift)
    }

    fn press(&mut self, h: HWND, vk: u16, ctrl: bool, shift: bool) -> Did {
        let r = self.chosen();
        match vk {
            VK_LEFT | VK_RIGHT => {
                let right = vk == VK_RIGHT;
                let to = match () {
                    _ if ctrl => self.word(right != lrc::rtl(&self.text())),
                    _ if !shift && !r.is_empty() => if right != lrc::rtl(&self.text()) { r.end } else { r.start },
                    _ => self.beside(right),
                };
                self.put_caret(to, shift);
            }
            VK_HOME => self.put_caret(0, shift),
            VK_END => self.put_caret(self.text.len(), shift),
            VK_BACK | VK_DELETE => {
                if r.is_empty() {
                    self.from = match (vk == VK_DELETE, ctrl) {
                        (true, true) => self.word(true),
                        (true, false) => self.after(),
                        (false, true) => self.word(false),
                        (false, false) => self.before(),
                    };
                }
                if self.has_selection() {
                    self.put(&[], false);
                    return Did::Changed;
                }
            }
            VK_INSERT if shift => return self.paste(h),
            VK_INSERT if ctrl => self.copy(h),
            _ if ctrl => match vk as u8 {
                b'A' => self.all(),
                b'C' => self.copy(h),
                b'X' => return self.cut(h),
                b'V' => return self.paste(h),
                b'Z' => return self.undo(),
                _ => return Did::Nothing,
            },
            _ => return Did::Nothing,
        }
        Did::Moved
    }

    pub fn all(&mut self) {
        (self.from, self.caret, self.typing) = (0, self.text.len(), false);
        self.since = ui::now();
    }
    pub fn copy(&self, h: HWND) {
        if self.has_selection() {
            clip::set(h, &String::from_utf16_lossy(&self.text[self.chosen()]));
        }
    }
    pub fn cut(&mut self, h: HWND) -> Did {
        if !self.has_selection() {
            return Did::Nothing;
        }
        self.copy(h);
        self.put(&[], false);
        Did::Changed
    }
    pub fn paste(&mut self, h: HWND) -> Did {
        let Some(s) = clip::text(h).filter(|s| !s.is_empty()) else { return Did::Nothing };
        // One line only, and no more than anyone would search for.
        let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(400).collect();
        self.put(&s.encode_utf16().collect::<Vec<_>>(), false);
        Did::Changed
    }
    fn undo(&mut self) -> Did {
        let Some(b) = self.undo.pop() else { return Did::Nothing };
        (self.text, self.caret, self.from) = b;
        self.typing = false;
        self.follow();
        Did::Changed
    }

    // ---- the mouse ----

    /// Pressed at `x`; a second quick press takes the whole word.
    pub fn press_at(&mut self, x: i32, twice: bool) {
        let at = self.ruler().at(x as f32 - self.left());
        if twice {
            self.put_caret(at, false);
            let start = if at == 0 { 0 } else { self.word(false) };
            self.put_caret(start, false);
            let end = self.word(true);
            let end = (start..end).rev().find(|i| self.text[*i] != b' ' as u16).map_or(end, |i| i + 1);
            self.put_caret(end, true);
        } else {
            self.put_caret(at, held(VK_SHIFT));
        }
    }
    pub fn drag_to(&mut self, x: i32) {
        let at = self.ruler().at(x as f32 - self.left());
        if at != self.caret {
            self.put_caret(at, true);
        }
    }

    // ---- looks ----

    /// Where the caret stands.
    pub fn caret_at(&self) -> Rect {
        let x = (self.left() + self.ruler().x(self.caret)).round() as i32;
        let h = (self.size * 1.35) as i32;
        Rect::xywh(x, (self.at.t + self.at.b - h) / 2, ((self.size / 11.).round() as i32).max(1), h)
    }

    /// `live` when it has the keyboard, `caret` when that is showing.
    pub fn draw(&self, c: &Canvas, live: bool, caret: bool) {
        c.inside(self.at, || {
            if self.text.is_empty() {
                c.text_at(self.hint, self.at.l as f32, self.at, self.size, SOFT);
            } else {
                let left = self.left();
                if live && self.has_selection() {
                    let r = self.chosen();
                    let h = self.size * 1.5;
                    let y = ((self.at.t + self.at.b) as f32 - h) / 2.;
                    for (x, w) in self.ruler().spans(r.start, r.end) {
                        c.round_at((left + x, y, w, h), self.size * 0.2, 0x4CFF_FFFF);
                    }
                }
                c.text_at(&self.text(), left, self.at, self.size, WHITE);
            }
            if live && caret {
                c.fill(self.caret_at(), WHITE);
            }
        });
    }

    /// Lets windows for typing Chinese, Japanese and so on open next to the caret.
    pub fn place_ime(&self, h: HWND, corner: (i32, i32)) {
        let r = self.caret_at().shift(-corner.0, -corner.1);
        unsafe {
            let ime = ImmGetContext(h);
            if !ime.is_null() {
                let mut f: COMPOSITIONFORM = std::mem::zeroed();
                (f.dwStyle, f.ptCurrentPos.x, f.ptCurrentPos.y) = (CFS_POINT, r.l, r.t);
                ImmSetCompositionWindow(ime, &f);
                ImmReleaseContext(h, ime);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    fn field(s: &str) -> Field {
        Field::new(Rect::xywh(10, 0, 200, 40), 14., s, "Search")
    }
    fn go(f: &mut Field, vk: u16, ctrl: bool, shift: bool) -> Did {
        f.press(null_mut(), vk, ctrl, shift)
    }
    fn write(f: &mut Field, s: &str) {
        s.encode_utf16().for_each(|u| {
            f.char(u);
        });
    }

    #[test]
    fn typing_moving_and_deleting() {
        let mut f = field("");
        write(&mut f, "hello world");
        assert_eq!(go(&mut f, VK_LEFT, true, false), Did::Moved);
        assert_eq!(f.caret, 6);
        go(&mut f, VK_BACK, false, false);
        assert_eq!(f.text(), "helloworld");
        go(&mut f, VK_END, false, true);
        write(&mut f, "!");
        assert_eq!(f.text(), "hello!");
        go(&mut f, VK_HOME, false, false);
        go(&mut f, VK_DELETE, false, false);
        assert_eq!(f.text(), "ello!");
        go(&mut f, VK_BACK, false, false);
        assert_eq!(f.text(), "ello!", "nothing before the start");
        go(&mut f, VK_DELETE, true, false);
        assert_eq!(f.text(), "");
    }

    #[test]
    fn undo_takes_back_a_stretch_of_typing_at_once() {
        let mut f = field("one");
        write(&mut f, " two");
        go(&mut f, VK_BACK, true, false);
        assert_eq!(f.text(), "one ");
        go(&mut f, b'Z' as u16, true, false);
        assert_eq!(f.text(), "one two");
        go(&mut f, b'Z' as u16, true, false);
        assert_eq!(f.text(), "one");
        assert_eq!(go(&mut f, b'Z' as u16, true, false), Did::Nothing);
    }

    #[test]
    fn letters_of_several_units_stay_whole() {
        let mut f = field("");
        write(&mut f, "a🎵b");
        go(&mut f, VK_LEFT, false, false);
        go(&mut f, VK_LEFT, false, false);
        assert_eq!(f.caret, 1);
        go(&mut f, VK_DELETE, false, false);
        assert_eq!(f.text(), "ab");
    }

    #[test]
    fn right_to_left_text() {
        let mut f = field("ساقی من");
        assert_eq!(f.caret, 7);
        // Its end is on the left, its start on the right.
        let end = f.caret_at().l;
        go(&mut f, VK_HOME, false, false);
        assert!(f.caret_at().l > end + 20 && f.caret_at().l <= 210, "{} {end}", f.caret_at().l);
        go(&mut f, VK_LEFT, false, false);
        assert_eq!(f.caret, 1, "left goes on in the text");
        go(&mut f, VK_LEFT, true, false);
        assert_eq!(f.caret, 5);
        for i in 0..7 {
            f.put_caret(i, false);
            let x = f.caret_at().l;
            f.press_at(x, false);
            assert_eq!(f.caret, i, "a press lands where the caret was");
        }
    }

    #[test]
    fn long_text_keeps_the_caret_in_sight() {
        let mut f = field(&"long words ".repeat(12));
        for vk in [VK_END, VK_HOME, VK_END] {
            go(&mut f, vk, false, false);
            let c = f.caret_at();
            assert!(c.l >= f.at.l && c.r <= f.at.r, "{c:?}");
        }
        f.press_at(60, true);
        assert!(["long", "words"].contains(&String::from_utf16_lossy(&f.text[f.chosen()]).as_str()));
    }
}
