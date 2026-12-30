//! The part that is always there: it follows the song, finds its lyrics, and
//! passes each line on to Discord, the window and the tray.

use crate::{
    art::{self, Art}, clip, config,
    clock::{Clock, Report},
    discord::{self, Said, Way},
    geom::Rect,
    gfx::{self, Icon},
    lrc::{self, Line},
    lrclib::{self, Trouble},
    matching::{Found, Song},
    media::{self, Can, News, Order},
    menu::{self, Entry},
    note,
    pixels::Image,
    plan,
    store,
    sync::Take,
    ui,
    view::{self, Page},
    win::{self, wide},
    words,
};
use std::{
    cell::{Cell, RefCell},
    io,
    ptr::null_mut,
    rc::Rc,
    sync::{atomic::{AtomicU32, Ordering::SeqCst}, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const CLASS: &str = "LyricStatusMain";
/// Sent by a second copy to the first.
pub const WM_OPEN: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_NEWS: u32 = WM_APP + 3;
const WM_FOUND: u32 = WM_APP + 4;
const WM_HITS: u32 = WM_APP + 5;
const WM_DISCORD: u32 = WM_APP + 6;
const WM_ART: u32 = WM_APP + 7;
const WM_KEPT: u32 = WM_APP + 8;

/// Enter on the tray icon. Missing from windows-sys.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// Timers.
const REST: usize = 1;
const LINE: usize = 2;
const LOOKUP: usize = 3;

/// The words for the song, or why there are none.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Words {
    /// Nothing is playing.
    #[default]
    Quiet,
    Looking,
    Here,
    /// Here, but not every line has a time.
    Untimed,
    Missing,
    /// Taken away by hand.
    Removed,
    Offline,
}

/// Everything the window shows about the song.
#[derive(Clone, Default)]
pub struct Now {
    pub song: Song,
    /// Changes with every song.
    pub turn: u32,
    pub cover: Option<Rc<Image>>,
    /// Where the same cover is on the web, once someone has asked.
    pub web_cover: Option<Art>,
    pub clock: Clock,
    pub words: Words,
    pub lines: Rc<Vec<Line>>,
    /// The line being sung.
    pub on: Option<usize>,
    /// When the next piece of it goes to Discord, if it goes in pieces.
    pub piece: Option<u32>,
    pub can: Can,
    /// How loud the player is, from 0 to 1.
    pub loud: Option<f32>,
    pub discord: Option<discord::State>,
}

thread_local! {
    static MAIN: Cell<HWND> = const { Cell::new(null_mut()) };
    static NOW: RefCell<Now> = RefCell::default();
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
    static TRIES: Cell<u32> = const { Cell::new(0) };
    /// When the song before this one began.
    static BEGAN: Cell<f64> = const { Cell::new(-9.) };
    /// When a cover was last looked for.
    static LOOKED: Cell<f64> = const { Cell::new(-9.) };
}

/// The song that lyrics are wanted for, so older lookups can stop early.
static TURN: AtomicU32 = AtomicU32::new(0);
static SEARCH: AtomicU32 = AtomicU32::new(0);
static COVER: AtomicU32 = AtomicU32::new(0);
/// Held during a request, so LRCLib only ever gets one at a time.
static ASKING: Mutex<()> = Mutex::new(());

pub fn now() -> Now {
    NOW.with(|n| n.borrow().clone())
}

fn ms() -> f64 {
    ui::now() * 1000.
}

/// Milliseconds into the song.
pub fn position(n: &Now) -> f64 {
    let at = n.clock.at(ms());
    if n.song.secs > 0. { at.min(n.song.secs * 1000.) } else { at }
}

/// Hands something from another thread to the main window.
fn send<T>(main: usize, msg: u32, v: T) {
    let p = Box::into_raw(Box::new(v));
    if unsafe { PostMessageW(main as HWND, msg, 0, p as LPARAM) } == 0 {
        drop(unsafe { Box::from_raw(p) });
    }
}

pub fn run(show: bool) {
    unsafe {
        TASKBAR.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        let h = win::create(CLASS, "Lyric Status", proc_, WS_EX_TOOLWINDOW, WS_POPUP, Rect::default(), ());
        MAIN.set(h);
        tray(NIM_ADD);
        let main = h as usize;
        discord::start(move |s| send(main, WM_DISCORD, s));
        use_way();
        media::listen(move |n| send(main, WM_NEWS, n));
        if show {
            view::open(Page::Now);
        }
        rest_soon();
        win::run_messages();
        tray(NIM_DELETE);
        crate::sound::let_speak();
        discord::quit();
        // Last, but not left to Windows: it would end the threads this needs first.
        gfx::stop();
    }
}

pub fn quit() {
    unsafe { PostQuitMessage(0) };
}

/// Hands memory back once things have calmed down.
pub fn rest_soon() {
    unsafe { SetTimer(MAIN.get(), REST, 900, None) };
}

fn rest() {
    if !view::is_open() && !note::is_open() && !menu::is_open() {
        gfx::stop();
        unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    }
}

/// Reports trouble with writing a file.
fn check(r: io::Result<()>, what: &str) {
    if let Err(e) = r {
        note::show(&format!("{what} could not be saved: {e}"));
    }
}

/// Changes the settings and everything that depends on them.
pub fn change(f: impl FnOnce(&mut config::Config)) {
    let old = config::get();
    check(config::update(f), "Your settings");
    let new = config::get();
    if (old.on, old.status, &old.token) != (new.on, new.status, &new.token) {
        use_way();
    }
    tell();
    view::refresh();
}

fn use_way() {
    let c = config::get();
    discord::use_way(match (c.on, c.status) {
        (false, _) => Way::Off,
        (_, true) => Way::Status,
        _ => Way::Activity,
    });
}

// ---- the song ----

fn heard(news: News) {
    let t = ms();
    match news {
        News::Song(song, r) => new_song(song, r, t),
        News::Cover(c) => NOW.with(|n| n.borrow_mut().cover = c.map(Rc::new)),
        News::Time(r) => {
            let on = r.playing && !now().clock.playing;
            NOW.with(|n| n.borrow_mut().clock.hear(r, t));
            if on {
                listen();
            }
        }
        News::Landed(at) => NOW.with(|n| n.borrow_mut().clock.land(at, t)),
        News::Can(can) => {
            NOW.with(|n| n.borrow_mut().can = can);
            return view::refresh();
        }
        News::Loud(loud) => {
            NOW.with(|n| n.borrow_mut().loud = loud);
            return view::refresh();
        }
        News::Nothing => {
            TURN.fetch_add(1, SeqCst);
            unsafe { KillTimer(MAIN.get(), LOOKUP) };
            NOW.with(|n| {
                let mut n = n.borrow_mut();
                *n = Now { turn: n.turn + 1, discord: n.discord.take(), can: n.can, ..Default::default() };
            });
        }
    }
    follow();
    tell();
    view::refresh();
    rest_soon();
}

fn new_song(song: Song, r: Report, t: f64) {
    let known = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let first = n.words == Words::Quiet;
        if (&n.song.title, &n.song.artist) == (&song.title, &song.artist) && !first {
            // Only the album or the length became known.
            n.clock.hear(r, t);
            let timed = n.song.secs == 0. && song.secs > 0.;
            let late = n.words != Words::Here && timed;
            if timed && n.web_cover.as_ref().is_some_and(|a| a.cover.is_empty()) {
                // Some covers can only be told apart by the length.
                n.web_cover = None;
            }
            n.song = song.clone();
            return !late;
        }
        n.clock.restart(r, t, first);
        (n.song, n.cover, n.web_cover, n.on) = (song.clone(), None, None, None);
        n.turn += 1;
        false
    });
    if known {
        return;
    }
    listen();
    let skipping = ui::now() - BEGAN.replace(ui::now()) < 2.;
    TURN.fetch_add(1, SeqCst);
    TRIES.set(0);
    // The one for the song before would ask about this one.
    unsafe { KillTimer(MAIN.get(), LOOKUP) };
    match store::load(&song) {
        Some(l) if l.is_empty() => put(Words::Removed, vec![]),
        Some(l) => put(Words::Here, l),
        None if lrclib::worth_asking(&song) => {
            put(Words::Looking, vec![]);
            // Skipping through songs should not send a request for each of them.
            unsafe { SetTimer(MAIN.get(), LOOKUP, if skipping { 400 } else { 10 }, None) };
        }
        None => put(Words::Missing, vec![]),
    }
}

