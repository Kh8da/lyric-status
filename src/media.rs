//! What is playing, from Windows' media controls. Everything here waits for
//! Windows to speak up; nothing is asked on a schedule.

use crate::{apple::{self, Ask, Place, Side}, clock::Report, matching::Song, music::{self, Judge, Kind, Source}, pixels::Image, sound::Sound};
use std::{
    sync::{mpsc::{channel, Receiver, Sender}, Mutex},
    time::Duration,
};
use windows::{
    core::Result,
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Media::MediaPlaybackType,
    Media::MediaPlaybackAutoRepeatMode as Mode,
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
    /// Where a jump has really led to, in milliseconds.
    Landed(f64),
    /// What the player lets others do.
    Can(Can),
    /// How loud the player is, if it can be told.
    Loud(Option<f32>),
    Nothing,
}

/// Which of its buttons a player offers.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Can {
    pub toggle: bool,
    pub next: bool,
    pub back: bool,
    pub seek: bool,
    /// Whether it shuffles. None when others cannot change that.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    /// What pressing the button leads to.
    pub fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// Something the player should do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Toggle,
    Next,
    Back,
    /// Go to this many milliseconds into the song.
    Seek(f64),
    /// The same, but nothing from before that should be heard.
    Start(f64),
    Shuffle(bool),
    Repeat(Repeat),
    /// From 0 to 1.
    Loud(f32),
    /// See how loud it is now.
    Listen,
}

/// Where orders go while there is someone to follow them.
static ORDERS: Mutex<Option<Sender<Poke>>> = Mutex::new(None);

