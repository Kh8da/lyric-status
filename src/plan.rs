//! Which lines go to Discord together. It only takes a few changes at a time, so
//! where lines come faster than that, some have to share one. As their times are
//! known in advance, that can be settled before the first of them is sung.

use crate::{lrc::{Line, BREAK}, words};

/// Discord takes this many changes in this many seconds.
pub const MOST: usize = 5;
pub const SPAN: f64 = 20.2;
/// Never two changes closer together than this. Nobody could read the first.
pub const GAP: f64 = 0.6;
/// Room for lines that share a change, in the units Discord counts in.
const ROOM: usize = 120;
/// How far ahead to look.
const AHEAD: f64 = 45.;

/// Something to show from a moment on.
#[derive(Clone, PartialEq, Debug)]
pub struct Cue {
    /// Milliseconds into the song.
    pub at: f64,
    pub text: String,
    /// It goes on with the line of the one before.
    pub part: bool,
}

impl Cue {
    fn quiet(&self) -> bool {
        self.text.starts_with(BREAK)
    }
    fn long(&self) -> usize {
        if self.quiet() { 0 } else { self.text.encode_utf16().count() + 3 }
    }
}

/// Everything there is to show during a song. `intro` stands there until the first line.
pub fn cues(lines: &[Line], by_word: bool, intro: &str) -> Vec<Cue> {
    let mut all = vec![Cue { at: 0., text: intro.into(), part: false }];
    for l in lines {
        let (mut at, mut part) = (l.at, false);
        loop {
            let (text, next) = if by_word { words::piece(l, at as f64) } else { (l.text.as_str(), None) };
            // The same words again are on show already.
            if part || all.last().is_none_or(|c| c.text != text) {
                all.push(Cue { at: at as f64, text: text.into(), part });
            }
            match next {
                Some(t) if t > at => (at, part) = (t, true),
                _ => break,
            }
        }
    }
    all
}

/// Puts cues into one text, and says how many of them fit. The first always does.
pub fn text(cues: &[Cue]) -> (String, usize) {
    let (mut s, mut n) = (String::new(), 0);
    for c in cues {
        if !c.quiet() {
            if !s.is_empty() && s.encode_utf16().count() + c.long() > ROOM {
                break;
            }
            if !s.is_empty() {
                s.push_str(if c.part { " " } else { " / " });
            }
            s.push_str(&c.text);
        }
        n += 1;
    }
    // Only notes: the last one is it.
    if s.is_empty() {
        s = cues.last().map_or(String::new(), |c| c.text.clone());
    }
    (s, n)
}

/// When another change may go out, in seconds.
pub fn due(sent: &[f64], hold: f64, now: f64) -> f64 {
    let recent: Vec<f64> = sent.iter().copied().filter(|t| *t > now - SPAN).collect();
    let free = match recent[..] {
        [] => now,
        [.., last] if recent.len() < MOST => last + GAP,
        _ => recent[recent.len() - MOST] + SPAN,
    };
    free.max(hold).max(now)
}

/// One way to spread the lines over the changes, as far as it has been thought through.
#[derive(Clone)]
struct Way {
    /// When the last changes are, the newest one at the end.
    at: Vec<f64>,
    /// How much the newest one holds.
    long: usize,
    /// How many cues went out with the change made now.
    holds: usize,
    first: bool,
    /// Adds up how early lines are shown because they share. Twice as early is four
    /// times as bad, so no line has to be very early.
    cost: f64,
}

impl Way {
    /// When the next change is allowed.
    fn free(&self) -> f64 {
        let n = self.at.len();
        let full = if n >= MOST { self.at[n - MOST] + SPAN } else { 0. };
        full.max(self.at[n - 1] + GAP)
    }
    fn change(&mut self, at: f64, long: usize) {
        self.at.push(at);
        if self.at.len() > MOST {
            self.at.remove(0);
        }
        (self.long, self.first) = (long, false);
    }
}

/// How many ways are followed at the same time.
const WAYS: usize = 160;

