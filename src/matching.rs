//! Picking the right lyrics out of what LRCLib has.

use crate::{lrc::{self, Line}, words};

/// What is playing, as the player describes it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds, or 0 when the player does not say.
    pub secs: f64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Found {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub secs: f64,
    pub synced: Option<String>,
    pub plain: Option<String>,
    /// LRCLib's own format, where it has a time for every word.
    pub words: Option<String>,
}

impl Found {
    /// The lyrics, with as much about their times as there is.
    pub fn lines(&self) -> Vec<Line> {
        let timed = self.words.as_deref().map(words::read).unwrap_or_default();
        match (&self.synced, &self.plain) {
            _ if !timed.is_empty() => timed,
            (Some(s), _) => lrc::read(s),
            (_, Some(p)) => lrc::plain(p),
            _ => vec![],
        }
    }
}

/// Small letters, single spaces, no punctuation, and one spelling for the
/// letters that Persian and Arabic keyboards type differently.
pub fn simple(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ي' | 'ى' => 'ی',
            'ك' => 'ک',
            'ة' | 'ۀ' => 'ه',
            'أ' | 'إ' | 'ٱ' => 'ا',
            '’' | '\'' | '`' | '\u{200c}' | '\u{200d}' | '\u{300}'..='\u{36f}' | '\u{64b}'..='\u{65f}' => continue,
            c => c,
        };
        if c.is_alphanumeric() {
            o.push(c);
        } else if !o.is_empty() && !o.ends_with(' ') {
            o.push(' ');
        }
    }
    o.truncate(o.trim_end().len());
    o
}

/// The first position of any of `words`, whatever their case.
fn find_any(s: &str, words: &[&str]) -> Option<usize> {
    // Only ASCII is folded, so positions stay the same.
    let low = s.to_ascii_lowercase();
    words.iter().filter_map(|w| low.find(w)).min()
}

/// The main artist: no guests, no "- Topic" from YouTube.
pub fn clean_artist(s: &str) -> String {
    let end = find_any(s, &[",", "&", ";", " feat.", " feat ", " ft.", " ft ", " featuring ", " x ", " - topic"]).unwrap_or(s.len());
    let mut o = without_brackets(&s[..end], |_| true);
    if o.len() > 4 && o.to_ascii_lowercase().ends_with("vevo") {
        o.truncate(o.len() - 4);
    }
    let o = o.trim();
    if o.is_empty() { s.trim().into() } else { o.into() }
}

/// Words that make a bracketed part of a title noise.
const NOISE: &[&str] = &["official", "lyric", "video", "audio", "visualizer", " hd", " hq", " 4k", " feat", " ft.", " ft ", " with ", " prod"];
/// The same for a part after a dash, which is more often the song's real name.
const TAIL: &[&str] = &["remaster", "live at", "live from", "single version", "radio edit", "official video", "official audio", "official music", "lyric video", "lyrics video"];

/// The title without "(feat. X)", "[Official Video]", "- Remastered 2011".
pub fn clean_title(s: &str) -> String {
    let has = |part: &str, words: &[&str]| find_any(&format!(" {part}"), words).is_some();
    let mut o = without_brackets(s, |part| part.starts_with('[') || has(&part[1..], NOISE) || has(&part[1..], TAIL));
    if let Some(i) = find_any(&o, &[" feat.", " ft."]).filter(|i| *i > 0) {
        o.truncate(i);
    }
    while let Some((a, b)) = o.rsplit_once(" - ") {
        if !has(b, TAIL) || a.trim().is_empty() {
            break;
        }
        o = a.into();
    }
    let o = o.trim();
    if o.is_empty() { s.trim().into() } else { o.into() }
}

/// Leaves out the bracketed parts that `drop` picks. It sees them with their
/// opening bracket.
fn without_brackets(s: &str, drop: impl Fn(&str) -> bool) -> String {
    let (mut o, mut rest) = (String::new(), s);
    while let Some(i) = rest.find(['(', '[']) {
        let close = if rest[i..].starts_with('(') { ')' } else { ']' };
        let Some(n) = rest[i..].find(close) else { break };
        if drop(&rest[i..i + n]) {
            o.push_str(rest[..i].trim_end());
        } else {
            o.push_str(&rest[..i + n + 1]);
        }
        rest = &rest[i + n + 1..];
    }
    o + rest
}