fn put(words: Words, mut lines: Vec<Line>) {
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        let all = (n.song.secs * 1000.) as u32;
        let words = if words == Words::Here && lines.iter().any(|l| l.at == lrc::LATER) { Words::Untimed } else { words };
        if words == Words::Untimed {
            words::spread(&mut lines, all);
        } else {
            words::guess(&mut lines, all);
        }
        (n.words, n.lines, n.on) = (words, Rc::new(lines), None);
    });
}

/// Finds the line being sung and sets a timer for the next one.
fn follow() -> bool {
    let by_word = config::get().words;
    let (changed, wait) = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let at = position(&n);
        // Timers may come a touch early.
        let on = lrc::at(&n.lines, at + 6.);
        let piece = on.filter(|_| by_word).and_then(|i| words::piece(&n.lines[i], at + 6.).1);
        let next = piece.or(n.lines.get(on.map_or(0, |i| i + 1)).map(|l| l.at));
        let next = next.and_then(|t| n.clock.until(t as f64, ms()));
        let changed = (on, piece) != (n.on, n.piece);
        (n.on, n.piece) = (on, piece);
        (changed, next)
    });
    unsafe {
        match wait {
            Some(w) => SetTimer(MAIN.get(), LINE, (w.ceil() as u32).clamp(1, 600_000), None),
            None => KillTimer(MAIN.get(), LINE) as usize,
        };
    }
    changed
}