/// How many of the `coming` cues have to go out with a change made `now`, so that every
/// later one can be on time. `at` gives their times, `long` is how much the change
/// holds already, and `end` is when the next song will need changes of its own.
pub fn join(sent: &[f64], now: f64, long: usize, coming: &[Cue], at: impl Fn(&Cue) -> f64, end: Option<f64>) -> usize {
    let mut start: Vec<f64> = sent.iter().copied().filter(|t| *t > now - SPAN).collect();
    start.push(now);
    start.drain(..start.len().saturating_sub(MOST));
    let mut ways = vec![Way { at: start, long, holds: 0, first: true, cost: 0. }];
    let end = end.filter(|e| (now..now + AHEAD).contains(e));
    for c in coming {
        let t = at(c);
        if t >= end.unwrap_or(now + AHEAD) {
            break;
        }
        let mut more = vec![];
        for mut w in ways {
            if t >= w.free() {
                let mut own = w.clone();
                own.change(t, c.long());
                more.push(own);
            }
            // Notes and pieces of a line mind less.
            let much = if c.quiet() { 0.1 } else if c.part { 0.4 } else { 1. };
            w.cost += (t - w.at[w.at.len() - 1]).powi(2) * much;
            if !c.quiet() && w.long + c.long() > ROOM {
                w.cost += 10_000.;
            }
            w.long += c.long();
            w.holds += w.first as usize;
            more.push(w);
        }
        more.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        more.truncate(WAYS);
        ways = more;
    }
    if let Some(e) = end {
        // The next song takes one to begin with, and should not have to wait for it.
        ways.iter_mut().for_each(|w| w.cost += (w.free() - e).max(0.).powi(2));
    }
    ways.into_iter().min_by(|a, b| a.cost.total_cmp(&b.cost)).map_or(0, |w| w.holds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lrc;

    #[test]
    fn lines_become_cues() {
        let l = lrc::synced("[00:10]one\n[00:12]two\n[00:14]two\n[00:16]\n[00:20]three");
        let c = cues(&l, false, "♪ Nora");
        assert_eq!(c.iter().map(|c| (c.at, c.text.as_str())).collect::<Vec<_>>(), [(0., "♪ Nora"), (10e3, "one"), (12e3, "two"), (16e3, "♪"), (20e3, "three")]);
        assert_eq!(text(&c[1..3]), ("one / two".into(), 2));
        assert_eq!(text(&c[..2]), ("one".into(), 2), "a note gives way");
        assert_eq!(text(&c[3..4]), ("♪".into(), 1));
        // What does not fit is left for the next change instead of being cut off.
        let long: Vec<Cue> = (0..4).map(|i| Cue { at: i as f64, text: "x".repeat(50), part: false }).collect();
        assert_eq!(text(&long).1, 2);
        assert_eq!(text(&[Cue { at: 0., text: "x".repeat(300), part: false }]).1, 1);
    }

    #[test]
    fn slow_lines_are_left_alone() {
        let c: Vec<Cue> = (1..9).map(|i| Cue { at: i as f64 * 4100., text: "line".into(), part: false }).collect();
        assert_eq!(join(&[], 0., 7, &c, |c| c.at / 1000., None), 0);
        // Five quick ones are fine after a rest.
        let quick: Vec<Cue> = (1..5).map(|i| Cue { at: i as f64 * 1000., text: "line".into(), part: false }).collect();
        assert_eq!(join(&[], 0., 7, &quick, |c| c.at / 1000., None), 0);
        // But not when some were used up just before.
        assert!(join(&[-3., -2., -1.], 0., 7, &quick, |c| c.at / 1000., None) > 0);
    }

    #[test]
    fn changes_wait_when_they_must() {
        assert_eq!(due(&[], 0., 7.), 7.);
        assert_eq!(due(&[1.], 30., 7.), 30., "waits when told to");
        assert_eq!(due(&[7.], 0., 7.), 7. + GAP);
        assert_eq!(due(&[1., 2., 3., 4.], 0., 7.), 7.);
        assert_eq!(due(&[1., 2., 3., 4., 5.], 0., 7.), 1. + SPAN);
    }
}
