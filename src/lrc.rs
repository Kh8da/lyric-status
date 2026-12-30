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

fn right(c: char) -> bool {
    // The comma and the percent sign have no direction, like ours.
    !matches!(c, '،' | '٪') && matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC | 0x1_E800..=0x1_EFFF)
}

/// True for text that runs from right to left, even with a few Latin words in it.
pub fn rtl(text: &str) -> bool {
    let (mut r, mut l) = (0, 0);
    for c in text.chars() {
        match c {
            _ if right(c) => r += 1,
            _ if c.is_alphabetic() => l += 1,
            _ => {}
        }
    }
    r * 5 > (r + l) * 2
}

/// Rearranges a line that runs from right to left, so that it looks right in a place
/// that lays everything out from the left. The words of each alphabet are turned the
/// right way by whoever draws them, so only the stretches change places.
pub fn from_left(text: &str) -> String {
    #[derive(PartialEq, Clone, Copy)]
    enum Way {
        Right,
        Left,
        Between,
    }
    let mut parts: Vec<(Way, String)> = vec![];
    let mut gap = String::new();
    for c in text.chars() {
        let last = parts.last().map(|p| p.0);
        let way = match c {
            // Numbers go along with the word before them.
            _ if c.is_numeric() => last.unwrap_or(Way::Left),
            _ if right(c) => Way::Right,
            _ if c.is_alphabetic() => Way::Left,
            _ => {
                gap.push(c);
                continue;
            }
        };
        let gap = std::mem::take(&mut gap);
        match parts.last_mut().filter(|p| p.0 == way) {
            Some(p) => p.1 += &gap,
            None => {
                // In "4K" the number belongs to what follows it.
                let (mut gap, mut own) = (gap, String::new());
                if let Some((_, p)) = parts.last_mut().filter(|_| way == Way::Left && gap.is_empty()) {
                    own = p.split_off(p.trim_end_matches(char::is_numeric).len());
                    if !own.is_empty() {
                        gap = p.split_off(p.trim_end_matches(|c: char| !right(c) && !c.is_alphanumeric()).len());
                    }
                }
                parts.extend([(Way::Between, gap), (way, own)]);
            }
        }
        parts.last_mut().unwrap().1.push(c);
    }
    parts.push((Way::Between, gap));
    // Says so, for places that go by the first letter.
    let mut o = String::from("\u{200e}");
    for (way, s) in parts.iter().rev() {
        if *way != Way::Between {
            // A number would join the words before it.
            if s.starts_with(char::is_numeric) {
                o.push('\u{200e}');
            }
            o += s;
            continue;
        }
        // What stands between them has no direction of its own, so it is turned here.
        let mut signs: Vec<String> = vec![];
        for c in s.chars() {
            let flag = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
            let joins = matches!(c, '\u{fe0f}' | '\u{200d}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}');
            match signs.last_mut().filter(|l| joins || l.ends_with('\u{200d}') || flag(c) && l.ends_with(flag)) {
                Some(l) => l.push(c),
                None => signs.push(mirror(c).into()),
            }
        }
        o.extend(signs.into_iter().rev());
    }
    o
}

/// Brackets as they look from the other side.
fn mirror(c: char) -> char {
    const PAIRS: [char; 10] = ['(', ')', '[', ']', '{', '}', '<', '>', '«', '»'];
    PAIRS.iter().position(|p| *p == c).map_or(c, |i| PAIRS[i ^ 1])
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
    fn mixed_lines_look_right_from_the_left() {
        for (line, turned) in [
            ("چراغ", "چراغ"),
            ("داره با من bitch", "bitch داره با من"),
            ("چراغ rain on دریا", "دریا rain on چراغ"),
            ("(remix) چراغ، boy!", "!boy ،چراغ (remix)"),
            ("چراغ (دریا)", "(چراغ (دریا"),
            ("چراغ 12", "چراغ 12"),
            ("چراغ دریا،", "،چراغ دریا"),
            ("چراغ 12 boy", "boy چراغ 12"),
            ("چراغ 👍🏽🇮🇷", "🇮🇷👍🏽 چراغ"),
        ] {
            assert_eq!(from_left(line), format!("\u{200e}{turned}"));
        }
        assert_eq!(from_left("چراغ 4K"), "\u{200e}\u{200e}4K چراغ");
        assert_eq!(from_left("12 چراغ"), "\u{200e}چراغ \u{200e}12");
    }

    /// Writes a page on which a browser can check both orders: LYRICS is the folder.
    #[test]
    #[ignore]
    fn page_of_mixed_lines() {
        let signs = ["چراغ", "دریا", "boy", "rain on", "12", "(", ")", "!", "،", "؟", " ", " ", "♪", "،", "it's", "«", "»", "۳"];
        let mut n = 7u32;
        let mut rows = String::new();
        for _ in 0..400 {
            let mut line = String::from("کنار");
            for _ in 0..n % 9 + 1 {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 1;
                line += signs[(n >> 8) as usize % signs.len()];
            }
            line = line.trim().into();
            if rtl(&line) {
                rows += &format!("<p dir=rtl>{line}</p><p dir=ltr>{}</p>\n", from_left(&line));
            }
        }
        let to = std::path::Path::new(&std::env::var("LYRICS").unwrap()).join("mixed.html");
        std::fs::write(to, format!("<!doctype html><meta charset=utf-8><style>p{{width:max-content;font:20px Segoe UI}}</style>{rows}")).unwrap();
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