/// Whether a song that has no lyrics to follow could be shown all the same. The
/// title of a web page with a video on it is nobody else's business.
pub fn bare(n: &Now) -> bool {
    matches!(n.words, Words::Untimed | Words::Missing | Words::Removed | Words::Offline) && lrclib::worth_asking(&n.song)
}

/// What Discord should show now.
fn wanted(n: &Now, c: &config::Config) -> Option<Said> {
    let lyric = n.words == Words::Here;
    // A card for the song itself need not wait for its lyrics. A status would only change twice.
    let soon = n.words == Words::Looking && !c.status && lrclib::worth_asking(&n.song);
    let bare = c.always && (bare(n) || soon);
    if !c.on || !(lyric || bare) || (!n.clock.playing && c.clear_on_pause) {
        return None;
    }
    let at = position(n);
    let (title, artist) = (&n.song.title, &n.song.artist);
    let by = if artist.is_empty() { title.clone() } else { format!("{title} · {artist}") };
    let line = match n.on.map(|i| &n.lines[i]) {
        _ if bare => format!("{} {by}", lrc::BREAK),
        // Before the singing starts. An activity has the title already.
        None => format!("{} {}", lrc::BREAK, if c.status { title } else { artist }).trim_end().into(),
        Some(l) => {
            let text = if c.words { words::piece(l, at + 6.).0 } else { &l.text };
            if c.status && c.title { format!("{title} · {text}") } else { text.into() }
        }
    };
    let mut s = Said {
        line, lyric, title: title.clone(), artist: artist.clone(), album: n.song.album.clone(),
        art: n.web_cover.clone().unwrap_or_default(), ..Default::default()
    };
    if n.clock.playing {
        s.from = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) - at as i64;
        s.to = (n.song.secs > 0.).then(|| s.from + (n.song.secs * 1000.) as i64);
        let next = n.piece.or(n.lines.get(n.on.map_or(0, |i| i + 1)).map(|l| l.at)).map(f64::from);
        let end = next.or((n.song.secs > 0.).then_some(n.song.secs * 1000.));
        s.until = end.and_then(|e| n.clock.until(e, ms())).map(|w| Instant::now() + Duration::from_millis(w as u64));
    }
    Some(s)
}

