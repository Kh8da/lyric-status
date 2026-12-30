//! What is playing, from Windows' media controls. Everything here waits for
//! Windows to speak up; nothing is asked on a schedule.

use crate::{clock::Report, matching::Song, pixels::Image};
use std::{
    sync::mpsc::{channel, Receiver, Sender},
    time::Duration,
};
use windows::{
    core::Result,
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{DataReader, IRandomAccessStreamReference},
    Win32::{
        Graphics::Imaging::*,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            SystemInformation::GetSystemTimePreciseAsFileTime,
        },
    },
};

pub enum News {
    /// Another song, or more about the same one.
    Song(Song, Report),
    /// The cover, when the player offers one, in a size that suits every scale.
    Cover(Option<Image>),
    /// The same song paused, went on or jumped.
    Time(Report),
    Nothing,
}

#[derive(Clone, Copy, PartialEq)]
enum Poke {
    /// Players came or went.
    Players,
    /// A player has a new song or cover.
    Song,
    /// A player paused, went on or jumped.
    Time,
}

/// Starts listening. `tell` is called on a thread of its own.
pub fn listen(tell: impl Fn(News) + Send + 'static) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        loop {
            // Ends only when Windows' media service does. It comes back by itself.
            let _ = follow(&tell);
            tell(News::Nothing);
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// Tells `to` about everything a player does, for as long as it is kept.
struct Watched(Session, [i64; 3]);

impl Watched {
    fn new(s: Session, to: &Sender<Poke>) -> Result<Self> {
        let poke = |p: Poke| {
            let to = to.clone();
            move || {
                let _ = to.send(p);
                Ok(())
            }
        };
        let (song, state, time) = (poke(Poke::Song), poke(Poke::Time), poke(Poke::Time));
        let tokens = [
            s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| song()))?,
            s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| state()))?,
            s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| time()))?,
        ];
        Ok(Self(s, tokens))
    }
    fn status(&self) -> Status {
        self.0.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).unwrap_or(Status::Closed)
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.0.RemoveMediaPropertiesChanged(self.1[0]);
        let _ = self.0.RemovePlaybackInfoChanged(self.1[1]);
        let _ = self.0.RemoveTimelinePropertiesChanged(self.1[2]);
    }
}

/// The player to follow: the one Windows shows, unless only another one plays.
fn choose(manager: &Manager, all: &[Watched]) -> Option<usize> {
    let id = |s: &Session| s.SourceAppUserModelId().unwrap_or_default();
    let current = manager.GetCurrentSession().ok().map(|s| id(&s));
    let shown = all.iter().position(|w| Some(id(&w.0)) == current);
    if shown.is_some_and(|i| all[i].status() == Status::Playing) {
        return shown;
    }
    all.iter().position(|w| w.status() == Status::Playing).or(shown)
}

fn follow(tell: &impl Fn(News)) -> Result<()> {
    let (to, from) = channel();
    let manager = Manager::RequestAsync()?.join()?;
    let poke = |to: Sender<Poke>| move || {
        let _ = to.send(Poke::Players);
        Ok(())
    };
    let (current, players) = (poke(to.clone()), poke(to.clone()));
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| current()))?;
    manager.SessionsChanged(&TypedEventHandler::new(move |_, _| players()))?;

    let mut all = vec![];
    let mut last: Option<(Song, String, u64)> = None;
    let mut pokes = vec![Poke::Players];
    loop {
        if pokes.contains(&Poke::Players) {
            all = manager.GetSessions()?.into_iter().filter_map(|s| Watched::new(s, &to).ok()).collect::<Vec<_>>();
        }
        let fresh = pokes.iter().any(|p| *p != Poke::Time);
        let on = choose(&manager, &all).map(|i| &all[i]);
        match on.map(|w| (w, w.status())) {
            // Between two songs. More is sure to follow.
            Some((_, Status::Changing | Status::Opened)) => {}
            Some((w, status @ (Status::Playing | Status::Paused))) => {
                let app = w.0.SourceAppUserModelId().unwrap_or_default().to_string();
                let other = last.as_ref().is_none_or(|l| l.1 != app);
                if fresh || other {
                    tell_song(w, status, app, &mut last, tell);
                } else if let Some((song, ..)) = &last {
                    let (r, secs) = report(w, status);
                    // Some players only learn the length after the song has begun.
                    if secs > 0. && (secs - song.secs).abs() > 1. {
                        tell_song(w, status, app, &mut last, tell);
                    } else {
                        tell(News::Time(r));
                    }
                }
            }
            _ => {
                if last.take().is_some() {
                    tell(News::Nothing);
                }
            }
        }
        pokes = next(&from);
    }
}

/// Waits for a change, then takes everything that arrives with it.
fn next(from: &Receiver<Poke>) -> Vec<Poke> {
    let mut v: Vec<Poke> = from.recv().into_iter().collect();
    while let Ok(p) = from.recv_timeout(Duration::from_millis(25)) {
        v.push(p);
        if v.len() > 40 {
            break;
        }
    }
    v
}

