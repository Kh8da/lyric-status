//! Finds a song's cover and its page. Discord fetches the picture itself, so it
//! needs one that is on the web, and opens the page when someone clicks on it.

use crate::{
    config,
    http::{escape, Host},
    json::Json,
    matching::{self, simple, Found, Song},
};
use std::{
    path::PathBuf,
    sync::{mpsc::channel, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

/// Where a song's cover is, and the page that belongs to it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Art {
    pub cover: String,
    pub page: String,
}

/// A song in a shop.
type Offer = (Found, Art);

/// Discord takes no longer addresses.
const LONGEST: usize = 256;

/// Asks both shops at once, as neither of them has every song. The answers come in as
/// they arrive, None for a shop that could not be reached.
fn offers(song: &Song) -> impl Iterator<Item = Option<Vec<Offer>>> {
    let (title, artist) = matching::readings(song).into_iter().next().unwrap_or_default();
    let words = escape(format!("{artist} {title}").trim());
    let shops: [(&str, String, fn(&str) -> Vec<Offer>); 2] = [
        ("api.deezer.com", format!("/search?limit=15&q={words}"), deezer),
        ("itunes.apple.com", format!("/search?media=music&entity=song&limit=15&term={words}"), apple),
    ];
    let (to, from) = channel();
    for (host, path, read) in shops {
        let to = to.clone();
        std::thread::spawn(move || {
            let reply = Host::new(host).and_then(|h| h.ask("GET", &path, "", ""));
            let _ = to.send(reply.filter(|r| r.status == 200).map(|r| read(&r.body)));
        });
    }
    from.into_iter()
}

pub fn find(song: &Song) -> Option<Art> {
    let mut seen = vec![];
    // The first cover wins.
    for offers in offers(song).flatten() {
        if let Some(art) = pick(song, &offers) {
            return Some(art);
        }
        seen.extend(offers);
    }
    // Some are only there as a short clip, with the right cover all the same.
    pick(&Song { secs: 0., ..song.clone() }, &seen)
}

/// Whether a shop has this very song. None when no shop could be reached.
pub fn sold(song: &Song) -> Option<bool> {
    let mut reached = None;
    for offers in offers(song).flatten() {
        if offers.iter().any(|o| song.is_really(&o.0)) {
            return Some(true);
        }
        reached = Some(false);
    }
    reached
}

// ---- covers that were found before ----

/// Covers are looked for again after this many days, as shops move them now and then.
const FRESH: u64 = 30;
const MOST: usize = 500;

struct Kept {
    song: String,
    day: u64,
    art: Art,
}

/// Oldest first. None until the file has been read.
static KEPT: Mutex<Option<Vec<Kept>>> = Mutex::new(None);

pub fn file() -> PathBuf {
    config::folder().join("covers.txt")
}

fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400)
}

fn key(s: &Song) -> String {
    format!("{}|{}", simple(&s.title), simple(&s.artist))
}

fn read(text: &str, today: u64) -> Vec<Kept> {
    let one = |l: &str| {
        let mut p = l.split('\t');
        let (song, day, cover, page) = (p.next()?, p.next()?.parse::<u64>().ok()?, p.next()?, p.next()?);
        let good = day <= today && today - day < FRESH && cover.starts_with("https://") && cover.len() <= LONGEST && page.len() <= LONGEST;
        good.then(|| Kept { song: song.into(), day, art: Art { cover: cover.into(), page: page.into() } })
    };
    text.lines().filter_map(one).collect()
}

fn with_kept<T>(f: impl FnOnce(&mut Vec<Kept>) -> T) -> T {
    let mut held = KEPT.lock().unwrap();
    f(held.get_or_insert_with(|| read(&std::fs::read_to_string(file()).unwrap_or_default(), today())))
}

/// The cover of a song that was played before.
pub fn known(song: &Song) -> Option<Art> {
    let song = key(song);
    with_kept(|all| all.iter().find(|k| k.song == song).map(|k| k.art.clone()))
}