/// Adds all the lines and their times. Discord's own thread takes it from there.
fn with_cues(mut s: Said, n: &Now, c: &config::Config) -> Said {
    if s.lyric && n.clock.playing {
        let intro = format!("{} {}", lrc::BREAK, if c.status { &s.title } else { &s.artist });
        s.cues = plan::cues(&n.lines, c.words, intro.trim_end());
        s.rows = if c.status { 1 } else { 2 };
        s.rate = n.clock.rate();
        s.zero = unix_ms() - position(n) / s.rate;
        s.head = if c.status && c.title { format!("{} · ", s.title) } else { String::new() };
    }
    s
}

fn unix_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.)
}

/// Passes the line on to Discord and the tray's panel.
fn tell() {
    let (n, c) = (now(), config::get());
    if n.web_cover.is_none() && needs_cover(&n, &c) {
        find_cover(&n);
    }
    let n = now();
    let want = wanted(&n, &c).map(|s| with_cues(s, &n, &c));
    discord::show(want, n.words == Words::Looking && n.clock.playing);
    note::sing(playing);
}

/// The line as Discord shows it, or why it shows nothing. True for a line.
pub fn shown(n: &Now) -> (String, bool) {
    let c = config::get();
    if let Some(s) = wanted(n, &c) {
        return (s.line, true);
    }
    let why = match n.words {
        _ if !c.on => "Nothing, lyrics are off",
        Words::Quiet => "Nothing is playing",
        Words::Looking => "Looking for lyrics",
        _ if n.words == Words::Here || c.always && bare(n) => "Nothing while the song is paused",
        Words::Untimed => "Nothing, these lyrics have no times",
        _ => "Nothing, this song has no lyrics",
    };
    (why.into(), false)
}

/// Whether the cover is on show, or will be should the lyrics turn up. It is looked
/// for at the same time as they are, so the two are ready together.
fn needs_cover(n: &Now, c: &config::Config) -> bool {
    let soon = c.on && n.words == Words::Looking && n.clock.playing;
    !c.status && lrclib::worth_asking(&n.song) && (soon || wanted(n, c).is_some())
}

/// Looks for the cover on the web, once for each song. One that was found before is
/// there at once.
fn find_cover(n: &Now) {
    let known = art::known(&n.song);
    NOW.with(|n| n.borrow_mut().web_cover = Some(known.clone().unwrap_or_default()));
    if known.as_ref().is_some_and(Art::on_spotify) {
        return;
    }
    let (main, turn, song) = (MAIN.get() as usize, n.turn, n.song.clone());
    COVER.store(turn, SeqCst);
    let skipping = ui::now() - LOOKED.replace(ui::now()) < 2.;
    std::thread::spawn(move || {
        // Not for songs that are only skipped past.
        if skipping {
            std::thread::sleep(Duration::from_millis(300));
        }
        if COVER.load(SeqCst) != turn {
            return;
        }
        let new = known.is_none();
        let Some(mut art) = known.or_else(|| art::find(&song)) else { return };
        if new {
            send(main, WM_ART, (turn, art.clone()));
        }
        let page = art::spotify(&song);
        if let Some(page) = &page {
            art.page = page.clone();
            send(main, WM_ART, (turn, art.clone()));
        }
        // Without its length, it may have been taken for another version.
        if (new || page.is_some()) && song.secs > 0. {
            art::keep(&song, &art);
        }
    });
}

// ---- the player ----

/// Finds out how loud the player is, for the window.
pub fn listen() {
    if view::is_open() {
        media::order(Order::Listen);
    }
}

/// Changes something at once and lets the player catch up.
fn ahead(o: Order, f: impl FnOnce(&mut Now)) {
    NOW.with(|n| f(&mut n.borrow_mut()));
    media::order(o);
    follow();
    tell();
    view::refresh();
}

pub fn play_or_pause() {
    ahead(Order::Toggle, |n| {
        let on = !n.clock.playing;
        n.clock.play(on, ms());
    });
}

