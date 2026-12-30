//! Showing a line on Discord, as an activity through the Discord app on this PC
//! or as the custom status with a token. A thread of its own does the talking.

use crate::{
    art::Art,
    config,
    http::Host,
    json::{quote, Json},
    lrc, secret, setup,
};
use std::{
    fs::File,
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::{Condvar, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Storage::FileSystem::SECURITY_IDENTIFICATION, System::Pipes::PeekNamedPipe};

/// Lyric Status as Discord knows it, from discord.com/developers. Not a secret.
const APP: &str = "1587744280124850198";

/// Tests talk to a stand-in, never to the real Discord.
const DOOR: &str = if cfg!(test) { "lyric-status-test" } else { "discord-ipc" };
/// Discord takes this many changes in this many seconds.
const MOST: usize = 5;
const SPAN: f64 = 20.2;
/// How long to leave a closed Discord alone.
const REST: f64 = 10.;

/// A line and the song it is from.
#[derive(Clone, Debug, Default)]
pub struct Said {
    pub line: String,
    /// False when `line` only names the song.
    pub lyric: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Its cover and its page on the web, if they are known.
    pub art: Art,
    /// When the song began and ends, in milliseconds since 1970. 0 while paused.
    pub from: i64,
    pub to: Option<i64>,
    /// When the next line comes.
    pub until: Option<Instant>,
}

impl Said {
    /// True when Discord would show the same thing.
    fn same(&self, o: &Said) -> bool {
        (&self.line, &self.title, &self.artist, &self.album, &self.art) == (&o.line, &o.title, &o.artist, &o.album, &o.art) && (self.from - o.from).abs() < 2000
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Off,
    Activity,
    Status,
}

/// How things stand, for the window to show.
#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Idle,
    /// Reached, with the account's name.
    On(String),
    /// The Discord app is not running.
    Closed,
    NoToken,
    BadToken,
    Offline,
    Refused(u32),
}

struct Desk {
    way: Way,
    want: Option<Said>,
    /// Counts the times the way or the token changed.
    turn: u32,
    /// Someone is looking at the state, so it should be up to date.
    look: bool,
    quit: bool,
    /// Set once the thread has cleaned up.
    done: bool,
}

static DESK: Mutex<Desk> = Mutex::new(Desk { way: Way::Off, want: None, turn: 0, look: false, quit: false, done: false });
static BELL: Condvar = Condvar::new();

/// Shows a line, or nothing.
pub fn show(want: Option<Said>) {
    DESK.lock().unwrap().want = want;
    BELL.notify_all();
}

/// Sets how lines are shown. Call it again when the token has changed.
pub fn use_way(way: Way) {
    let mut d = DESK.lock().unwrap();
    d.way = way;
    d.turn += 1;
    BELL.notify_all();
}

/// Tries again right away if Discord could not be reached.
pub fn look() {
    DESK.lock().unwrap().look = true;
    BELL.notify_all();
}

/// Takes the line down and waits until that is done, but never for long.
pub fn quit() {
    let mut d = DESK.lock().unwrap();
    d.quit = true;
    BELL.notify_all();
    let _ = BELL.wait_timeout_while(d, Duration::from_secs(4), |d| !d.done);
}

/// Starts the thread. `tell` hears about every change of state.
pub fn start(tell: impl Fn(State) + Send + 'static) {
    std::thread::spawn(move || {
        let born = Instant::now();
        let now = || born.elapsed().as_secs_f64();
        let mut w = Worker { link: Link::None, shown: None, sent: vec![], hold: 0., state: State::Idle, fine: State::Idle };
        let (mut turn, mut way) = (0, Way::Off);
        loop {
            let mut d = DESK.lock().unwrap();
            let want = loop {
                let look = std::mem::take(&mut d.look) && w.lost();
                if d.quit || d.turn != turn || look {
                    break d.want.clone();
                }
                let same = match (&d.want, &w.shown) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.same(b),
                    _ => false,
                };
                if same || way == Way::Off {
                    d = BELL.wait(d).unwrap();
                    continue;
                }
                let t = now();
                let ends = d.want.as_ref().and_then(|s| s.until).map(|u| u.saturating_duration_since(born).as_secs_f64());
                let due = due(&w.sent, w.hold, ends, t);
                if due <= t {
                    break d.want.clone();
                }
                // At most an hour, which also covers "not until something changes".
                d = BELL.wait_timeout(d, Duration::from_secs_f64((due - t).min(3600.))).unwrap().0;
            };
            let (quit, new) = (d.quit, d.turn != turn);
            (turn, way) = (d.turn, d.way);
            drop(d);
            if quit || new {
                w.leave();
                if quit {
                    DESK.lock().unwrap().done = true;
                    BELL.notify_all();
                    return;
                }
                w.hold = 0.;
                w.join(way, now());
            } else if w.lost() {
                w.join(way, now());
            } else {
                w.put(way, want, now());
            }
            w.sent.retain(|s| *s > now() - 60.);
            tell(w.state.clone());
        }
    });
}