pub fn order(o: Order) {
    if let Some(to) = &*ORDERS.lock().unwrap() {
        let _ = to.send(Poke::Do(o));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Poke {
    Do(Order),
    /// Players came or went.
    Players,
    /// A player has a new song or cover.
    Song,
    /// A player paused, went on or jumped.
    Time,
    /// How the buttons in Apple Music's own window stand.
    Side(Side),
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
    fn can(&self) -> Can {
        let Ok(p) = self.0.GetPlaybackInfo() else { return Can::default() };
        let Ok(c) = p.Controls() else { return Can::default() };
        let on = |r: Result<bool>| r.unwrap_or(false);
        Can {
            toggle: on(c.IsPlayPauseToggleEnabled()) || on(c.IsPauseEnabled()) || on(c.IsPlayEnabled()),
            next: on(c.IsNextEnabled()), back: on(c.IsPreviousEnabled()), seek: on(c.IsPlaybackPositionEnabled()),
            // Some offer these without saying how they stand, which means off.
            shuffle: on(c.IsShuffleEnabled()).then(|| on(p.IsShuffleActive().and_then(|v| v.Value()))),
            repeat: on(c.IsRepeatEnabled()).then(|| match p.AutoRepeatMode().and_then(|v| v.Value()) {
                Ok(Mode::Track) => Repeat::One,
                Ok(Mode::List) => Repeat::All,
                _ => Repeat::Off,
            }),
        }
    }
    /// False when the player would not do it.
    fn obey(&self, o: Order) -> bool {
        let s = &self.0;
        let r = match o {
            Order::Toggle => match s.TryTogglePlayPauseAsync().and_then(|r| r.join()) {
                Ok(true) => return true,
                // Some only know one or the other.
                _ if self.status() == Status::Playing => s.TryPauseAsync(),
                _ => s.TryPlayAsync(),
            },
            Order::Next => s.TrySkipNextAsync(),
            Order::Back => s.TrySkipPreviousAsync(),
            Order::Seek(ms) | Order::Start(ms) => {
                let start = s.GetTimelineProperties().and_then(|t| t.StartTime()).map_or(0, |t| t.Duration);
                s.TryChangePlaybackPositionAsync(start + (ms * TICKS) as i64)
            }
            Order::Shuffle(on) => return s.TryChangeShuffleActiveAsync(on).and_then(|r| r.join()).unwrap_or(false),
            Order::Repeat(r) => {
                let mode = match r {
                    Repeat::Off => Mode::None,
                    Repeat::All => Mode::List,
                    Repeat::One => Mode::Track,
                };
                return s.TryChangeAutoRepeatModeAsync(mode).and_then(|r| r.join()).unwrap_or(false);
            }
            Order::Loud(_) | Order::Listen => return true,
        };
        r.and_then(|r| r.join()).unwrap_or(false)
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

impl Watched {
    fn app(&self) -> String {
        self.0.SourceAppUserModelId().unwrap_or_default().to_string()
    }
    /// What it plays, as far as it can be told without the cover.
    fn song(&self) -> Option<Song> {
        let p = self.0.TryGetMediaPropertiesAsync().and_then(|p| p.join()).ok()?;
        let song = described(&p, report(self, Status::Playing).1);
        (!song.title.is_empty()).then_some(song)
    }
    fn source(&self, judge: &Judge, to: &Sender<Poke>) -> Source {
        let kind = music::kind(&self.app());
        let film = || self.0.GetPlaybackInfo().and_then(|p| p.PlaybackType()).and_then(|t| t.Value()).is_ok_and(|t| t != MediaPlaybackType::Music);
        let player = kind == Kind::Player || kind == Kind::Files && !film();
        let to = to.clone();
        let proven = || self.song().is_some_and(|s| judge.is_music(&s, move || {
            let _ = to.send(Poke::Song);
        }));
        Source { music: player || proven(), player, playing: self.status() == Status::Playing }
    }
}

/// The player to follow, if any of them plays music.
fn choose(manager: &Manager, all: &[Watched], judge: &Judge, to: &Sender<Poke>) -> Option<usize> {
    let current = manager.GetCurrentSession().ok().map(|s| s.SourceAppUserModelId().unwrap_or_default().to_string());
    let shown = all.iter().position(|w| Some(w.app()) == current);
    music::choose(&all.iter().map(|w| w.source(judge, to)).collect::<Vec<_>>(), shown)
}

/// The title, artist and album.
fn described(p: &Properties, secs: f64) -> Song {
    let text = |s: Result<windows::core::HSTRING>| s.unwrap_or_default().to_string().trim().to_string();
    let mut artist = text(p.Artist());
    if artist.is_empty() {
        artist = text(p.AlbumArtist());
    }
    let (artist, album) = names(&artist, text(p.AlbumTitle()));
    Song { title: text(p.Title()), artist, album, secs }
}

fn follow(tell: &impl Fn(News)) -> Result<()> {
    let (to, from) = channel();
    *ORDERS.lock().unwrap() = Some(to.clone());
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
    let judge = Judge::default();
    let mut pokes = vec![Poke::Players];
    let (mut can, mut sound) = (Can::default(), Sound::default());
    // Apple Music only lets these be used in its window.
    let (mut hand, mut side): (Option<Sender<Ask>>, _) = (None, Side::default());
    loop {
        if pokes.contains(&Poke::Players) {
            all = manager.GetSessions()?.into_iter().filter_map(|s| Watched::new(s, &to).ok()).collect::<Vec<_>>();
        }
        let fresh = pokes.iter().any(|p| matches!(p, Poke::Players | Poke::Song));
        let on = choose(&manager, &all, &judge, &to).map(|i| &all[i]);
        let apple = on.map(|w| w.0.SourceAppUserModelId().unwrap_or_default().to_string()).filter(|a| apple::is_it(a));
        for p in &pokes {
            match (p, on) {
                (Poke::Do(Order::Loud(v)), _) => sound.set(*v),
                (Poke::Do(Order::Listen), Some(w)) => {
                    sound = Sound::of(&w.0.SourceAppUserModelId().unwrap_or_default().to_string());
                    if crate::sound::hushed() {
                        // Only quiet for a jump, which is not how loud it is.
                        let to = to.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(1500));
                            let _ = to.send(Poke::Do(Order::Listen));
                        });
                    } else {
                        tell(News::Loud(sound.level()));
                    }
                    if let Some(app) = &apple {
                        let to = to.clone();
                        let start = || apple::start(app.clone(), move |s| {
                            let _ = to.send(Poke::Side(s));
                        });
                        let _ = hand.get_or_insert_with(start).send(Ask::Look);
                    }
                }
                (Poke::Side(s), _) => {
                    side = Side { landed: None, ..*s };
                    if let Some(ms) = s.landed {
                        tell(News::Landed(ms));
                    }
                }
                (Poke::Do(o @ (Order::Shuffle(_) | Order::Repeat(_))), Some(w)) => {
                    // The window already shows it as done. Not every player does what
                    // it agrees to, so a moment later it is asked how things stand.
                    match *o {
                        Order::Shuffle(v) => can.shuffle = Some(v),
                        Order::Repeat(v) => can.repeat = Some(v),
                        _ => {}
                    }
                    let own = w.can();
                    let ask = match *o {
                        Order::Shuffle(v) if own.shuffle.is_none() => Some(Ask::Shuffle(v)),
                        Order::Repeat(v) if own.repeat.is_none() => Some(Ask::Repeat(v)),
                        _ => None,
                    };
                    if let (Some(ask), Some(hand), true) = (ask, &hand, apple.is_some()) {
                        // It says how things stand once it is done.
                        (side.shuffle, side.repeat) = (can.shuffle, can.repeat);
                        let _ = hand.send(ask);
                        continue;
                    }
                    let (done, to) = (w.obey(*o), to.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(if done { 1500 } else { 0 }));
                        let _ = to.send(Poke::Time);
                    });
                }
                (Poke::Do(o @ (Order::Seek(ms) | Order::Start(ms))), Some(w)) if apple.is_some() && side.seek => {
                    let secs = last.as_ref().map_or(0., |l| l.0.secs);
                    if let Some(hand) = hand.as_ref().filter(|_| secs > 0.) {
                        let to = Place { ms: *ms, secs };
                        let start = matches!(o, Order::Start(_)) && w.status() == Status::Playing;
                        let _ = hand.send(if start { Ask::Start(to) } else { Ask::Seek(to) });
                    } else {
                        w.obey(*o);
                    }
                }
                // The same, but these are known at once.
                (Poke::Do(o), Some(w)) if !w.obey(*o) => tell(News::Time(report(w, w.status()).0)),
                _ => {}
            }
        }
        if pokes.iter().all(|p| matches!(p, Poke::Do(_))) {
            pokes = next(&from);
            continue;
        }
        let mut able = on.map_or(Can::default(), Watched::can);
        if apple.is_some() {
            able.shuffle = able.shuffle.or(side.shuffle);
            able.repeat = able.repeat.or(side.repeat);
            able.seek |= side.seek;
        }
        if able != can {
            can = able;
            tell(News::Can(can));
        }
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
    // Orders are not kept waiting.
    while !matches!(v.last(), Some(Poke::Do(_))) {
        let Ok(p) = from.recv_timeout(Duration::from_millis(25)) else { break };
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
    let (r, secs) = report(w, status);
    let song = described(&p, secs);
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

/// How many of Windows' units of time a millisecond has.
const TICKS: f64 = 10_000.;

/// The position now, and the length in seconds.
fn report(w: &Watched, status: Status) -> (Report, f64) {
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

    #[test]
    fn repeat_goes_round() {
        use Repeat::*;
        assert_eq!([Off, All, One].map(Repeat::next), [All, One, Off]);
    }

    /// Presses shuffle and repeat on whatever plays, then puts them back.
    /// `cargo test presses -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn presses_shuffle_and_repeat() {
        let seen = std::sync::Arc::new(Mutex::new(Can::default()));
        let put = seen.clone();
        listen(move |n| if let News::Can(c) = n {
            println!("shuffle {:?}, repeat {:?}", c.shuffle, c.repeat);
            *put.lock().unwrap() = c;
        });
        let wait = |s: f32| std::thread::sleep(Duration::from_secs_f32(s));
        wait(2.);
        let was = *seen.lock().unwrap();
        println!("before: {was:?}");
        let Can { shuffle: Some(shuffle), repeat: Some(mut repeat), .. } = was else { return println!("it does not offer both") };
        order(Order::Shuffle(!shuffle));
        wait(2.5);
        order(Order::Shuffle(shuffle));
        wait(2.5);
        for _ in 0..3 {
            repeat = repeat.next();
            order(Order::Repeat(repeat));
            wait(2.5);
        }
        println!("after: {:?}", seen.lock().unwrap());
    }

    /// Prints which songs count as music for a while, without touching any player.
    /// `cargo test only_music -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn hears_only_music() {
        let start = std::time::Instant::now();
        listen(move |n| match n {
            News::Song(s, _) => println!("HEARD {:.1} s: {} by {}", start.elapsed().as_secs_f32(), s.title, s.artist),
            News::Nothing => println!("HEARD {:.1} s: nothing", start.elapsed().as_secs_f32()),
            _ => {}
        });
        std::thread::sleep(Duration::from_secs(20));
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
            News::Landed(ms) => println!("landed at {ms}"),
            News::Can(c) => {
                println!("{c:?}");
                order(Order::Listen);
            }
            News::Loud(l) => println!("loud {l:?}"),
            News::Nothing => println!("nothing"),
        });
        std::thread::sleep(Duration::from_secs(8));
    }
}
