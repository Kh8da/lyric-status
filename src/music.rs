//! Telling music from everything else that makes a sound. A web page can call itself
//! anything, so what it plays only counts once it turns out to be a real song.

use crate::{art, lrclib, matching::Song, store};
use std::{
    sync::{atomic::{AtomicU32, Ordering::SeqCst}, Arc, Mutex},
    time::Duration,
};

/// What an app is for, going by the name Windows has for it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Nothing but music.
    Player,
    /// Plays files, which may be films as well.
    Files,
    /// Browsers, games and all the rest.
    Other,
}

const PLAYERS: &[&str] = &[
    "applemusic", "itunes", "spotify", "tidal", "wimpmusic", "deezer", "amazonmusic", "amazon music", "qobuz", "napster", "youtube-music", "youtubemusic", "ytmdesktop",
    "foobar2000", "musicbee", "winamp", "aimp", "mediamonkey", "plexamp", "cider", "strawberry", "clementine", "dopamine", "feishin", "audacious", "soundcloud",
];
const FILES: &[&str] = &["zunemusic", "vlc", "wmplayer", "mediaplayer", "potplayer", "mpc-hc", "mpc-be", "mpv", "kmplayer", "smplayer"];

pub fn kind(app: &str) -> Kind {
    let app = app.to_lowercase();
    // "Chrome.UserData.Spotify" would still be a browser.
    let browser = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "chromium"].iter().any(|b| app.starts_with(b));
    match () {
        _ if browser => Kind::Other,
        _ if PLAYERS.iter().any(|p| app.contains(p)) => Kind::Player,
        _ if FILES.iter().any(|p| app.contains(p)) => Kind::Files,
        _ => Kind::Other,
    }
}

/// Shorter than any song: a message, a clip, a sound effect.
const SHORT: f64 = 30.;

/// Whether a song like this exists. None when nobody could be asked.
fn exists(song: &Song) -> Option<bool> {
    match art::sold(song) {
        Some(true) => Some(true),
        no => match lrclib::find(song) {
            Ok(Some(f)) if song.is_really(&f) => Some(true),
            Ok(_) => no,
            Err(_) => None,
        },
    }
}

struct Seen {
    song: Song,
    /// None while someone is being asked.
    music: Option<bool>,
}

/// Remembers what turned out to be music.
#[derive(Default)]
pub struct Judge(Arc<Mutex<Vec<Seen>>>);

/// Only the newest question is worth asking.
static ASKED: AtomicU32 = AtomicU32::new(0);

impl Judge {
    /// Whether this is known to be music. If it is not known yet, it finds out and then
    /// calls `done`.
    pub fn is_music(&self, song: &Song, done: impl FnOnce() + Send + 'static) -> bool {
        // Pages without an artist are nobody else's business.
        if !lrclib::worth_asking(song) || (song.secs > 0. && song.secs < SHORT) {
            return false;
        }
        let mut seen = self.0.lock().unwrap();
        let named = |s: &&Seen| (&s.song.title, &s.song.artist) == (&song.title, &song.artist);
        if seen.iter().filter(named).any(|s| s.music == Some(true)) {
            return true;
        }
        if let Some(s) = seen.iter().filter(named).find(|s| (s.song.secs - song.secs).abs() < 2.) {
            return s.music == Some(true);
        }
        let known = store::load(song).is_some() || art::known(song).is_some();
        seen.push(Seen { song: song.clone(), music: known.then_some(true) });
        let extra = seen.len().saturating_sub(200);
        seen.drain(..extra);
        if known {
            return true;
        }
        let (all, song, turn) = (self.0.clone(), song.clone(), ASKED.fetch_add(1, SeqCst) + 1);
        std::thread::spawn(move || {
            // Not for what is only scrolled past.
            std::thread::sleep(Duration::from_millis(400));
            let music = if ASKED.load(SeqCst) == turn { exists(&song) } else { None };
            let mut seen = all.lock().unwrap();
            let Some(i) = seen.iter().position(|s| s.song == song && s.music.is_none()) else { return };
            match music {
                Some(_) => seen[i].music = music,
                // Asked again when there is a reason to.
                None => drop(seen.remove(i)),
            }
            drop(seen);
            if music.is_some() {
                done();
            }
        });
        false
    }
}