/// When the next change may go out, in seconds on the thread's clock.
fn due(sent: &[f64], hold: f64, ends: Option<f64>, now: f64) -> f64 {
    let recent: Vec<f64> = sent.iter().copied().filter(|t| *t > now - SPAN).collect();
    let free = match recent[..] {
        [] => 0.,
        [one] => one + 1.,
        [first, .., last] if recent.len() < MOST => {
            // Spreads what is left evenly, so fast songs never stall for long.
            last + ((first + SPAN - last) / (MOST + 1 - recent.len()) as f64).max(1.)
        }
        _ => recent[recent.len() - MOST] + SPAN,
    };
    let t = free.max(hold).max(now);
    match ends {
        // Not worth showing for a blink; the next line is almost here.
        Some(e) if t > now && e > t && e - t < 0.8 => e,
        _ => t,
    }
}

enum Link {
    None,
    App(Pipe),
    Site { host: Host, head: String, before: Json },
}

/// Why something did not work.
enum Trouble {
    /// The other side is gone. Try again later.
    Gone,
    Wait(f64),
    /// Only this line was turned down.
    Skip(u32),
    /// No use trying again.
    Final(State),
}

struct Worker {
    link: Link,
    /// What Discord shows now, as far as we know.
    shown: Option<Said>,
    sent: Vec<f64>,
    /// Nothing goes out before this.
    hold: f64,
    state: State,
    /// What the state was once connected.
    fine: State,
}

impl Worker {
    /// Not connected, but worth another try.
    fn lost(&self) -> bool {
        matches!(self.state, State::Closed | State::Offline)
    }

    /// Takes down whatever is up and hangs up.
    fn leave(&mut self) {
        if self.shown.take().is_some() {
            let _ = self.link.send(None);
        }
        self.link = Link::None;
    }

    /// Connects, so the window can say whether it works.
    fn join(&mut self, way: Way, now: f64) {
        self.state = State::Idle;
        let r = match way {
            Way::Off => return,
            Way::Activity => Pipe::open().map(|(p, name)| (Link::App(p), name)),
            Way::Status => Link::site(),
        };
        match r {
            Ok((link, name)) => {
                // The wait was only for the next try.
                (self.link, self.hold) = (link, 0.);
                self.state = State::On(name);
                self.fine = self.state.clone();
                // Left over from a crash: counts as shown, so it gets cleaned up.
                if way == Way::Status && !config::get().before.is_empty() {
                    self.shown = Some(Said::default());
                }
            }
            Err(t) => self.fail(way, t, now),
        }
    }

    fn fail(&mut self, way: Way, t: Trouble, now: f64) {
        match t {
            Trouble::Wait(secs) => self.hold = now + secs.clamp(1., 3600.),
            Trouble::Gone => {
                self.link = Link::None;
                self.hold = now + REST;
                self.state = if way == Way::Activity { State::Closed } else { State::Offline };
                if way == Way::Activity {
                    // It went away together with Discord.
                    self.shown = None;
                }
            }
            Trouble::Skip(code) => self.state = State::Refused(code),
            Trouble::Final(s) => {
                (self.link, self.shown) = (Link::None, None);
                self.hold = f64::INFINITY;
                self.state = s;
            }
        }
    }

    fn put(&mut self, way: Way, want: Option<Said>, now: f64) {
        if matches!(self.link, Link::None) {
            self.join(way, now);
            if matches!(self.link, Link::None) {
                return;
            }
        }
        self.sent.push(now);
        if self.shown.is_none() {
            if let Err(t) = self.link.prepare() {
                return self.fail(way, t, now);
            }
        }
        match self.link.send(want.as_ref()) {
            Ok(rest) => {
                self.shown = want;
                self.hold = now + rest;
                self.state = self.fine.clone();
            }
            Err(t @ Trouble::Skip(_)) => {
                // The next line may be fine, but this one would not be.
                self.shown = want;
                self.fail(way, t, now);
            }
            Err(t) => self.fail(way, t, now),
        }
    }
}

