//! Lyrics that were found or pasted before, one ordinary .lrc file per song.

use crate::{config, lrc::{self, Line}, matching::{simple, Song}};
use std::{io, path::PathBuf};

fn file(s: &Song) -> PathBuf {
    let key = format!("{}|{}", simple(&s.title), simple(&s.artist));
    // FNV-1a: tells apart songs whose names look the same as file names.
    let hash = key.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    let name: String = format!("{} - {}", s.artist, s.title).chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).take(80).collect();
    config::folder().join("lyrics").join(format!("{} {hash:08x}.lrc", name.trim().trim_matches('.')))
}

/// None when nothing is known. An empty list means the lyrics were removed and
/// should stay away.
pub fn load(s: &Song) -> Option<Vec<Line>> {
    Some(lrc::synced(&String::from_utf8_lossy(&std::fs::read(file(s)).ok()?)))
}

pub fn save(s: &Song, lines: &[Line]) -> io::Result<()> {
    let flat = |t: &str| t.replace([']', '\r', '\n'], " ");
    config::write(&file(s), &format!("[ti:{}]\r\n[ar:{}]\r\n{}", flat(&s.title), flat(&s.artist), lrc::write(lines)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_come_back_for_the_same_song_only() {
        let song = |t: &str, a: &str| Song { title: t.into(), artist: a.into(), ..Default::default() };
        let (a, b) = (song("What? <Yes>: \"No\"", "../A\\B"), song("ساقی", &"long ".repeat(90)));
        let lines = lrc::synced("[00:01.50]سلام\n[00:03]");
        for s in [&a, &b] {
            save(s, &lines).unwrap();
            assert_eq!(load(s), Some(lines.clone()));
            assert_eq!(file(s).parent(), Some(config::folder().join("lyrics").as_path()));
        }
        assert_eq!(load(&song("what yes no", "a b")), None, "another spelling of the file name");
        assert_eq!(load(&song("What? <Yes>: \"No\"", "someone")), None);
        save(&a, &[]).unwrap();
        assert_eq!(load(&a), Some(vec![]), "removed for good");
    }
}
