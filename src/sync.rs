//! Giving lyrics their times by tapping along with the song.
//!
//! Where the song is decides what a tap means: after going back, everything
//! tapped so far is shown as it will be, and the next tap goes on from there.

use crate::{lrc::{Line, BREAK, LATER}, matching::Song, words};

/// Players correct their time now and then, by less than this.
const JITTER: f64 = 400.;
/// Two taps closer than this were one.
const BOUNCE: u32 = 45;
/// How long the light takes to pass a word that was just tapped.
const LIGHT: u32 = 220;
/// A rest longer than this gets a line of its own.
const REST: u32 = 5000;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Tap {
    ms: u32,
    line: usize,
    /// Where in the line the word begins that was tapped.
    from: usize,
}

pub struct Take {
    pub song: Song,
    pub by_word: bool,
    /// The lines as they were before. Those that are not reached keep their times.
    old: Vec<Line>,
    taps: Vec<Tap>,
    /// The taps there were at first.
    began: Vec<Tap>,
}

impl Take {
    /// Goes on where the times end, or starts anew where they are complete.
    pub fn new(song: Song, lines: &[Line]) -> Self {
        let old: Vec<Line> = lines.iter().filter(|l| l.text != BREAK).cloned().collect();
        let taps: Vec<Tap> = if old.iter().any(|l| l.at == LATER) {
            old.iter().take_while(|l| l.at != LATER).enumerate().flat_map(|(line, l)| {
                let words = words::starts(&l.text);
                let later = l.marks.iter().filter(move |m| m.1 > 0 && words.contains(&m.1));
                std::iter::once(Tap { ms: l.at, line, from: 0 }).chain(later.map(move |m| Tap { ms: m.0, line, from: m.1 }))
            }).collect()
        } else {
            vec![]
        };
        Self { song, by_word: false, old, began: taps.clone(), taps }
    }

    pub fn texts(&self) -> &[Line] {
        &self.old
    }

    pub fn changed(&self) -> bool {
        self.taps != self.began
    }

    /// Lets go of what was tapped here.
    pub fn forget(&mut self) {
        self.taps = self.began.clone();
    }

    /// When the last tap was.
    pub fn last(&self) -> Option<u32> {
        self.taps.last().map(|t| t.ms)
    }

    /// How many taps lie behind a moment.
    fn behind(&self, ms: f64) -> usize {
        self.taps.partition_point(|t| t.ms as f64 <= ms)
    }

    /// What the tap after the first `n` is for.
    fn next(&self, n: usize) -> Option<(usize, usize)> {
        let Some(t) = n.checked_sub(1).map(|i| self.taps[i]) else { return (!self.old.is_empty()).then_some((0, 0)) };
        let word = words::starts(&self.old[t.line].text).into_iter().find(|w| self.by_word && *w > t.from);
        word.map(|w| (t.line, w)).or((t.line + 1 < self.old.len()).then_some((t.line + 1, 0)))
    }

    /// Marks the next line or word. True once nothing is left.
    pub fn tap(&mut self, ms: f64) -> bool {
        let n = self.behind(ms + JITTER);
        let before = n.checked_sub(1).map(|i| self.taps[i].ms);
        let at = ms.max(0.) as u32;
        if before.is_some_and(|b| at < b + BOUNCE && at + BOUNCE > b) {
            return false;
        }
        let Some((line, from)) = self.next(n) else { return true };
        self.taps.truncate(n);
        self.taps.push(Tap { ms: before.map_or(at, |b| at.max(b + 1)), line, from });
        self.next(n + 1).is_none()
    }

    /// Takes the last tap back. Returns when it was.
    pub fn undo(&mut self) -> Option<u32> {
        self.taps.pop().map(|t| t.ms)
    }

    /// The line at a moment.
    pub fn place(&self, ms: f64) -> Option<usize> {
        self.behind(ms).checked_sub(1).map(|i| self.taps[i].line)
    }

    /// How the light should move over a line: up to the end of the last word that was
    /// tapped, and no further. Empty for lines that are tapped whole.
    pub fn marks(&self, line: usize) -> Vec<(u32, usize)> {
        let mut m: Vec<(u32, usize)> = self.taps.iter().filter(|t| t.line == line).map(|t| (t.ms, t.from)).collect();
        let Some((ms, from)) = m.last().copied().filter(|l| self.by_word || l.1 > 0) else { return vec![] };
        let text = &self.old[line].text;
        let end = words::starts(text).into_iter().find(|w| *w > from).unwrap_or(text.len());
        m.push((ms + LIGHT, end));
        m
    }

    /// The lines with every time there is.
    pub fn lines(&self) -> Vec<Line> {
        let mut out = self.old.clone();
        for l in out.iter_mut().take(self.taps.last().map_or(0, |t| t.line + 1)) {
            l.marks.clear();
        }
        for t in &self.taps {
            let l = &mut out[t.line];
            if t.from == 0 {
                l.at = t.ms;
            }
            l.marks.push((t.ms, t.from));
        }
        let mut last = 0;
        for l in &mut out {
            // One mark only says when the line starts, which is known already.
            if l.marks.len() == 1 {
                l.marks.clear();
            }
            if l.at != LATER && l.at < last {
                (l.at, l.marks) = (last + 1, vec![]);
            }
            if l.at != LATER {
                last = l.marks.last().map_or(l.at, |m| m.0);
            }
        }
        if out.iter().any(|l| l.at == LATER) { out } else { with_rests(out, (self.song.secs * 1000.) as u32) }
    }
}

