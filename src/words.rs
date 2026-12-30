//! When each word of a line is sung: as LRCLib knows it, or as good a guess as
//! the times of the lines allow.

use crate::{json::Json, lrc::{Line, BREAK, LATER}};

/// The longest a guess lets one letter last, and the shortest, in milliseconds.
const SLOW: f32 = 230.;
const FAST: f32 = 35.;
/// Discord takes a new text about this often.
const PART: u32 = 4100;

// ---- LRCLib's own format ----

/// One value of a "key: value" line.
fn value(v: &str) -> String {
    let v = v.trim();
    match v.as_bytes() {
        [b'"', ..] => Json::parse(&format!("[{v}]")).and_then(|j| j.list().first().and_then(|j| if let Json::Str(s) = j { Some(s.clone()) } else { None })).unwrap_or_default(),
        [b'\'', .., b'\''] => v[1..v.len() - 1].replace("''", "'"),
        _ => v.into(),
    }
}

#[derive(Default)]
struct Item {
    text: String,
    from: Option<u32>,
    to: Option<u32>,
}

impl Item {
    fn set(&mut self, key: &str, v: &str) {
        match key {
            "text" => self.text = value(v),
            "start_ms" => self.from = v.trim().parse().ok(),
            "end_ms" => self.to = v.trim().parse().ok(),
            _ => {}
        }
    }
}

/// Lyrics in the YAML that LRCLib calls a lyricsfile. Only what it is known to
/// write is understood; empty when there is nothing of use.
pub fn read(file: &str) -> Vec<Line> {
    let mut items: Vec<(Item, Vec<Item>)> = vec![];
    // How far in the list of lines is.
    let mut edge = None;
    for l in file.lines().skip_while(|l| l.trim_end() != "lines:").skip(1) {
        let body = l.trim_start();
        let mut depth = l.len() - body.len();
        let new = body.strip_prefix("- ");
        if depth == 0 && new.is_none() && !body.is_empty() {
            break;
        }
        let body = new.unwrap_or(body);
        let edge = *edge.get_or_insert(depth);
        if new.is_some() {
            if depth == edge {
                items.push(Default::default());
            } else if let Some(i) = items.last_mut() {
                i.1.push(Item::default());
            }
            depth += 2;
        }
        if let (Some((key, v)), Some((line, words))) = (body.split_once(':'), items.last_mut()) {
            match words.last_mut().filter(|_| depth > edge + 2) {
                Some(w) => w.set(key, v),
                None => line.set(key, v),
            }
        }
    }
    // A second voice may start before the line that is written ahead of it.
    items.retain(|i| i.0.from.is_some());
    items.sort_by_key(|i| i.0.from);
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: Vec<Line> = vec![];
    for (i, (l, words)) in items.iter().enumerate() {
        let at = l.from.unwrap_or(0);
        let said: String = words.iter().map(|w| w.text.as_str()).collect();
        let text = if words.is_empty() || l.text.contains(' ') || !said.contains(' ') { flat(&l.text) } else { flat(&said) };
        if text.is_empty() || text == BREAK {
            out.push(Line { at, text: BREAK.into(), ..Default::default() });
            continue;
        }
        let marks = place(&text, words, l.to).unwrap_or_default();
        out.push(Line { at, text, marks });
        // Where a line ends only matters when nothing follows for a while.
        let next = items.get(i + 1).and_then(|n| n.0.from).unwrap_or(u32::MAX);
        if let Some(end) = l.to.filter(|end| *end > at && next.saturating_sub(*end) > 5000) {
            out.push(Line { at: end, text: BREAK.into(), ..Default::default() });
        }
    }
    out
}