pub fn skip(forward: bool) {
    media::order(if forward { Order::Next } else { Order::Back });
}

/// Goes to a place in the song, in milliseconds.
pub fn seek(to: f64) {
    let to = to.clamp(0., (now().song.secs * 1000. - 500.).max(0.));
    ahead(Order::Seek(to), |n| n.clock.jump(to, ms()));
}

/// Plays from a line, without anything from before it.
pub fn play_from(at: f64) {
    ahead(Order::Start(at), |n| n.clock.jump(at, ms()));
}

pub fn shuffle() {
    let Some(on) = now().can.shuffle.map(|on| !on) else { return };
    NOW.with(|n| n.borrow_mut().can.shuffle = Some(on));
    media::order(Order::Shuffle(on));
    view::refresh();
}

/// Off, then the whole list, then this song only.
pub fn repeat() {
    let Some(to) = now().can.repeat.map(|r| r.next()) else { return };
    NOW.with(|n| n.borrow_mut().can.repeat = Some(to));
    media::order(Order::Repeat(to));
    view::refresh();
}

/// From 0 to 1.
pub fn set_loud(to: f32) {
    let to = to.clamp(0., 1.);
    NOW.with(|n| n.borrow_mut().loud = Some(to));
    media::order(Order::Loud(to));
    view::refresh();
}

pub fn play_entry() -> Entry {
    let (icon, text) = if now().clock.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    Entry::new(icon, text, play_or_pause)
}

// ---- lyrics ----

fn look_up() {
    let song = NOW.with(|n| n.borrow().song.clone());
    let (main, turn) = (MAIN.get() as usize, TURN.load(SeqCst));
    std::thread::spawn(move || {
        let _one = ASKING.lock();
        if TURN.load(SeqCst) == turn {
            send(main, WM_FOUND, (turn, lrclib::find(&song)));
        }
    });
}

fn found(turn: u32, r: Result<Option<Found>, Trouble>) {
    if turn != TURN.load(SeqCst) {
        return;
    }
    rest_soon();
    match r {
        // Not kept, as someone may add the times to LRCLib later.
        Ok(Some(f)) if f.synced.is_none() && f.words.is_none() => use_now(f.lines()),
        Ok(Some(f)) => use_found(&f),
        Ok(None) => {
            put(Words::Missing, vec![]);
            tell();
            view::refresh();
        }
        Err(t) => {
            // Tries again after a while, and less often each time.
            let tries = TRIES.replace(TRIES.get() + 1);
            let wait = match t {
                Trouble::Busy(secs) => secs,
                Trouble::Offline => 15. * 2f64.powi(tries.min(5) as i32),
            };
            unsafe { SetTimer(MAIN.get(), LOOKUP, (wait * 1000.) as u32, None) };
            put(Words::Offline, vec![]);
            view::refresh();
        }
    }
}

/// Uses these lyrics for the song that is playing, now and in future.
pub fn use_found(f: &Found) {
    let lines = f.lines();
    if !lines.is_empty() {
        use_lines(lines);
    }
}

fn use_lines(lines: Vec<Line>) {
    let n = now();
    if n.words == Words::Quiet {
        return note::show("Play the song first, then choose its lyrics.");
    }
    check(store::save(&n.song, &lines), "The lyrics");
    use_now(lines);
}

fn use_now(lines: Vec<Line>) {
    // Ends any lookup still under way.
    TURN.fetch_add(1, SeqCst);
    unsafe { KillTimer(MAIN.get(), LOOKUP) };
    put(if lines.is_empty() { Words::Removed } else { Words::Here }, lines);
    follow();
    tell();
    view::refresh();
}

/// Uses the lyrics on the clipboard. True when there were any.
pub fn paste_lyrics() -> bool {
    let lines = lrc::read(&clip::text(MAIN.get()).unwrap_or_default());
    if lines.is_empty() {
        note::show("There is no text to paste. Copy the lyrics first.");
        return false;
    }
    if now().words == Words::Quiet {
        note::show("Play the song first, then paste its lyrics.");
        return false;
    }
    use_lines(lines);
    true
}