/// Puts a break where nobody sings for a while.
fn with_rests(lines: Vec<Line>, all: u32) -> Vec<Line> {
    let mut sung = lines.clone();
    words::guess(&mut sung, all);
    let next: Vec<u32> = lines.iter().skip(1).map(|l| l.at).chain([all]).collect();
    let end = |l: &Line| l.marks.last().map_or(l.at, |m| m.0);
    lines.into_iter().zip(&sung).zip(next).flat_map(|((l, s), next)| {
        let rest = (next > end(s) + REST).then(|| Line { at: end(s) + 300, text: BREAK.into(), marks: vec![] });
        std::iter::once(l).chain(rest)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lrc;

    fn take(text: &str) -> Take {
        Take::new(Song { secs: 60., ..Default::default() }, &lrc::kept(text))
    }

    #[test]
    fn a_tap_for_every_line() {
        let mut t = take("One lantern\nTwo\nThree of them");
        assert_eq!(t.place(5000.), None);
        assert!(!t.tap(2000.) && !t.tap(2010.) && !t.tap(4000.), "a bounce is not a tap");
        assert_eq!((t.place(4100.), t.marks(1)), (Some(1), vec![]));
        assert_eq!(t.lines()[2].at, LATER);
        assert!(t.tap(30_000.), "that was all of them");
        let l = t.lines();
        assert_eq!(l.iter().map(|l| l.at).collect::<Vec<_>>()[..2], [2000, 4000]);
        assert_eq!(l.iter().filter(|l| l.text == BREAK).count(), 2, "a rest before the last line and after it: {l:?}");
        assert!(l.windows(2).all(|w| w[0].at < w[1].at) && l.iter().all(|l| l.marks.is_empty()));
    }

    #[test]
    fn going_back_shows_it_and_goes_on_from_there() {
        let mut t = take("a\nb\nc\nd");
        for ms in [1000., 2000., 3000.] {
            t.tap(ms);
        }
        // The player's clock slips back a little: still the next line.
        assert!(t.tap(2900.));
        assert_eq!(t.last(), Some(3001));
        let mut t = take("a\nb\nc\nd");
        for ms in [1000., 2000., 3000.] {
            t.tap(ms);
        }
        assert_eq!((t.place(500.), t.place(1500.)), (None, Some(0)));
        t.tap(1500.);
        assert_eq!((t.last(), t.lines()[2].at), (Some(1500), LATER), "what came after is tapped again");
        assert_eq!((t.undo(), t.undo(), t.undo()), (Some(1500), Some(1000), None));
        assert!(!t.changed(), "as if nothing had happened");
    }

    #[test]
    fn words_and_lines_mix() {
        let mut t = take("چراغ کنار دریا\nplain line\nlast one here");
        t.by_word = true;
        for ms in [1000., 1500., 2000.] {
            t.tap(ms);
        }
        assert_eq!((t.place(1600.), t.marks(0)), (Some(0), vec![(1000, 0), (1500, 9), (2000, 18), (2220, 26)]));
        t.by_word = false;
        t.tap(3000.);
        t.tap(4000.);
        t.by_word = true;
        assert!(!t.tap(4500.) && t.tap(5000.));
        let l = t.lines();
        assert_eq!(l[0].marks, [(1000, 0), (1500, 9), (2000, 18)]);
        assert!(l[1].marks.is_empty() && l[2].marks.len() == 3);
        assert_eq!(lrc::synced(&lrc::write(&l)), l, "kept in an ordinary file");
    }

    #[test]
    fn half_of_it_is_kept_for_later() {
        let mut t = take("one two\nthree\nfour");
        t.by_word = true;
        for ms in [1000., 1400., 2000.] {
            t.tap(ms);
        }
        let mut again = take(&lrc::write(&t.lines()));
        assert_eq!((again.last(), again.taps.len(), again.changed()), (Some(2000), 3, false));
        assert!(again.tap(3000.) && again.changed() && again.lines().iter().all(|l| l.at != LATER));
    }

    #[test]
    fn starting_over_keeps_what_is_not_reached() {
        let mut t = take("[00:01]a\n[00:02]b\n[00:09]c\n[00:15]d");
        assert_eq!(t.last(), None);
        t.tap(1200.);
        t.tap(9500.);
        let l = t.lines();
        assert_eq!(l.iter().filter(|l| l.text != BREAK).map(|l| l.at).collect::<Vec<_>>(), [1200, 9500, 9501, 15_000]);
        let mut none = take("");
        assert!(none.tap(1.) && none.lines().is_empty() && none.undo().is_none());
    }
}