/// One of the apps that play something.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub music: bool,
    /// Made for music, so it goes before a web page.
    pub player: bool,
    pub playing: bool,
}

/// The one to follow: what plays goes before what is paused, players before pages, and
/// then the one that Windows shows.
pub fn choose(all: &[Source], shown: Option<usize>) -> Option<usize> {
    (0..all.len()).filter(|i| all[*i].music).max_by_key(|i| (all[*i].playing, all[*i].player, shown == Some(*i), std::cmp::Reverse(*i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_players_from_browsers() {
        for a in ["AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "com.squirrel.TIDAL.TIDAL", "foobar2000.exe"] {
            assert_eq!(kind(a), Kind::Player, "{a}");
        }
        for a in ["Chrome", "Chrome.UserData.Profile1", "MSEdge", "308046B0AF4A39CB", "Brave", "Discord.exe", "Chrome._crx_spotify", "SNAP.exe"] {
            assert_eq!(kind(a), Kind::Other, "{a}");
        }
        assert_eq!(kind("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), Kind::Files);
    }

    #[test]
    fn players_go_before_pages() {
        let s = |music, player, playing| Source { music, player, playing };
        assert_eq!(choose(&[s(false, false, true), s(true, true, false)], Some(0)), Some(1), "a random site is not there at all");
        assert_eq!(choose(&[s(true, false, true), s(true, true, true)], Some(0)), Some(1));
        assert_eq!(choose(&[s(true, false, true), s(true, true, false)], Some(1)), Some(0), "music on a page is music");
        assert_eq!(choose(&[s(true, true, true), s(true, true, true)], Some(1)), Some(1));
        assert_eq!(choose(&[s(true, true, false), s(true, true, false)], None), Some(0));
        assert_eq!(choose(&[s(false, false, true)], Some(0)), None);
    }

    #[test]
    fn pages_without_an_artist_and_short_sounds_are_not_asked_about() {
        let j = Judge::default();
        let s = |artist: &str, secs| Song { title: "Ding".into(), artist: artist.into(), secs, ..Default::default() };
        assert!(!j.is_music(&s("", 200.), || panic!()) && !j.is_music(&s("Someone", 4.), || panic!()));
        assert!(j.0.lock().unwrap().is_empty());
    }

    /// Asks the real servers. `cargo test tells_music -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tells_music_from_noise() {
        let mut wrong = 0;
        for (title, artist, secs, music) in [
            ("The Weeknd - Blinding Lights (Official Video)", "TheWeekndVEVO", 263., true), ("Get Lucky", "Daft Punk - Topic", 369., true),
            ("teeth", "blair", 120., true), ("Adamaye Kiri", "Koorosh", 134., true), ("Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)", "Rick Astley", 213., true),
            ("I Built a Secret Room in My House", "Some Builder", 900., false), ("Home", "Facebook", 45., false), ("Breaking News Live", "News Channel", 0., false),
            ("How to Fix a Leaking Tap", "DIY Dave", 480., false), ("Reels", "Instagram", 31., false), ("Marvel Snap - Best Decks", "Card Gamer", 1200., false), ("Hello", "Customer Support", 60., false),
        ] {
            let start = std::time::Instant::now();
            let got = exists(&Song { title: title.into(), artist: artist.into(), secs, ..Default::default() });
            println!("{} {got:?} in {} ms: {title}", if got == Some(music) { "ok   " } else { "WRONG" }, start.elapsed().as_millis());
            wrong += (got != Some(music)) as u32;
        }
        assert_eq!(wrong, 0);
    }
}