// ---- giving lyrics their times ----

/// Begins to give the lyrics of this song their times, with its music from where they
/// end. None when there are no words.
pub fn take() -> Option<Take> {
    let n = now();
    if !matches!(n.words, Words::Here | Words::Untimed) {
        return None;
    }
    // The window's lines have made up times. Lyrics that were not kept have none.
    let lines = store::load(&n.song).filter(|l| !l.is_empty()).unwrap_or_else(|| {
        n.lines.iter().map(|l| Line { at: lrc::LATER, text: l.text.clone(), marks: vec![] }).collect()
    });
    let t = Take::new(n.song.clone(), &lines);
    if t.texts().is_empty() {
        return None;
    }
    match t.last() {
        _ if n.can.seek => seek(t.last().map_or(0., |l| l as f64 - 4000.)),
        // Players that cannot jump start the song again with this.
        None if n.can.back && position(&n) > 5000. => skip(false),
        _ => {}
    }
    Some(t)
}

/// Keeps what was tapped, and shows it if the song is still on.
pub fn keep(t: &Take) {
    if t.changed() {
        let r = store::save(&t.song, &t.lines()).map_err(|e| e.to_string());
        // Later, because the window is busy with this one.
        send(MAIN.get() as usize, WM_KEPT, (t.song.clone(), t.by_word, r));
    }
}

fn kept(song: Song, by_word: bool, r: Result<(), String>) {
    if let Err(e) = r {
        note::show(&format!("The lyrics could not be saved: {e}"));
    }
    if by_word && !config::get().words {
        change(|c| c.words = true);
    }
    let same = now().song;
    if (&same.title, &same.artist) == (&song.title, &song.artist) {
        if let Some(l) = store::load(&song).filter(|l| !l.is_empty()) {
            use_now(l);
        }
    }
}

pub fn remove_lyrics() {
    use_lines(vec![]);
}

/// Looks the song up again, whatever is known about it.
pub fn search_again() {
    TURN.fetch_add(1, SeqCst);
    TRIES.set(0);
    put(Words::Looking, vec![]);
    follow();
    tell();
    view::refresh();
    look_up();
}

/// Searches for some words. The answer goes to the window.
pub fn search(words: String) {
    let main = MAIN.get() as usize;
    let song = NOW.with(|n| n.borrow().song.clone());
    let turn = SEARCH.fetch_add(1, SeqCst) + 1;
    std::thread::spawn(move || {
        let _one = ASKING.lock();
        if SEARCH.load(SeqCst) == turn {
            send(main, WM_HITS, (turn, lrclib::search(&words, &song)));
        }
    });
}

/// Uses the Discord token on the clipboard.
pub fn paste_token() {
    let token = clip::text(MAIN.get()).and_then(|t| crate::secret::token(&t));
    match token.map(|t| crate::secret::lock(&t)) {
        Some(Some(locked)) => change(|c| c.token = locked),
        Some(None) => note::show("Windows could not encrypt the token, so it was not saved."),
        None => note::show("That does not look like a Discord token. Copy the token first, then press Paste."),
    }
}

pub fn copy(s: &str) {
    if !clip::set(MAIN.get(), s) {
        note::show("Another app is holding the clipboard. Try again in a moment.");
    }
}

// ---- tray ----

fn icon_data() -> NOTIFYICONDATAW {
    unsafe {
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        (n.cbSize, n.hWnd, n.uID) = (size_of::<NOTIFYICONDATAW>() as u32, MAIN.get(), 1);
        n
    }
}

fn tray(what: NOTIFY_ICON_MESSAGE) {
    unsafe {
        let mut n = icon_data();
        // Without a tip of its own, Windows leaves showing one to us.
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.szTip.iter_mut().zip("Lyric Status".encode_utf16()).for_each(|(o, c)| *o = c);
        let size = GetSystemMetrics(SM_CXSMICON);
        n.hIcon = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, size, size, LR_SHARED).cast();
        Shell_NotifyIconW(what, &n);
        if what == NIM_ADD {
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &n);
        }
    }
}