fn unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// What Discord takes, in the units it counts in.
const ROOM: usize = 128;

/// At most that much of a text, and at least two units.
fn fit(s: &str) -> String {
    // Turning a line around adds a mark or more, depending on the words in it.
    let mut room = ROOM;
    loop {
        let t = cut(s, room);
        match t.encode_utf16().count() {
            n if n > ROOM => room -= n - ROOM,
            _ => return t,
        }
    }
}

fn cut(s: &str, room: usize) -> String {
    // Discord lays everything out from the left, which puts the words of a line
    // in two alphabets in the wrong order, and it ignores the marks against that.
    let rtl = lrc::rtl(s);
    let mut n = 0;
    let end = s.char_indices().find(|(_, c)| {
        n += c.len_utf16();
        n >= room
    });
    let text = match end {
        Some((i, _)) if s.encode_utf16().count() > room => format!("{}…", s[..i].trim_end()),
        _ if s.encode_utf16().count() < 2 => format!("{s} \u{200b}"),
        _ => s.into(),
    };
    if rtl { lrc::from_left(&text) } else { text }
}

/// The card on the profile: the song, the line under it, then the album.
fn activity(s: &Said) -> String {
    let end = s.to.map_or(String::new(), |t| format!(",\"end\":{t}"));
    let times = if s.from == 0 { String::new() } else { format!(",\"timestamps\":{{\"start\":{}{end}}}", s.from) };
    let second = if s.lyric { &s.line } else { &s.artist };
    let second = if second.is_empty() { String::new() } else { format!(",\"state\":{}", quote(&fit(second))) };
    let mut assets = vec![];
    if !s.art.cover.is_empty() {
        assets.push(format!("\"large_image\":{}", quote(&s.art.cover)));
        if !s.art.page.is_empty() {
            assets.push(format!("\"large_url\":{}", quote(&s.art.page)));
        }
    }
    let third = if s.album.is_empty() && s.lyric { &s.artist } else { &s.album };
    if !third.is_empty() {
        assets.push(format!("\"large_text\":{}", quote(&fit(third))));
    }
    // 2 is "Listening to". What stands behind it, next to the name, is the second
    // line at 1 and the first one at 2.
    let short = if s.lyric { 1 } else { 2 };
    format!(
        "{{\"type\":2,\"status_display_type\":{short},\"details\":{}{second}{times},\"assets\":{{{}}},\"buttons\":[{{\"label\":\"Get Lyric Status\",\"url\":{}}}]}}",
        quote(&fit(&s.title)), assets.join(","), quote(setup::SITE)
    )
}

impl Link {
    fn site() -> Result<(Self, String), Trouble> {
        let token = secret::unlock(&config::get().token).ok_or(Trouble::Final(State::NoToken))?;
        let host = Host::new("discord.com").ok_or(Trouble::Gone)?;
        let head = format!("Authorization: {token}\r\nContent-Type: application/json");
        let me = site_answer(&host, &head, "GET", "/api/v9/users/@me", "")?;
        let name = me.0.str("username").unwrap_or_default().to_string();
        let before = Json::parse(&config::get().before).unwrap_or(Json::Null);
        Ok((Link::Site { host, head, before }, name))
    }

    /// Remembers the custom status that is about to be covered.
    fn prepare(&mut self) -> Result<(), Trouble> {
        let Link::Site { host, head, before } = self else { return Ok(()) };
        let s = site_answer(host, head, "GET", "/api/v9/users/@me/settings", "")?.0;
        *before = s.get("custom_status").cloned().unwrap_or(Json::Null);
        let text = before.to_string();
        let _ = config::update(|c| c.before = text);
        Ok(())
    }