/// Remembers a cover for the next time. Not being able to only costs time.
pub fn keep(song: &Song, art: &Art) {
    if [&art.cover, &art.page].iter().any(|u| u.contains(char::is_control)) {
        return;
    }
    let song = key(song);
    with_kept(|all| {
        all.retain(|k| k.song != song);
        all.push(Kept { song, day: today(), art: art.clone() });
        let extra = all.len().saturating_sub(MOST);
        all.drain(..extra);
        let text: String = all.iter().map(|k| format!("{}\t{}\t{}\t{}\n", k.song, k.day, k.art.cover, k.art.page)).collect();
        let _ = config::write(&file(), &text);
    });
}

const SPOTIFY: &str = "https://open.spotify.com/";

impl Art {
    /// Whether it leads to Spotify, which is the page looked for first.
    pub fn on_spotify(&self) -> bool {
        self.page.starts_with(SPOTIFY)
    }
}

/// The song's page on Spotify. Spotify itself only answers those with an account,
/// but ListenBrainz knows many of its songs by name.
pub fn spotify(song: &Song) -> Option<String> {
    let host = Host::new("labs.api.listenbrainz.org")?;
    let mut names = vec![(song.title.clone(), song.artist.clone())];
    names.extend(matching::readings(song).into_iter().next().filter(|r| *r != names[0]));
    names.iter().find_map(|(title, artist)| {
        let path = format!("/spotify-id-from-metadata/json?artist_name={}&release_name=&track_name={}", escape(artist), escape(title));
        spotify_page(&host.ask("GET", &path, "", "")?.body)
    })
}

fn spotify_page(body: &str) -> Option<String> {
    let j = Json::parse(body)?;
    let Json::Str(id) = j.list().first()?.get("spotify_track_ids")?.list().first()? else { return None };
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| format!("{SPOTIFY}track/{id}"))
}

/// A page to send people to, or nothing if it is not where it should be.
fn page(s: &Json, key: &str, site: &str) -> String {
    s.str(key).filter(|u| u.starts_with(site) && u.len() <= LONGEST).unwrap_or_default().into()
}

fn deezer(body: &str) -> Vec<Offer> {
    let one = |s: &Json| {
        let f = Found { title: s.str("title")?.into(), artist: s.get("artist")?.str("name")?.into(), secs: s.num("duration").unwrap_or(0.), ..Default::default() };
        Some((f, Art { cover: s.get("album")?.str("cover_big")?.into(), page: page(s, "link", "https://www.deezer.com/") }))
    };
    Json::parse(body).and_then(|j| Some(j.get("data")?.list().iter().filter_map(one).collect())).unwrap_or_default()
}

fn apple(body: &str) -> Vec<Offer> {
    let one = |s: &Json| {
        let f = Found { title: s.str("trackName")?.into(), artist: s.str("artistName")?.into(), secs: s.num("trackTimeMillis").unwrap_or(0.) / 1000., ..Default::default() };
        Some((f, Art { cover: s.str("artworkUrl100")?.replace("/100x100", "/512x512"), page: page(s, "trackViewUrl", "https://music.apple.com/") }))
    };
    Json::parse(body).and_then(|j| Some(j.get("results")?.list().iter().filter_map(one).collect())).unwrap_or_default()
}