/// The ways to read a song's title and artist. Videos often have both in the title.
pub fn readings(s: &Song) -> Vec<(String, String)> {
    let mut v = vec![(clean_title(&s.title), clean_artist(&s.artist))];
    if let Some((a, t)) = s.title.split_once(" - ") {
        let (a, t) = (clean_artist(a), clean_title(t));
        if !a.is_empty() && !t.is_empty() && clean_title(&s.title).contains(" - ") {
            v.push((t, a));
        }
    }
    v
}

fn alike(a: &str, b: &str, whole: i32, part: i32) -> i32 {
    match () {
        _ if a.is_empty() || b.is_empty() => 0,
        _ if a == b => whole,
        // A part has to be whole words: "her" is not in "weather".
        _ if format!(" {a} ").contains(&format!(" {b} ")) || format!(" {b} ").contains(&format!(" {a} ")) => part,
        _ => 0,
    }
}

/// How well the title and the artist fit.
fn names(song: &Song, f: &Found) -> (i32, i32) {
    let (rt, ra) = (simple(&f.title), simple(&clean_artist(&f.artist)));
    let rc = simple(&clean_title(&f.title));
    readings(song).iter().map(|(t, a)| {
        let title = alike(&rt, &simple(&song.title), 30, 0).max(alike(&rc, &simple(t), 28, 10));
        let artist = alike(&ra, &simple(a), 25, 10).max(alike(&simple(&f.artist), &simple(&song.artist), 25, 8));
        (title, artist)
    }).max_by_key(|p| p.0 + p.1).unwrap_or_default()
}

impl Song {
    /// Whether this is without doubt the same song. The title alone does not say much:
    /// there is a song called "Home", and any page may be called that.
    pub fn is_really(&self, f: &Found) -> bool {
        let latin = |s: &str| s.chars().any(|c| c.is_ascii_alphabetic());
        let spelled = latin(&self.artist) != latin(&f.artist);
        // Its video may be longer than the song.
        let sure = score(self, f).1 || score(&Song { secs: 0., ..self.clone() }, f).1;
        sure && (names(self, f).1 > 0 || spelled)
    }
}

/// How well `f` fits, and whether it fits well enough to use without asking.
pub fn score(song: &Song, f: &Found) -> (i32, bool) {
    let off = if song.secs > 0. && f.secs > 0. { Some((song.secs - f.secs).abs()) } else { None };
    let length = match off {
        None => 0,
        Some(d) if d <= 2. => 10,
        Some(d) if d <= 5. => 5,
        Some(d) if d <= 15. => 0,
        Some(_) => -12,
    };
    let (title, artist) = names(song, f);
    let within = |secs: f64| off.is_some_and(|d| d <= secs);
    let sure = match title {
        0 => false,
        // "Love" is also in the title of their other songs.
        1..28 => artist >= 22 && within(3.),
        _ if artist > 0 => off.is_none() || within(40.),
        // An artist spelled in another alphabet: the rest has to fit exactly.
        _ => within(5.),
    };
    // Word times are worth having, but only from the very same recording.
    let words = if f.words.is_some() && within(2.) { 4 } else { 0 };
    (title + artist + length + words + if f.synced.is_some() { 15 } else { 0 }, sure)
}

/// Best first. Equal ones keep LRCLib's own order.
pub fn rank(song: &Song, mut all: Vec<Found>) -> Vec<Found> {
    all.sort_by_key(|f| -score(song, f).0);
    all
}