    /// Ok holds how many seconds to wait before the next one.
    fn send(&mut self, want: Option<&Said>) -> Result<f64, Trouble> {
        match self {
            Link::None => Err(Trouble::Gone),
            Link::App(p) => {
                let a = want.map_or("null".into(), activity);
                p.say(1, &format!("{{\"cmd\":\"SET_ACTIVITY\",\"args\":{{\"pid\":{},\"activity\":{a}}},\"nonce\":\"{}\"}}", std::process::id(), unix_ms()))?;
                Ok(0.)
            }
            Link::Site { host, head, before } => {
                let status = match want {
                    Some(s) => {
                        // Runs out by itself, should this program ever die.
                        let left = s.until.map_or(3600, |u| u.saturating_duration_since(Instant::now()).as_secs() as i64);
                        let text = quote(&fit(&s.line));
                        format!("{{\"text\":{text},\"emoji_name\":null,\"expires_at\":\"{}\"}}", iso(unix_ms() / 1000 + left + 90))
                    }
                    None if ran_out(before, &iso(unix_ms() / 1000)) => "null".into(),
                    None => before.to_string(),
                };
                let r = site_answer(host, head, "PATCH", "/api/v9/users/@me/settings", &format!("{{\"custom_status\":{status}}}"))?;
                if want.is_none() {
                    let _ = config::update(|c| c.before.clear());
                }
                Ok(r.1)
            }
        }
    }
}

/// True for a custom status whose own end has passed.
fn ran_out(before: &Json, now: &str) -> bool {
    before.str("expires_at").is_some_and(|t| t.get(..19).is_none_or(|t| t <= &now[..19]))
}

fn site_answer(host: &Host, head: &str, method: &str, path: &str, body: &str) -> Result<(Json, f64), Trouble> {
    let r = host.ask(method, path, head, body).ok_or(Trouble::Gone)?;
    match r.status {
        200..=299 => Ok((Json::parse(&r.body).unwrap_or(Json::Null), r.wait.unwrap_or(0.))),
        401 => Err(Trouble::Final(State::BadToken)),
        429 => {
            let said = Json::parse(&r.body).and_then(|j| j.num("retry_after"));
            Err(Trouble::Wait(said.or(r.wait).unwrap_or(30.) + 0.5))
        }
        500..=599 => Err(Trouble::Wait(30.)),
        // Anything else is Discord saying no, and asking again could look like abuse.
        s => Err(Trouble::Final(State::Refused(s))),
    }
}