fn icon_place() -> Rect {
    unsafe {
        let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: MAIN.get(), uID: 1, guidItem: std::mem::zeroed() };
        let mut r: RECT = std::mem::zeroed();
        if Shell_NotifyIconGetRect(&id, &mut r) == 0 {
            return Rect::new(r.left, r.top, r.right, r.bottom);
        }
    }
    let p = win::cursor();
    Rect::xywh(p.0, p.1, 1, 1)
}

/// What the tray's panel says.
fn playing() -> note::Playing {
    let n = now();
    let (line, _) = shown(&n);
    if n.words == Words::Quiet {
        return note::Playing { cover: None, title: "Lyric Status".into(), artist: line, line: "Play a song in any player".into() };
    }
    note::Playing { cover: n.cover.as_deref().cloned(), title: n.song.title.clone(), artist: n.song.artist.clone(), line }
}

/// Turns the lyrics on Discord on or off.
pub fn switch_entry() -> Entry {
    let on = config::get().on;
    let text = if on { "Turn off on Discord" } else { "Turn on on Discord" };
    Entry::new(Icon::Chat, text, move || change(|c| c.on = !on))
}

fn tray_menu() {
    note::stop_playing();
    let can = now().can;
    let mut v = vec![Entry::new(Icon::Window, "Open", || view::open(Page::Now)), switch_entry()];
    if can.toggle {
        v.push(play_entry().split());
        if can.next {
            v.push(Entry::new(Icon::Next, "Next song", || skip(true)));
        }
    }
    v.push(Entry::new(Icon::Find, "Find lyrics", || view::open(Page::Find)).split());
    v.push(Entry::new(Icon::Sliders, "Settings", || view::open(Page::Settings)));
    v.push(Entry::new(Icon::Power, "Quit", quit).split());
    menu::open(v);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NEWS => heard(*Box::from_raw(l as *mut News)),
        WM_FOUND => {
            let (turn, r) = *Box::from_raw(l as *mut (u32, Result<Option<Found>, Trouble>));
            found(turn, r);
        }
        WM_HITS => {
            let (turn, r) = *Box::from_raw(l as *mut (u32, Result<Vec<Found>, Trouble>));
            if turn == SEARCH.load(SeqCst) {
                view::hits(r);
            }
        }
        WM_KEPT => {
            let (song, by_word, r) = *Box::from_raw(l as *mut (Song, bool, Result<(), String>));
            kept(song, by_word, r);
        }
        WM_ART => {
            let (turn, art) = *Box::from_raw(l as *mut (u32, Art));
            if NOW.with(|n| n.borrow().turn == turn) {
                NOW.with(|n| n.borrow_mut().web_cover = Some(art));
                tell();
            }
        }
        WM_DISCORD => {
            let s = *Box::from_raw(l as *mut discord::State);
            NOW.with(|n| n.borrow_mut().discord = Some(s));
            view::refresh();
        }
        WM_TIMER => match w {
            REST => {
                KillTimer(h, REST);
                rest();
            }
            LINE => {
                if follow() {
                    tell();
                    view::refresh();
                }
            }
            LOOKUP => {
                KillTimer(h, LOOKUP);
                look_up();
            }
            _ => {}
        },
        WM_TRAY => match l as u16 as u32 {
            NIN_SELECT | NIN_KEYSELECT => {
                note::stop_playing();
                view::open(Page::Now);
            }
            WM_CONTEXTMENU => tray_menu(),
            NIN_POPUPOPEN if !menu::is_open() => note::playing(playing(), icon_place()),
            NIN_POPUPCLOSE => note::stop_playing(),
            _ => {}
        },
        WM_OPEN => view::open(Page::Now),
        WM_CLOSE => quit(),
        WM_QUERYENDSESSION => return 1,
        // Windows is about to end the program, so tidy up right here.
        WM_ENDSESSION if w != 0 => {
            crate::sound::let_speak();
            discord::quit();
        }
        // Explorer restarted, so the icon has to be added again.
        m if m == TASKBAR.get() && m != 0 => tray(NIM_ADD),
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}