/// Finds the words in their line. None when they do not match it.
fn place(text: &str, words: &[Item], end: Option<u32>) -> Option<Vec<(u32, usize)>> {
    let mut marks: Vec<(u32, usize)> = vec![];
    let mut rest = text.char_indices().peekable();
    for w in words {
        let from = w.from?;
        while rest.next_if(|c| c.1 == ' ').is_some() {}
        let here = rest.peek().map_or(text.len(), |c| c.0);
        for c in w.text.chars().filter(|c| !c.is_whitespace()) {
            while rest.next_if(|c| c.1 == ' ').is_some() {}
            rest.next_if(|x| x.1 == c)?;
        }
        marks.push((from, here));
        if let Some(to) = w.to {
            marks.push((to, rest.peek().map_or(text.len(), |c| c.0)));
        }
    }
    if marks.last()?.1 < text.len() {
        marks.push((end?, text.len()));
    }
    sound(&marks).then_some(marks)
}

/// True for times and places that only ever go forward.
pub fn sound(marks: &[(u32, usize)]) -> bool {
    !marks.is_empty() && marks.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1)
}

// ---- guessing ----

/// Where each word begins. Chinese and Japanese have no spaces between theirs, so
/// every sign counts as one.
pub fn starts(text: &str) -> Vec<usize> {
    let sign = |c: char| matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF);
    let mut before = ' ';
    text.char_indices().filter(|(_, c)| {
        let new = *c != ' ' && (before == ' ' || sign(*c));
        before = *c;
        new
    }).map(|c| c.0).collect()
}

/// How long a word takes compared to others: its letters, and a little for itself.
fn weight(word: &str) -> f32 {
    1.5 + word.chars().filter(|c| c.is_alphanumeric()).count() as f32
}

/// The same for a whole line.
fn heavy(l: &Line) -> f32 {
    let from = starts(&l.text);
    from.iter().zip(from.iter().skip(1).chain([&l.text.len()])).map(|(a, b)| weight(&l.text[*a..*b])).sum()
}

/// Puts lines that have no time yet about where they may be, to scroll by. That is
/// far too rough to show anyone else. `all` is the length of the song.
pub fn spread(lines: &mut [Line], all: u32) {
    let Some(n) = lines.iter().position(|l| l.at == LATER) else { return };
    let (from, count) = (n.checked_sub(1).map_or(all / 16, |i| lines[i].at + 3000) as f32, (lines.len() - n) as f32);
    let to = (all as f32 * 0.95).max(from + count * if all > 0 { 500. } else { 3000. });
    let sum: f32 = lines[n..].iter().map(heavy).sum();
    let mut done = 0.;
    for l in &mut lines[n..] {
        l.at = (from + (to - from) * done / sum.max(1.)) as u32;
        done += heavy(l);
    }
}

/// Gives every line without word times a guess at them. `all` is the length of the
/// song in milliseconds, or 0.
pub fn guess(lines: &mut [Line], all: u32) {
    let n = lines.len();
    let next: Vec<u32> = (0..n).map(|i| lines.get(i + 1).map_or(all, |l| l.at)).collect();
    // How fast this song is sung, going by its quicker lines: the others rest at the end.
    let mut paces: Vec<f32> = lines.iter().zip(&next).filter(|(l, n)| l.text != BREAK && **n > l.at).map(|(l, n)| (n - l.at) as f32 / heavy(l).max(1.)).collect();
    paces.sort_by(f32::total_cmp);
    let pace = paces.get(paces.len() * 2 / 5).copied().unwrap_or(90.).clamp(FAST, SLOW);
    for (l, next) in lines.iter_mut().zip(next) {
        if l.text == BREAK {
            continue;
        }
        let room = if next > l.at { (next - l.at) as f32 * 0.96 } else { f32::MAX };
        if let Some((t, i)) = l.marks.last().copied() {
            if i < l.text.len() {
                let more = (weight(&l.text[i..]) * pace).min((l.at as f32 + room - t as f32).max(120.));
                l.marks.push((t + more as u32, l.text.len()));
            }
            continue;
        }
        let words = starts(&l.text);
        let all = heavy(l).max(1.);
        let long = (all * pace * 1.2).min(room);
        let mut done = 0.;
        for (i, a) in words.iter().enumerate() {
            l.marks.push((l.at + (long * done / all) as u32, *a));
            done += weight(&l.text[*a..words.get(i + 1).copied().unwrap_or(l.text.len())]);
        }
        l.marks.push((l.at + long as u32, l.text.len()));
    }
}

