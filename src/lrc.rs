//! Reading lyrics, with or without times, and finding the line for a moment.

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Line {
    /// Milliseconds from the start of the song, or `LATER`.
    pub at: u32,
    pub text: String,
    /// How far into `text` the singing has got at some moments, where that is known.
    pub marks: Vec<(u32, usize)>,
}

/// Stands for a stretch without words.
pub const BREAK: &str = "♪";
/// Stands in for the time of a line that has none yet.
pub const LATER: u32 = u32::MAX;

/// Milliseconds in a tag's inside such as `1:02.5`, `01:02.503` or `01:02:50`.
fn stamp(s: &str) -> Option<u32> {
    let (m, rest) = s.split_once(':')?;
    let (sec, frac) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    let digits = |s: &str, most: usize| !s.is_empty() && s.len() <= most && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(m, 3) || !digits(sec, 2) || !digits(frac, 6) {
        return None;
    }
    let frac = (format!("0.{frac}").parse::<f64>().ok()? * 1000.).round() as u32;
    Some((m.parse::<u32>().ok()? * 60 + sec.parse::<u32>().ok()?) * 1000 + frac)
}

/// A line with single spaces, and the `<00:12.34>` word times taken out of it.
fn words(s: &str) -> (String, Vec<(u32, usize)>) {
    let (mut o, mut marks, mut rest, mut gap) = (String::new(), vec![], s, false);
    while let Some(c) = rest.chars().next() {
        let tag = rest.strip_prefix('<').and_then(|r| r.split_once('>')).and_then(|(t, after)| Some((stamp(t)?, after)));
        if (tag.is_some() || !c.is_whitespace()) && std::mem::take(&mut gap) && !o.is_empty() && !o.ends_with(' ') {
            o.push(' ');
        }
        if let Some((t, after)) = tag {
            marks.push((t, o.len()));
            rest = after;
            continue;
        }
        if c.is_whitespace() {
            gap = true;
        } else {
            o.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    o.truncate(o.trim_end().len());
    marks.iter_mut().for_each(|m| m.1 = m.1.min(o.len()));
    (o, marks)
}

/// Lines with times, in order. Empty when the text has none.
pub fn synced(text: &str) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    let mut offset = 0i64;
    for l in text.trim_start_matches('\u{feff}').lines() {
        let (mut rest, mut times) = (l.trim(), vec![]);
        // One line may carry several times, for a chorus.
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            match stamp(tag.trim()) {
                Some(t) => times.push(t),
                None => {
                    if let Some(v) = tag.strip_prefix("offset:").and_then(|v| v.trim().parse::<i64>().ok()) {
                        offset = v.clamp(-60_000, 60_000);
                    }
                    if times.is_empty() {
                        break;
                    }
                }
            }
            rest = after.trim_start();
        }
        if times.is_empty() {
            continue;
        }
        let (mut words, mut marks) = words(rest);
        if words.is_empty() {
            words = BREAK.into();
        }
        // Word times are only right for one of several lines.
        if times.len() > 1 || words == BREAK || !crate::words::sound(&marks) {
            marks.clear();
        }
        out.extend(times.into_iter().map(|at| Line { at, text: words.clone(), marks: marks.clone() }));
    }
    // A positive offset means the words should come sooner.
    let sooner = |t: &mut u32| *t = (*t as i64 - offset).max(0) as u32;
    out.iter_mut().for_each(|l| {
        sooner(&mut l.at);
        l.marks.iter_mut().for_each(|m| sooner(&mut m.0));
    });
    out.sort_by_key(|l| l.at);
    out
}

/// Lines without times.
pub fn plain(text: &str) -> Vec<Line> {
    let sung = |l: &&str| {
        // Neither "[Chorus]" nor anything that has a time.
        let tag = l.strip_prefix('[').and_then(|r| r.split_once(']'));
        !l.is_empty() && !tag.is_some_and(|(t, rest)| rest.is_empty() || stamp(t.trim()).is_some())
    };
    let words = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(sung);
    words.map(|t| Line { at: LATER, text: t.split_whitespace().collect::<Vec<_>>().join(" "), marks: vec![] }).collect()
}

/// What `write` has written: lines with times, then any that have none yet.
pub fn kept(text: &str) -> Vec<Line> {
    let mut l = synced(text);
    l.extend(plain(text));
    l
}

/// Whatever someone pasted.
pub fn read(text: &str) -> Vec<Line> {
    let l = synced(text);
    if l.is_empty() { plain(text) } else { l }
}

