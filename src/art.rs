//! Finds the address of a song's cover. Discord fetches the picture itself, so
//! it needs one that is on the web.

use crate::{
    http::{escape, Host},
    json::Json,
    matching::{self, Found, Song},
};

pub fn find(song: &Song) -> Option<String> {
    let (title, artist) = matching::readings(song).into_iter().next()?;
    let path = format!("/search?limit=15&q={}", escape(format!("{artist} {title}").trim()));
    let r = Host::new("api.deezer.com")?.ask("GET", &path, "", "")?;
    pick(song, &r.body)
}

fn pick(song: &Song, body: &str) -> Option<String> {
    let j = Json::parse(body)?;
    let all = j.get("data")?.list();
    let songs = all.iter().zip(0..).filter_map(|(s, id)| Some(Found {
        id,
        title: s.str("title")?.into(),
        artist: s.get("artist")?.str("name")?.into(),
        secs: s.num("duration").unwrap_or(0.),
        ..Default::default()
    })).collect();
    // A wrong cover is worse than none.
    let f = matching::rank(song, songs).into_iter().find(|f| matching::score(song, f).1)?;
    let url = all[f.id as usize].get("album")?.str("cover_big")?;
    // Longer addresses are more than Discord takes.
    (url.starts_with("https://") && url.len() <= 256).then(|| url.into())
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
        assert_eq!(pick(&song("Lanterns"), body).as_deref(), Some("https://a.test/right.jpg"));
        assert_eq!(pick(&song("Something Else"), body), None);
        assert_eq!(pick(&song("Lanterns"), "<html>"), None);
    }

    /// Asks the real server. `cargo test real_covers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn finds_real_covers() {
        for (title, artist, secs) in [("Blinding Lights", "The Weeknd", 200.), ("Taghdir", "Shadmehr Aghili", 0.), ("Fall", "Sajad Shahi", 0.), ("پل", "گوگوش", 0.), ("Dashte Parvaneha (feat. Sogand)", "Koorosh", 244.), ("Get Lucky", "Daft Punk", 369.)] {
            println!("{title}: {:?}", find(&Song { title: title.into(), artist: artist.into(), secs, ..Default::default() }));
        }
    }
}