// ---- pieces for Discord ----

/// The piece of a line that is sung at `ms`, and when the next piece begins. Slow
/// lines come in pieces as short as Discord's limits allow, others stay whole.
pub fn piece(l: &Line, ms: f64) -> (&str, Option<u32>) {
    let (Some(first), Some(last)) = (l.marks.first(), l.marks.last()) else { return (&l.text, None) };
    let n = (last.0 - first.0) / PART;
    // Only between words, never inside of one.
    let cuts: Vec<(u32, usize)> = l.marks.iter().copied().filter(|m| m.1 > 0 && m.1 < l.text.len() && l.text[..m.1].ends_with(' ')).collect();
    let mut from = 0;
    let mut since = l.at.min(first.0);
    for i in 1..n.max(1) {
        let goal = first.0 + (last.0 - first.0) / n * i;
        let Some(cut) = cuts.iter().filter(|c| c.0 >= since + PART && c.1 > from).min_by_key(|c| c.0.abs_diff(goal)) else { break };
        // What is left has to be worth a turn of its own.
        if last.0.saturating_sub(cut.0) < PART / 2 {
            break;
        }
        if ms < cut.0 as f64 {
            return (l.text[from..cut.1].trim_end(), Some(cut.0));
        }
        (since, from) = *cut;
    }
    (&l.text[from..], None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lrc;

    const FILE: &str = "version: '1.0'\nmetadata:\n  title: Lanterns\n  duration_ms: 90000\nlines:\n- text: 'We hung: lanterns'\n  start_ms: 1000\n  end_ms: 3000\n  words:\n  - text: 'We '\n    start_ms: 1100\n  - text: \"hung: \"\n    start_ms: 1500\n    end_ms: 1900\n  - text: lan\n    start_ms: 2100\n  - text: terns\n    start_ms: 2500\n- text: Don''t mind\n  start_ms: 3000\n  end_ms: 4000\n- text: Late\n  start_ms: 20000\n  end_ms: 21000\nplain: |\n  We hung\n  - text: no\n";

    #[test]
    fn reads_what_lrclib_writes() {
        let l = read(FILE);
        assert_eq!(l.iter().map(|l| (l.at, l.text.as_str())).collect::<Vec<_>>(), [(1000, "We hung: lanterns"), (3000, "Don''t mind"), (4000, BREAK), (20_000, "Late"), (21_000, BREAK)][..]);
        assert_eq!(l[0].marks, [(1100, 0), (1500, 3), (1900, 8), (2100, 9), (2500, 12), (3000, 17)]);
        assert!(l[1].marks.is_empty());
        let l = read(&FILE.replace("start_ms: 3000", "start_ms: 900"));
        assert_eq!((l[0].text.as_str(), l[1].text.as_str()), ("Don''t mind", "We hung: lanterns"), "voices that overlap");
        assert!(read("").is_empty() && read("lines:\nplain: x").is_empty() && read("lines:\n- text: x\n  start_ms: no").is_empty());
        // Kept in an ordinary .lrc file without losing anything.
        assert_eq!(lrc::synced(&lrc::write(&l)), l);
    }

    #[test]
    fn a_note_with_word_times_is_only_a_break() {
        let l = read("lines:\n- text: ♪\n  start_ms: 1000\n  end_ms: 2000\n  words:\n  - text: ♪\n    start_ms: 1200\n    end_ms: 1900\n");
        assert!(l[0].text == BREAK && l[0].marks.is_empty());
        // Not even marks in the wrong place may stop it from being saved.
        assert_eq!(lrc::write(&[Line { at: 1000, text: BREAK.into(), marks: vec![(1200, 0), (1900, 3)] }]), "[00:01.000] \r\n");
    }

    #[test]
    fn lines_without_times_fill_the_rest_of_the_song() {
        for (text, all) in [("a b\nc\nd e f", 200_000), ("[00:30]a\nb\nc", 200_000), ("[03:19]a\nb\nc", 200_000), ("a\nb", 0)] {
            let mut l = lrc::kept(text);
            spread(&mut l, all);
            assert!(l.windows(2).all(|w| w[0].at < w[1].at) && l.iter().all(|l| l.at != LATER), "{l:?}");
        }
        spread(&mut [], 5);
    }

    #[test]
    fn words_that_do_not_belong_are_left_out() {
        let l = read(&FILE.replace("text: terns", "text: turns"));
        assert!(l[0].marks.is_empty() && l[0].text == "We hung: lanterns");
        let l = read(&FILE.replace("start_ms: 2500", "start_ms: 900"));
        assert!(l[0].marks.is_empty());
    }

    #[test]
    fn guesses_stay_within_their_line() {
        let mut l = lrc::synced("[00:10]One little lantern\n[00:12]two\n[00:14]\n[00:20]چراغ‌های کنار دریا\n[00:50]夜の灯り\n[00:52]<00:52.5>end <00:53>here");
        guess(&mut l, 60_000);
        for (i, a) in l.iter().enumerate().filter(|a| a.1.text != BREAK) {
            let end = l.get(i + 1).map_or(60_000, |n| n.at);
            assert!(sound(&a.marks) && a.marks[0].0 >= a.at && a.marks.last().unwrap().0 <= end, "{a:?}");
            assert_eq!(a.marks.last().unwrap().1, a.text.len());
            assert!(a.marks.iter().all(|m| a.text.is_char_boundary(m.1)));
        }
        assert_eq!((l[0].marks.len(), l[3].marks.len(), l[4].marks.len()), (4, 4, 5));
        assert!(l[2].marks.is_empty(), "nothing is sung in a break");
        assert!(l[3].marks.last().unwrap().0 < 30_000, "a long wait is not one long word");
        assert_eq!(l[5].marks[..2], [(52_500, 0), (53_000, 4)], "real times stay");
        guess(&mut [], 0);
    }

    #[test]
    fn slow_lines_reach_discord_in_pieces() {
        let mut l = lrc::synced("[00:10]one two three four five six seven eight\n[00:22]quick line\n[00:24]x");
        guess(&mut l, 30_000);
        l[0].marks = l[0].marks.iter().enumerate().map(|(i, m)| (10_000 + i as u32 * 1500, m.1)).collect();
        let (mut ms, mut all, mut times) = (10_000., vec![], vec![]);
        loop {
            let (s, next) = piece(&l[0], ms);
            all.push(s);
            let Some(n) = next else { break };
            times.push(n - ms as u32);
            ms = n as f64;
        }
        assert_eq!(all.join(" "), l[0].text, "every word, once");
        assert!(all.len() == 2 && times.iter().all(|t| *t >= PART), "{all:?} {times:?}");
        assert_eq!(piece(&l[1], 22_500.), ("quick line", None));
    }

    /// Reads every file in a folder that was filled from LRCLib by hand.
    #[test]
    #[ignore]
    fn reads_real_files() {
        for f in std::fs::read_dir(std::env::var("LYRICS").unwrap()).unwrap() {
            let f = f.unwrap().path();
            let text = std::fs::read_to_string(&f).unwrap();
            let l = read(&text);
            let sung = l.iter().filter(|l| l.text != BREAK);
            println!("{:?}: {} lines, {} with words, {} in the file", f.file_name().unwrap(), sung.clone().count(), sung.filter(|l| !l.marks.is_empty()).count(), text.matches("\n- text:").count());
            assert_eq!(lrc::synced(&lrc::write(&l)), l);
        }
    }
}