pub fn write(lines: &[Line]) -> String {
    // Hundredths are what every player reads, thousandths keep it exact.
    let time = |t: u32| format!("{:02}:{:02}.{:03}", t / 60_000, t / 1000 % 60, t % 1000);
    lines.iter().map(|l| {
        if l.at == LATER {
            return format!("{}\r\n", l.text);
        }
        if l.text == BREAK {
            return format!("[{}] \r\n", time(l.at));
        }
        let mut text = l.text.clone();
        for (t, i) in l.marks.iter().rev() {
            text.insert_str(*i, &format!("<{}>", time(*t)));
        }
        format!("[{}] {text}\r\n", time(l.at))
    }).collect()
}

/// The line being sung at `ms`, if the singing has begun.
pub fn at(lines: &[Line], ms: f64) -> Option<usize> {
    lines.partition_point(|l| l.at as f64 <= ms).checked_sub(1)
}

/// True for text that runs from right to left, even with a few Latin words in it.
pub fn rtl(text: &str) -> bool {
    let (mut right, mut left) = (0, 0);
    for c in text.chars() {
        match c as u32 {
            0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC | 0x1_E800..=0x1_EFFF => right += 1,
            _ if c.is_alphabetic() => left += 1,
            _ => {}
        }
    }
    right * 5 > (right + left) * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(t: &str) -> Vec<u32> {
        synced(t).iter().map(|l| l.at).collect()
    }

    #[test]
    fn reads_every_usual_way_to_write_a_time() {
        assert_eq!(times("[0:05.00] a\n[00:09.5]b\n[1:02]c\n[01:03:25] d\n[100:00.123]e"), [5000, 9500, 62_000, 63_250, 6_000_123]);
        assert_eq!(times("[1:2:3:4] a\n[aa:bb] b\n[:] c\n[1234:00.0] d\n[0:123.0] e"), [0u32; 0]);
    }

    #[test]
    fn keeps_the_words_as_they_were() {
        let l = synced("\u{feff}[ti:Song]\r\n[ar:Someone]\r\n[00:01.00]  Hello,  [world]  \r\n[00:02.00]\r\n[00:03.00] <00:03.10>One <00:03.50> two <3\r\nno time here");
        let words: Vec<&str> = l.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(words, ["Hello, [world]", BREAK, "One two <3"]);
        assert_eq!(synced("[00:01.00] بمیرم من")[0].text, "بمیرم من");
    }

    #[test]
    fn repeated_lines_and_offsets() {
        assert_eq!(times("[00:10.00][00:50.00]chorus\n[00:20.00]verse"), [10_000, 20_000, 50_000]);
        assert_eq!(times("[offset:+500]\n[00:10.00]a\n[00:00.20]b"), [0, 9500]);
        assert_eq!(times("[offset:-500]\n[00:10.00]a"), [10_500]);
    }

    #[test]
    fn text_without_times_says_so() {
        let l = read("[Chorus]\r\none\r\n\r\n  two \nthree");
        assert_eq!(l, plain("one\ntwo\nthree"));
        assert!(l.len() == 3 && l.iter().all(|l| l.at == LATER));
        assert_eq!(kept(&write(&l)), l);
        let half = kept("[ti:x]\n[00:01]a\n[00:03]\nb\nc");
        assert_eq!(half.iter().map(|l| l.at).collect::<Vec<_>>(), [1000, 3000, LATER, LATER]);
        assert_eq!(kept(&write(&half)), half);
        assert!(read(" \r\n \n").is_empty());
    }

    #[test]
    fn written_lyrics_read_back_the_same() {
        let l = synced("[00:00.01]a\n[00:59.999]\n[61:07.120]گفتی چراغ‌ها\n[61:08]b");
        assert_eq!(synced(&write(&l)), l);
    }

    #[test]
    fn finds_the_line_for_a_moment() {
        let l = synced("[00:01.00]a\n[00:02.00]b\n[00:02.00]c\n[00:04.00]d");
        let on = |ms| at(&l, ms);
        assert_eq!([on(-5.), on(0.), on(999.9), on(1000.), on(1999.), on(2000.), on(3999.), on(9e9)], [None, None, None, Some(0), Some(0), Some(2), Some(2), Some(3)]);
        assert_eq!(at(&[], 5.), None);
    }

    #[test]
    fn knows_which_way_text_runs() {
        for t in ["بمیرم من", "שלום", "ساقی (Remix)", "«سلام!» 12"] {
            assert!(rtl(t), "{t}");
        }
        for t in ["", "♪", "Hello", "Hello سلام my friend", "夜の灯り", "123"] {
            assert!(!rtl(t), "{t}");
        }
    }
}