/// Opens a page in the browser.
pub fn browse(url: &str) {
    unsafe { ShellExecuteW(null_mut(), std::ptr::null(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms_: f64, playing: bool) -> Now {
        let mut n = Now { song: Song { title: "Lanterns".into(), artist: "Nora".into(), secs: 100., ..Default::default() }, words: Words::Here, ..Default::default() };
        n.lines = Rc::new(lrc::synced("[00:10]one\n[00:20]two"));
        n.clock.restart(Report { at: ms_, age: 0., playing, rate: 1., stamp: 1 }, ms(), true);
        n.on = lrc::at(&n.lines, ms_);
        n
    }

    #[test]
    fn discord_gets_the_line_and_the_times() {
        let mut c = config::Config::default();
        let s = wanted(&at(12_000., true), &c).unwrap();
        assert_eq!((s.line.as_str(), s.to.unwrap() - s.from), ("one", 100_000));
        let left = s.until.unwrap().saturating_duration_since(Instant::now()).as_millis();
        assert!((7900..=8000).contains(&left), "{left}");
        assert_eq!(wanted(&at(1000., true), &c).unwrap().line, "♪ Nora");
        c.title = true;
        assert_eq!(wanted(&at(25_000., true), &c).unwrap().line, "two", "the title stands above it already");
        c.status = true;
        assert_eq!(wanted(&at(25_000., true), &c).unwrap().line, "Lanterns · two");
        assert_eq!(wanted(&at(1000., true), &c).unwrap().line, "♪ Lanterns");
    }

    #[test]
    fn songs_without_lyrics_show_only_when_asked_to() {
        let mut c = config::Config::default();
        let mut n = Now { words: Words::Missing, lines: Rc::default(), on: None, ..at(12_000., true) };
        assert!(wanted(&n, &c).is_none());
        c.always = true;
        let s = wanted(&n, &c).unwrap();
        assert_eq!((s.line.as_str(), s.lyric, s.until), ("♪ Lanterns · Nora", false, s.until));
        n.words = Words::Looking;
        assert!(!wanted(&n, &c).unwrap().lyric, "the card is there at once");
        c.status = true;
        assert!(wanted(&n, &c).is_none(), "the lyrics may come any moment");
        (c.status, c.always) = (false, false);
        assert!(wanted(&n, &c).is_none(), "there may be none");
        c.always = true;
        n.words = Words::Quiet;
        assert!(wanted(&n, &c).is_none());
    }

    #[test]
    fn the_cover_is_looked_for_along_with_the_lyrics() {
        let mut c = config::Config::default();
        let looking = |playing| Now { words: Words::Looking, lines: Rc::default(), on: None, ..at(0., playing) };
        assert!(needs_cover(&looking(true), &c) && needs_cover(&at(12_000., true), &c));
        assert!(!needs_cover(&looking(false), &c));
        assert!(!needs_cover(&Now { words: Words::Missing, ..looking(true) }, &c), "it will not be shown");
        let video = Now { song: Song { title: "A video".into(), ..Default::default() }, ..looking(true) };
        assert!(!needs_cover(&video, &c), "nobody else's business");
        c.status = true;
        assert!(!needs_cover(&looking(true), &c), "a status has no cover");
        (c.status, c.on) = (false, false);
        assert!(!needs_cover(&looking(true), &c));
    }

    #[test]
    fn discord_gets_nothing_when_paused_or_off() {
        let mut c = config::Config::default();
        assert!(wanted(&at(12_000., false), &c).is_none());
        c.clear_on_pause = false;
        let s = wanted(&at(12_000., false), &c).unwrap();
        assert_eq!((s.from, s.to, s.until), (0, None, None));
        c.on = false;
        assert!(wanted(&at(12_000., true), &c).is_none());
        assert!(wanted(&Now::default(), &config::Config::default()).is_none());
    }
}
