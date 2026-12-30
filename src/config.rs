//! Settings, kept as `key=value` lines in `%APPDATA%\LyricStatus\settings.ini`.

use std::{io, path::PathBuf, sync::Mutex};

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    /// Show lyrics on Discord at all.
    pub on: bool,
    /// Use the custom status, which needs a token, instead of an activity.
    pub status: bool,
    pub clear_on_pause: bool,
    /// Put the song's title in front of every line.
    pub title: bool,
    /// Show songs without lyrics too.
    pub always: bool,
    /// Light up the words one by one, exactly or by a good guess.
    pub words: bool,
    /// Let the cover colour the window.
    pub tint: bool,
    /// The token, encrypted. Empty without one.
    pub token: String,
    /// The custom status that was there before the lyrics, as JSON, while they
    /// are showing. Still here after a crash, so it can be put back.
    pub before: String,
    /// Where the window was.
    pub place: Option<(i32, i32)>,
}

impl Default for Config {
    fn default() -> Self {
        Self { on: true, status: false, clear_on_pause: true, title: false, always: false, words: false, tint: true, token: String::new(), before: String::new(), place: None }
    }
}

impl Config {
    /// Anything missing or damaged keeps its default.
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for (k, v) in text.lines().filter_map(|l| l.trim_start_matches('\u{feff}').split_once('=')) {
            let (k, v) = (k.trim(), v.trim());
            let flag = |o: &mut bool| match v {
                "1" => *o = true,
                "0" => *o = false,
                _ => {}
            };
            match k {
                "on" => flag(&mut c.on),
                "status" => flag(&mut c.status),
                "clear_on_pause" => flag(&mut c.clear_on_pause),
                "title" => flag(&mut c.title),
                "always" => flag(&mut c.always),
                "words" => flag(&mut c.words),
                "tint" => flag(&mut c.tint),
                "token" => c.token = v.into(),
                "before" => c.before = v.into(),
                "place" => c.place = v.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
                _ => {}
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut s = format!(
            "on={}\r\nstatus={}\r\nclear_on_pause={}\r\ntitle={}\r\nalways={}\r\nwords={}\r\ntint={}\r\ntoken={}\r\nbefore={}\r\n",
            self.on as u8, self.status as u8, self.clear_on_pause as u8, self.title as u8, self.always as u8, self.words as u8, self.tint as u8, self.token, self.before
        );
        if let Some((x, y)) = self.place {
            s += &format!("place={x},{y}\r\n");
        }
        s
    }
}

static CURRENT: Mutex<Option<Config>> = Mutex::new(None);

/// The folder for settings and lyrics.
pub fn folder() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("LyricStatus test");
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("LyricStatus")
}

fn read() -> Config {
    Config::parse(&String::from_utf8_lossy(&std::fs::read(folder().join("settings.ini")).unwrap_or_default()))
}

pub fn get() -> Config {
    CURRENT.lock().unwrap().get_or_insert_with(read).clone()
}

/// Writes a file whole or not at all.
pub fn write(to: &std::path::Path, text: &str) -> io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = to.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, to)
}

/// Changes the settings and saves them.
pub fn update(f: impl FnOnce(&mut Config)) -> io::Result<()> {
    let mut held = CURRENT.lock().unwrap();
    let c = held.get_or_insert_with(read);
    let old = c.clone();
    f(c);
    if *c == old { Ok(()) } else { write(&folder().join("settings.ini"), &c.text()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let c = Config { on: false, status: true, clear_on_pause: false, title: true, always: true, words: true, tint: false, token: "00ff".into(), before: r#"{"text":"a = b"}"#.into(), place: Some((-900, 40)) };
        assert_eq!(Config::parse(&c.text()), c);
        assert_eq!(Config::parse(&Config::default().text()), Config::default());
    }

    #[test]
    fn damaged_settings_fall_back_to_defaults() {
        for t in ["", "\0\0\0", "on", "on=maybe\nplace=1\nplace=a,b", "=\n==\n"] {
            assert_eq!(Config::parse(t), Config::default(), "{t:?}");
        }
    }
}