/// The song that fits best. A wrong one is worse than none.
fn pick(song: &Song, offers: &[Offer]) -> Option<Art> {
    let good = |o: &&Offer| matching::score(song, &o.0).1 && o.1.cover.starts_with("https://") && o.1.cover.len() <= LONGEST;
    offers.iter().rev().filter(good).max_by_key(|o| matching::score(song, &o.0).0).map(|o| o.1.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_cover_of_the_right_song() {
        let body = r#"{"data":[
            {"title":"Lanterns (Remix)","artist":{"name":"Nora"},"duration":240,"album":{"cover_big":"https://a.test/remix.jpg"}},
            {"title":"Lanterns","link":"https://www.deezer.com/track/1","artist":{"name":"Nora"},"duration":200,"album":{"cover_big":"https://a.test/right.jpg"}}]}"#;
        let song = |t: &str| Song { title: t.into(), artist: "Nora".into(), secs: 200., ..Default::default() };
        let art = |cover: &str, page: &str| Some(Art { cover: cover.into(), page: page.into() });
        assert_eq!(pick(&song("Lanterns"), &deezer(body)), art("https://a.test/right.jpg", "https://www.deezer.com/track/1"));
        // Only pages in the shop itself.
        assert_eq!(pick(&song("Lanterns"), &deezer(&body.replace("www.deezer.com", "deezer.test"))), art("https://a.test/right.jpg", ""));
        assert_eq!(pick(&song("Something Else"), &deezer(body)), None);
        let body = r#"{"resultCount":1,"results":[{"trackName":"Lanterns","artistName":"Nora, Vale & Finn","trackTimeMillis":200400,"trackViewUrl":"https://music.apple.com/us/album/1?i=2","artworkUrl100":"https://a.test/x/100x100bb.jpg"}]}"#;
        assert_eq!(pick(&song("Lanterns"), &apple(body)), art("https://a.test/x/512x512bb.jpg", "https://music.apple.com/us/album/1?i=2"));
        // A clip only counts once the length does not.
        let clip = apple(&body.replace("200400", "30000"));
        assert_eq!(pick(&song("Lanterns"), &clip), None);
        assert!(pick(&Song { secs: 0., ..song("Lanterns") }, &clip).is_some());
        assert!(deezer("<html>").is_empty() && apple("{}").is_empty());
    }

    #[test]
    fn covers_are_remembered() {
        let song = |t: &str| Song { title: t.into(), artist: "Nora".into(), ..Default::default() };
        let art = Art { cover: "https://a.test/c.jpg".into(), page: "https://open.spotify.com/track/1".into() };
        let _ = std::fs::remove_file(file());
        assert_eq!(known(&song("Kept")), None);
        keep(&song("Kept"), &art);
        assert_eq!(known(&song("kept")), Some(art.clone()));
        assert_eq!(known(&song("Another")), None);
        keep(&song("Bad"), &Art { cover: "https://a.test/\n".into(), ..art.clone() });
        assert_eq!(known(&song("Bad")), None);
        // As it is in the file, for the next start.
        let text = std::fs::read_to_string(file()).unwrap();
        let find = |day: u64| read(&text, day).into_iter().find(|k| k.song == "kept|nora").map(|k| k.art);
        assert_eq!((find(today()), find(today() + FRESH)), (Some(art), None));
        assert!(read("x\nkept|nora\t1\tfile://c\t\n\t\t\t", 1).is_empty());
    }

    #[test]
    fn reads_spotify_pages() {
        let body = |ids: &str| format!(r#"[{{"recording_mbid":null,"track_name":"Lanterns","spotify_track_ids":[{ids}]}}]"#);
        assert_eq!(spotify_page(&body(r#""0123456789abcdefABCDEF","x""#)).as_deref(), Some("https://open.spotify.com/track/0123456789abcdefABCDEF"));
        for bad in [body(""), body(r#""../../somewhere/else/22""#), body("7"), "[]".into(), "<html>".into()] {
            assert_eq!(spotify_page(&bad), None);
        }
    }

    /// Asks the real servers. `cargo test real_covers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_real_covers() {
        for (title, artist, secs) in [("Blinding Lights", "The Weeknd", 200.), ("Taghdir", "Shadmehr Aghili", 0.), ("Fall", "Sajad Shahi", 0.), ("پل", "گوگوش", 0.), ("Dashte Parvaneha (feat. Sogand)", "Koorosh", 244.), ("Get Lucky", "Daft Punk", 369.),
            ("Bachegia", "Wantons, Koorosh & Sami Low", 290.), ("Ghalbam (feat. Navid, Papa Matt, Rokh, Ahood, Roody & Atour)", "Rez", 352.), ("Adamaye Kiri", "Koorosh", 134.), ("teeth", "blair", 120.), ("Wave", "XE Vamp & paablow", 224.)] {
            let song = Song { title: title.into(), artist: artist.into(), secs, ..Default::default() };
            let start = std::time::Instant::now();
            let art = find(&song);
            println!("{title}: {} ms {art:?} {:?}", start.elapsed().as_millis(), spotify(&song));
        }
    }
}
