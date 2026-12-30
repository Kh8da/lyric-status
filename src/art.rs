//! Finds the address of a song's cover. Discord fetches the picture itself, so
//! it needs one that is on the web.

use crate::{
    http::{escape, Host},
    json::Json,
    matching::{self, Found, Song},
};

/// A song in a shop, and the address of its cover.
type Offer = (Found, String);

pub fn find(song: &Song) -> Option<String> {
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
        if let Some(url) = pick(song, &offers) {
            return Some(url);
        }
        seen.extend(offers);
    }
    // Some are only there as a short clip, with the right cover all the same.
    pick(&Song { secs: 0., ..song.clone() }, &seen)
}

fn deezer(body: &str) -> Vec<Offer> {
    let one = |s: &Json| {
        let f = Found { title: s.str("title")?.into(), artist: s.get("artist")?.str("name")?.into(), secs: s.num("duration").unwrap_or(0.), ..Default::default() };
        Some((f, s.get("album")?.str("cover_big")?.into()))
    };
    Json::parse(body).and_then(|j| Some(j.get("data")?.list().iter().filter_map(one).collect())).unwrap_or_default()
}

fn apple(body: &str) -> Vec<Offer> {
    let one = |s: &Json| {
        let f = Found { title: s.str("trackName")?.into(), artist: s.str("artistName")?.into(), secs: s.num("trackTimeMillis").unwrap_or(0.) / 1000., ..Default::default() };
        Some((f, s.str("artworkUrl100")?.replace("/100x100", "/512x512")))
    };
    Json::parse(body).and_then(|j| Some(j.get("results")?.list().iter().filter_map(one).collect())).unwrap_or_default()
}

/// The cover of the song that fits best. A wrong one is worse than none.
fn pick(song: &Song, offers: &[Offer]) -> Option<String> {
    // Longer addresses are more than Discord takes.
    let good = |o: &&Offer| matching::score(song, &o.0).1 && o.1.starts_with("https://") && o.1.len() <= 256;
    offers.iter().rev().filter(good).max_by_key(|o| matching::score(song, &o.0).0).map(|o| o.1.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_cover_of_the_right_song() {
        let body = r#"{"data":[
            {"title":"Lanterns (Remix)","artist":{"name":"Nora"},"duration":240,"album":{"cover_big":"https://a.test/remix.jpg"}},
            {"title":"Lanterns","artist":{"name":"Nora"},"duration":200,"album":{"cover_big":"https://a.test/right.jpg"}}]}"#;
        let song = |t: &str| Song { title: t.into(), artist: "Nora".into(), secs: 200., ..Default::default() };
        assert_eq!(pick(&song("Lanterns"), &deezer(body)).as_deref(), Some("https://a.test/right.jpg"));
        assert_eq!(pick(&song("Something Else"), &deezer(body)), None);
        let body = r#"{"resultCount":1,"results":[{"trackName":"Lanterns","artistName":"Nora, Vale & Finn","trackTimeMillis":200400,"artworkUrl100":"https://a.test/x/100x100bb.jpg"}]}"#;
        assert_eq!(pick(&song("Lanterns"), &apple(body)).as_deref(), Some("https://a.test/x/512x512bb.jpg"));
        // A clip only counts once the length does not.
        let clip = apple(&body.replace("200400", "30000"));
        assert_eq!(pick(&song("Lanterns"), &clip), None);
        assert!(pick(&Song { secs: 0., ..song("Lanterns") }, &clip).is_some());
        assert!(deezer("<html>").is_empty() && apple("{}").is_empty());
    }

    /// Asks the real server. `cargo test real_covers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_real_covers() {
        for (title, artist, secs) in [("Blinding Lights", "The Weeknd", 200.), ("Taghdir", "Shadmehr Aghili", 0.), ("Fall", "Sajad Shahi", 0.), ("پل", "گوگوش", 0.), ("Dashte Parvaneha (feat. Sogand)", "Koorosh", 244.), ("Get Lucky", "Daft Punk", 369.),
            ("Bachegia", "Wantons, Koorosh & Sami Low", 290.), ("Ghalbam (feat. Navid, Papa Matt, Rokh, Ahood, Roody & Atour)", "Rez", 352.), ("Adamaye Kiri", "Koorosh", 134.)] {
            println!("{title}: {:?}", find(&Song { title: title.into(), artist: artist.into(), secs, ..Default::default() }));
        }
    }
}