/// Apple Music gives "Artist — Album" as the artist.
fn names(artist: &str, album: String) -> (String, String) {
    match artist.split_once(" — ") {
        Some((a, b)) if !a.trim().is_empty() => (a.trim().into(), if album.is_empty() { b.trim().into() } else { album }),
        _ => (artist.into(), album),
    }
}

fn tell_song(w: &Watched, status: Status, app: String, last: &mut Option<(Song, String, u64)>, tell: &impl Fn(News)) {
    let Ok(p) = w.0.TryGetMediaPropertiesAsync().and_then(|p| p.join()) else { return };
    let text = |s: Result<windows::core::HSTRING>| s.unwrap_or_default().to_string().trim().to_string();
    let (r, secs) = report(w, status);
    let mut artist = text(p.Artist());
    if artist.is_empty() {
        artist = text(p.AlbumArtist());
    }
    let (artist, album) = names(&artist, text(p.AlbumTitle()));
    let song = Song { title: text(p.Title()), artist, album, secs };
    if song.title.is_empty() {
        if last.take().is_some() {
            tell(News::Nothing);
        }
        return;
    }
    let cover = p.Thumbnail().and_then(|t| picture(&t)).ok().filter(|b| !b.is_empty());
    let mark = cover.as_ref().map_or(0, |b| b.iter().fold(b.len() as u64, |h, x| (h ^ *x as u64).wrapping_mul(0x100_0000_01B3)));
    let old = last.as_ref();
    if old.is_some_and(|l| l.0 == song && l.1 == app) {
        tell(News::Time(r));
    } else {
        tell(News::Song(song.clone(), r));
    }
    if old.is_none_or(|l| l.2 != mark) {
        tell(News::Cover(cover.and_then(|b| decode(&b).ok())));
    }
    *last = Some((song, app, mark));
}

fn picture(t: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let s = t.OpenReadAsync()?.join()?;
    let n = s.Size()?.min(6 << 20) as u32;
    let r = DataReader::CreateDataReader(&s)?;
    let n = r.LoadAsync(n)?.join()?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b)?;
    Ok(b)
}

/// Side of a cover, enough for the largest scale it is shown at.
const COVER: i32 = 176;

/// Reads a JPEG, PNG or whatever else Windows knows.
fn decode(file: &[u8]) -> Result<Image> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(file)?;
        let frame = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        // Made smaller while it is read, so huge covers never take much memory.
        let k = (w.min(h) as f32 / (COVER * 2) as f32).max(1.);
        let (w, h) = (((w as f32 / k) as u32).max(1), ((h as f32 / k) as u32).max(1));
        let small = f.CreateBitmapScaler()?;
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0., WICBitmapPaletteTypeCustom)?;
        let mut b = vec![0u8; (w * h * 4) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut b)?;
        let px = b.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
        Ok(Image { w: w as i32, h: h as i32, px }.fitted(COVER, COVER))
    }
}

/// The position now, and the length in seconds.
fn report(w: &Watched, status: Status) -> (Report, f64) {
    const TICKS: f64 = 10_000.;
    let playing = status == Status::Playing;
    let rate = w.0.GetPlaybackInfo().and_then(|p| p.PlaybackRate()).and_then(|r| r.Value()).unwrap_or(1.);
    let Ok(t) = w.0.GetTimelineProperties() else {
        return (Report { playing, rate, ..Default::default() }, 0.);
    };
    let span = |v: Result<windows::Foundation::TimeSpan>| v.map_or(0, |v| v.Duration);
    let (start, at, end) = (span(t.StartTime()), span(t.Position()), span(t.EndTime()));
    let written = t.LastUpdatedTime().map_or(0, |v| v.UniversalTime);
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
    let r = Report { at: (at - start) as f64 / TICKS, age: (now - written) as f64 / TICKS, playing, rate, stamp: written.wrapping_mul(31) ^ at };
    (r, (end - start) as f64 / TICKS / 1000.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_album_is_not_part_of_the_artist() {
        let n = |a: &str, b: &str| names(a, b.into());
        assert_eq!(n("Nora Vale — Harbour Lights", ""), ("Nora Vale".into(), "Harbour Lights".into()));
        assert_eq!(n("Nora Vale — Harbour Lights", "Harbour"), ("Nora Vale".into(), "Harbour".into()));
        assert_eq!(n("Nora-Vale", ""), ("Nora-Vale".into(), "".into()));
    }

    /// Prints what the players on this PC say for a while.
    /// `cargo test hears -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn hears_the_players() {
        listen(|n| match n {
            News::Song(s, r) => println!("song {s:?} {r:?}"),
            News::Cover(c) => println!("cover {:?}", c.map(|c| (c.w, c.h))),
            News::Time(r) => println!("time {r:?}"),
            News::Nothing => println!("nothing"),
        });
        std::thread::sleep(Duration::from_secs(8));
    }
}