/// The lyrics to use without asking, if any fit well enough. Those with times win.
pub fn best(song: &Song, all: Vec<Found>) -> Option<Found> {
    let fit: Vec<Found> = rank(song, all).into_iter().filter(|f| score(song, f).1).collect();
    fit.iter().find(|f| f.synced.is_some()).or(fit.iter().find(|f| f.plain.is_some())).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, secs: f64) -> Song {
        Song { title: title.into(), artist: artist.into(), album: String::new(), secs }
    }
    fn found(id: u64, title: &str, artist: &str, secs: f64, synced: bool) -> Found {
        let l = Some("[00:01.00]x".to_string());
        Found { id, title: title.into(), artist: artist.into(), secs, synced: l.clone().filter(|_| synced), plain: l, words: None }
    }
    fn pick(s: &Song, all: &[Found]) -> Option<u64> {
        best(s, all.to_vec()).map(|f| f.id)
    }

    #[test]
    fn titles_lose_only_their_noise() {
        for (a, b) in [
            ("Halo (feat. Someone)", "Halo"),
            ("Halo [Official Video]", "Halo"),
            ("Halo (Official Music Video) [4K]", "Halo"),
            ("Halo - Remastered 2011", "Halo"),
            ("Halo - Live at Wembley", "Halo"),
            ("Halo ft. Someone", "Halo"),
            ("Someone - Halo (Official Audio) ft. Another, One More", "Someone - Halo"),
            ("Someone - Video Games", "Someone - Video Games"),
            ("Someone - Dance With Me", "Someone - Dance With Me"),
            ("Halo (Acoustic)", "Halo (Acoustic)"),
            ("Live Forever", "Live Forever"),
            ("Video Games", "Video Games"),
            ("(I Can't Get No) Satisfaction", "(I Can't Get No) Satisfaction"),
            ("[Untitled]", "[Untitled]"),
            ("Broken (bracket", "Broken (bracket"),
        ] {
            assert_eq!(clean_title(a), b, "{a}");
        }
    }

    #[test]
    fn artists_lose_their_guests() {
        for (a, b) in [
            ("The Don & Koorosh", "The Don"),
            ("A, B, C", "A"),
            ("Someone feat. Another", "Someone"),
            ("Someone - Topic", "Someone"),
            ("SomeoneVEVO", "Someone"),
            ("VEVO", "VEVO"),
            ("Daft Punk", "Daft Punk"),
        ] {
            assert_eq!(clean_artist(a), b, "{a}");
        }
    }

    #[test]
    fn spelling_differences_do_not_matter() {
        assert_eq!(simple("Don’t  Stop!"), simple("dont stop"));
        assert_eq!(simple("ساقي"), simple("ساقی"));
        assert_eq!(simple("چراغ‌ها"), simple("چراغها"));
        assert_eq!(simple("  "), "");
    }

    #[test]
    fn the_right_length_wins() {
        let s = song("Halo", "Someone", 200.);
        let all = [found(1, "Halo", "Someone", 260., true), found(2, "Halo", "Someone", 201., true), found(3, "Halo", "Someone", 200., false)];
        assert_eq!(pick(&s, &all), Some(2));
    }

    #[test]
    fn guests_and_noise_still_match() {
        let s = song("Saaghi", "The Don & Koorosh", 241.);
        assert_eq!(pick(&s, &[found(1, "Saaghi", "The Don, Koorosh", 241., true)]), Some(1));
        let s = song("Halo (feat. X) - Remastered 2011", "Someone", 200.);
        assert_eq!(pick(&s, &[found(1, "Halo", "Someone", 199., true)]), Some(1));
    }

    #[test]
    fn videos_with_everything_in_the_title() {
        let s = song("Someone - Halo (Official Audio) ft. Another", "Someone - Topic", 203.);
        assert_eq!(pick(&s, &[found(9, "Someone - Glow", "Someone", 203., true), found(1, "Halo", "Someone", 200., true)]), Some(1));
        let s = song("Someone - Halo (Official Video)", "Some Channel", 203.);
        assert_eq!(pick(&s, &[found(9, "Other", "Some Channel", 203., true), found(1, "Halo", "Someone", 200., true)]), Some(1));
    }

    #[test]
    fn wrong_songs_are_left_alone() {
        let s = song("Halo", "Someone", 200.);
        for (why, f) in [
            ("another song by them", found(1, "Glow", "Someone", 200., true)),
            ("only the length fits", found(1, "Glow", "Nobody", 200., true)),
            ("same title, other artist and length", found(1, "Halo", "Nobody", 260., true)),
            ("their name in the title", found(1, "Someone - Glow", "Someone", 212., true)),
            ("a longer title", found(1, "Halo Again", "Someone", 210., true)),
            ("part of a word", found(1, "Halogen", "Someone", 200., true)),
            ("no names at all", found(1, "", "", 200., true)),
        ] {
            assert_eq!(pick(&s, &[f]), None, "{why}");
        }
        assert_eq!(pick(&s, &[]), None);
    }

    #[test]
    fn lyrics_without_times_are_the_last_resort() {
        let s = song("Halo", "Someone", 200.);
        let (plain, timed) = (found(1, "Halo", "Someone", 200., false), found(2, "Halo (Live)", "Someone", 201., true));
        assert_eq!((pick(&s, &[plain.clone()]), pick(&s, &[plain, timed])), (Some(1), Some(2)));
    }

    #[test]
    fn a_name_in_another_alphabet_needs_the_right_length() {
        let s = song("Saaghi", "کوروش", 241.);
        assert_eq!(pick(&s, &[found(1, "Saaghi", "Koorosh", 241., true)]), Some(1));
        assert_eq!(pick(&s, &[found(1, "Saaghi", "Koorosh", 300., true)]), None);
    }
}