/// Seconds since 1970 as `2026-12-30T09:05:00Z`.
fn iso(secs: i64) -> String {
    let (days, s) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Counts in years that begin in March, so leap days come last.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let (d, month) = (doy - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    let year = yoe + era * 400 + (month <= 2) as i64;
    format!("{year:04}-{month:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// The Discord app's own door for programs on the same PC.
struct Pipe(File);

impl Pipe {
    /// Also returns the name of the account that is signed in.
    fn open() -> Result<(Self, String), Trouble> {
        // Whoever is behind the door learns who is calling, and can do nothing in their name.
        let open = |i: i32| File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(format!(r"\\.\pipe\{DOOR}-{i}")).ok();
        let mut p = Pipe((0..10).find_map(open).ok_or(Trouble::Gone)?);
        p.write(0, &format!("{{\"v\":1,\"client_id\":{}}}", quote(APP)))?;
        // Discord answers within moments, or never.
        let hello = p.answer(5.)?.ok_or(Trouble::Gone)?;
        let name = hello.get("data").and_then(|d| d.get("user")).and_then(|u| u.str("global_name").or(u.str("username")));
        Ok((p, name.unwrap_or_default().into()))
    }

    fn write(&mut self, kind: u32, body: &str) -> Result<(), Trouble> {
        let mut b = Vec::with_capacity(body.len() + 8);
        b.extend(kind.to_le_bytes());
        b.extend((body.len() as u32).to_le_bytes());
        b.extend(body.as_bytes());
        self.0.write_all(&b).map_err(|_| Trouble::Gone)
    }

    fn say(&mut self, kind: u32, body: &str) -> Result<(), Trouble> {
        self.write(kind, body)?;
        match self.answer(1.)? {
            Some(j) if j.str("evt") == Some("ERROR") => {
                let code = j.get("data").and_then(|d| d.num("code")).unwrap_or(0.) as u32;
                Err(Trouble::Skip(code))
            }
            _ => Ok(()),
        }
    }

    /// The next message, if one comes within `secs`.
    fn answer(&mut self, secs: f64) -> Result<Option<Json>, Trouble> {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        loop {
            let mut ready = 0;
            if unsafe { PeekNamedPipe(self.0.as_raw_handle(), std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut ready, std::ptr::null_mut()) } == 0 {
                return Err(Trouble::Gone);
            }
            if ready < 8 {
                if Instant::now() > end {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(15));
                continue;
            }
            let mut head = [0u8; 8];
            self.0.read_exact(&mut head).map_err(|_| Trouble::Gone)?;
            let [kind, len] = [0, 4].map(|i| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()));
            if len > 1 << 20 {
                return Err(Trouble::Gone);
            }
            let mut body = vec![0; len as usize];
            self.0.read_exact(&mut body).map_err(|_| Trouble::Gone)?;
            let body = String::from_utf8_lossy(&body).into_owned();
            let j = Json::parse(&body).unwrap_or(Json::Null);
            match kind {
                2 => {
                    // It hangs up on purpose when it does not know this program.
                    let code = j.num("code").unwrap_or(0.) as u32;
                    return Err(if code >= 4000 { Trouble::Final(State::Refused(code)) } else { Trouble::Gone });
                }
                3 => self.write(4, &body)?,
                _ => return Ok(Some(j)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::io::FromRawHandle, sync::mpsc};
    use windows_sys::Win32::{Storage::FileSystem::PIPE_ACCESS_DUPLEX, System::Pipes::*};

    /// Plays the Discord app: greets, answers, and passes on what it is asked to show.
    fn stand_in(heard: mpsc::Sender<Json>) {
        let name = crate::win::wide(&format!(r"\\.\pipe\{DOOR}-0"));
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, 1, 65536, 65536, 0, std::ptr::null()) };
        let h = h as usize;
        std::thread::spawn(move || {
            unsafe { ConnectNamedPipe(h as _, std::ptr::null_mut()) };
            let mut f = unsafe { File::from_raw_handle(h as _) };
            loop {
                let mut head = [0u8; 8];
                if f.read_exact(&mut head).is_err() {
                    return;
                }
                let mut body = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
                f.read_exact(&mut body).unwrap();
                let j = Json::parse(&String::from_utf8(body).unwrap()).unwrap();
                let answer = if head[0] == 0 { r#"{"evt":"READY","data":{"user":{"username":"nora"}}}"# } else { r#"{"evt":null}"# };
                f.write_all(&[&1u32.to_le_bytes()[..], &(answer.len() as u32).to_le_bytes(), answer.as_bytes()].concat()).unwrap();
                let _ = heard.send(j);
            }
        });
    }

    #[test]
    fn talks_to_the_discord_app() {
        let (tx, heard) = mpsc::channel();
        let (say, states) = mpsc::channel();
        let next = || heard.recv_timeout(Duration::from_secs(6)).expect("it says something");
        let line = |j: &Json| j.get("args").and_then(|a| a.get("activity")).and_then(|a| a.str("state")).map(String::from);
        start(move |s| {
            let _ = say.send(s);
        });
        let said = |l: &str| Some(Said { line: l.into(), lyric: true, title: "Lanterns".into(), artist: "Nora".into(), from: 1000, ..Default::default() });
        // Discord is not there yet.
        use_way(Way::Activity);
        show(said("one"));
        assert_eq!(states.recv_timeout(Duration::from_secs(6)), Ok(State::Closed));
        stand_in(tx);
        look();
        assert_eq!(next().str("client_id"), Some(APP));
        assert_eq!(line(&next()).as_deref(), Some("one"));
        assert!(states.iter().take(3).any(|s| s == State::On("nora".into())));
        // Said twice, sent once. What is outdated by the time it may go out is skipped.
        show(said("one"));
        show(said("two"));
        show(said("three"));
        assert_eq!(line(&next()).as_deref(), Some("three"));
        // Turning it off takes the line down.
        use_way(Way::Off);
        let j = next();
        assert_eq!(j.get("args").and_then(|a| a.get("activity")), Some(&Json::Null));
        quit();
    }

    /// Sends a line every `every` seconds and returns when each really went out.
    fn play(every: f64, secs: f64) -> Vec<f64> {
        let (mut sent, mut t, mut shown): (Vec<f64>, f64, i64) = (vec![], 0., -1);
        while t < secs {
            let line = (t / every) as i64;
            if line != shown && due(&sent, 0., Some((line + 1) as f64 * every), t) <= t {
                sent.push(t);
                shown = line;
            }
            t += 0.05;
        }
        sent
    }

    #[test]
    fn never_more_than_discord_allows() {
        for every in [0.3, 1., 1.7, 2.5, 4., 5.] {
            let sent = play(every, 240.);
            for w in sent.windows(MOST + 1) {
                assert!(w[MOST] - w[0] >= 20., "{every}: {w:?}");
            }
            let gap = sent.windows(2).map(|w| w[1] - w[0]).fold(0., f64::max);
            assert!(gap < 9., "{every}: nothing for {gap:.1} s");
        }
    }

    #[test]
    fn slow_songs_show_every_line_at_once() {
        assert_eq!(play(5., 200.).len(), 40);
        assert_eq!(due(&[], 0., None, 7.), 7.);
        assert_eq!(due(&[1.], 30., None, 7.), 30., "waits when told to");
    }

    #[test]
    fn lines_fit_what_discord_takes() {
        assert_eq!(fit("♪").encode_utf16().count(), 3);
        assert_eq!(fit("Hello"), "Hello");
        assert_eq!(fit("چراغ on"), "\u{200e}on چراغ");
        for s in ["a".repeat(128), "a".repeat(129), "ی".repeat(300), "🎵".repeat(80)] {
            let f = fit(&s);
            assert!(f.encode_utf16().count() <= 128, "{}", f.encode_utf16().count());
            assert_eq!(f == s, s.encode_utf16().count() <= 128);
        }
        // Every one of these needs a mark of its own.
        for n in [10, 16, 17, 18, 60] {
            let f = fit(&"چراغ 4K ".repeat(n));
            assert!(f.encode_utf16().count() <= 128 && f.contains("4K"), "{}", f.encode_utf16().count());
        }
    }

    #[test]
    fn activities_are_valid() {
        let s = Said {
            line: "He said \"go\"\\".into(), lyric: true, title: "T".into(), artist: "Nora".into(), album: "Harbour".into(),
            art: Art { cover: "https://a.test/c.jpg".into(), page: "https://a.test/song".into() }, from: 1000, to: Some(5000), until: None,
        };
        let j = Json::parse(&activity(&s)).unwrap();
        assert_eq!((j.str("state"), j.num("status_display_type")), (Some("He said \"go\"\\"), Some(1.)));
        assert_eq!(j.get("timestamps").unwrap().num("end"), Some(5000.));
        let of = |j: &Json, k: &str| j.get("assets").and_then(|a| a.str(k)).map(String::from);
        assert_eq!((of(&j, "large_image").as_deref(), of(&j, "large_text").as_deref()), (Some("https://a.test/c.jpg"), Some("Harbour")));
        assert_eq!(of(&j, "large_url").as_deref(), Some("https://a.test/song"));
        assert_eq!(j.get("buttons").unwrap().list()[0].str("url"), Some(setup::SITE));
        let paused = Json::parse(&activity(&Said { to: None, from: 0, album: String::new(), ..s.clone() })).unwrap();
        assert_eq!((paused.get("timestamps"), of(&paused, "large_text").as_deref()), (None, Some("Nora")));
        // Without lyrics, the artist takes their place.
        let bare = Json::parse(&activity(&Said { lyric: false, album: String::new(), art: Art::default(), ..s })).unwrap();
        assert_eq!((bare.str("state"), bare.num("status_display_type"), of(&bare, "large_text").or(of(&bare, "large_url"))), (Some("Nora"), Some(2.), None));
    }

    #[test]
    fn dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso(1_798_621_499), "2026-12-30T09:04:59Z");
    }

    #[test]
    fn an_old_status_that_ran_out_is_not_put_back() {
        let j = |t: &str| Json::parse(t).unwrap();
        assert!(!ran_out(&Json::Null, "2026-12-30T09:04:59Z"));
        assert!(!ran_out(&j(r#"{"text":"hi","expires_at":null}"#), "2026-12-30T09:04:59Z"));
        assert!(ran_out(&j(r#"{"text":"hi","expires_at":"2026-12-30T09:00:00.000Z"}"#), "2026-12-30T09:04:59Z"));
        assert!(!ran_out(&j(r#"{"text":"hi","expires_at":"2026-12-31T09:00:00+00:00"}"#), "2026-12-30T09:04:59Z"));
    }
}
