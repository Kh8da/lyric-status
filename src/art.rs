//! Finds a song's cover and its page. Discord fetches the picture itself, so it
//! needs one that is on the web, and opens the page when someone clicks on it.

use crate::{
    http::{escape, Host},
    json::Json,
    matching::{self, Found, Song},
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

pub fn find(song: &Song) -> Option<Art> {
    let (title, artist) = matching::readings(song).into_iter().next()?;
    let words = escape(format!("{artist} {title}").trim());
    let ask = |host: &str, path: String| Host::new(host)?.ask("GET", &path, "", "");
    // Neither of them has every song.
    let shops: [&dyn Fn() -> Option<Vec<Offer>>; 2] = [
        &|| Some(deezer(&ask("api.deezer.com", format!("/search?limit=15&q={words}"))?.body)),
        &|| Some(apple(&ask("itunes.apple.com", format!("/search?media=music&entity=song&limit=15&term={words}"))?.body)),
    ];
    let mut seen = vec![];
    for shop in shops {
        let offers = shop().unwrap_or_default();
        if let Some(art) = pick(song, &offers) {
            return Some(art);
        }
        seen.extend(offers);
    }
    // Some are only there as a short clip, with the right cover all the same.
    pick(&Song { secs: 0., ..song.clone() }, &seen)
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
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| format!("https://open.spotify.com/track/{id}"))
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
            println!("{title}: {:?} {:?}", find(&song), spotify(&song));
        }
    }
}
