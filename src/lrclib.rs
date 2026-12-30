//! Asking LRCLib for lyrics. One request at a time, and no more than needed.

use crate::{
    http::{escape, Host},
    json::Json,
    matching::{self, Found, Song},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    Offline,
    /// The server wants to be left alone for this many seconds.
    Busy(f64),
}

fn text(j: &Json, key: &str) -> Option<String> {
    j.str(key).map(str::trim).filter(|s| !s.is_empty()).map(Into::into)
}

fn found(j: &Json) -> Option<Found> {
    Some(Found {
        id: j.num("id")? as u64,
        title: text(j, "trackName").or(text(j, "name"))?,
        artist: text(j, "artistName").unwrap_or_default(),
        secs: j.num("duration").unwrap_or(0.),
        synced: text(j, "syncedLyrics"),
        plain: text(j, "plainLyrics"),
        words: text(j, "lyricsfile").filter(|t| t.contains("words:")),
    })
}

fn read(body: &str) -> Vec<Found> {
    let all = Json::parse(body).map(|j| j.list().iter().filter_map(found).collect::<Vec<_>>()).unwrap_or_default();
    all.into_iter().filter(|f| f.synced.is_some() || f.plain.is_some()).collect()
}

fn ask(host: &Host, query: &str) -> Result<Vec<Found>, Trouble> {
    let r = host.ask("GET", &format!("/api/search?{query}"), "", "").ok_or(Trouble::Offline)?;
    match r.status {
        200 => Ok(read(&r.body)),
        429 | 500..=599 => Err(Trouble::Busy(r.wait.unwrap_or(30.).clamp(5., 600.))),
        _ => Ok(vec![]),
    }
}

fn by_name((title, artist): &(String, String)) -> String {
    format!("track_name={}&artist_name={}", escape(title), escape(artist))
}

/// The requests that could find a song, the most likely one first.
fn queries(song: &Song) -> Vec<String> {
    let ways = matching::readings(song);
    let mut v: Vec<String> = ways.iter().filter(|w| !w.1.is_empty()).map(by_name).collect();
    // Finds other spellings of either name.
    v.push(format!("q={}", escape(format!("{} {}", ways[0].1, ways[0].0).trim())));
    v
}

/// False for things like the title of a web page with a video on it, which are
/// nobody else's business. Someone can still search for those by hand.
pub fn worth_asking(song: &Song) -> bool {
    !song.artist.trim().is_empty()
}

/// The right lyrics for a song, if LRCLib has them.
pub fn find(song: &Song) -> Result<Option<Found>, Trouble> {
    let host = Host::new("lrclib.net").ok_or(Trouble::Offline)?;
    let mut all: Vec<Found> = vec![];
    let mut best = None;
    for q in queries(song) {
        for f in ask(&host, &q)? {
            if all.iter().all(|a| a.id != f.id) {
                all.push(f);
            }
        }
        best = matching::best(song, all.clone());
        // Another spelling of the name may have the times.
        if best.as_ref().is_some_and(|f| f.synced.is_some()) {
            break;
        }
    }
    Ok(best)
}

/// Everything LRCLib has for some words, the best fit for `song` first.
pub fn search(words: &str, song: &Song) -> Result<Vec<Found>, Trouble> {
    let host = Host::new("lrclib.net").ok_or(Trouble::Offline)?;
    let all = ask(&host, &format!("q={}", escape(words)))?;
    // Looking for something else entirely: LRCLib knows best.
    let same = !song.title.is_empty() && matching::simple(words).contains(&matching::simple(&matching::clean_title(&song.title)));
    Ok(if same { matching::rank(song, all) } else { all })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_answers_and_skips_what_has_no_words() {
        let all = read(r#"[{"id":1,"trackName":" A ","artistName":"B","duration":200.0,"syncedLyrics":"[00:01.00]x","plainLyrics":"x"},
            {"id":2,"trackName":"A","artistName":null,"instrumental":true,"syncedLyrics":null,"plainLyrics":""},
            {"id":3,"trackName":"C","artistName":"D","plainLyrics":"y"}, 5, {}]"#);
        assert_eq!(all.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 3]);
        assert_eq!((all[0].title.as_str(), all[0].secs, all[1].secs), ("A", 200., 0.));
        assert!(read("<html>").is_empty() && read("{}").is_empty());
    }

    /// Asks the real LRCLib. `cargo test finds_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_real_songs() {
        for (title, artist, secs) in [
            ("Saaghi", "The Don & Koorosh", 241.),
            ("Bohemian Rhapsody - Remastered 2011", "Queen", 354.),
            ("Daft Punk - Get Lucky (Official Audio) ft. Pharrell Williams, Nile Rodgers", "Daft Punk - Topic", 248.),
            ("No Such Song Exists Qzx", "Nobody Qzx", 100.),
        ] {
            let s = Song { title: title.into(), artist: artist.into(), secs, ..Default::default() };
            let t = std::time::Instant::now();
            let f = find(&s);
            let lines = f.as_ref().ok().and_then(|f| f.as_ref()).map(|f| crate::lrc::synced(f.synced.as_ref().unwrap()).len());
            println!("{title}: {:?}, {lines:?} lines, {:?}", f.map(|f| f.map(|f| (f.title, f.artist, f.secs))), t.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(600));
        }
    }

    #[test]
    fn web_pages_are_not_looked_up() {
        let s = |t: &str, a: &str| Song { title: t.into(), artist: a.into(), ..Default::default() };
        assert!(!worth_asking(&s("(9+) Some Site", "")));
        assert!(worth_asking(&s("Halo", "Someone")) && !worth_asking(&s("Someone - Halo", "")));
    }

    #[test]
    fn asks_for_the_clean_names_first() {
        let s = Song { title: "Halo (Official Video)".into(), artist: "Some & One".into(), ..Default::default() };
        assert_eq!(queries(&s), ["track_name=Halo&artist_name=Some", "q=Some%20Halo"]);
        let s = Song { title: "Some - Halo".into(), ..Default::default() };
        assert_eq!(queries(&s), ["track_name=Halo&artist_name=Some", "q=Some%20-%20Halo"]);
    }
}
