//! Shuffle, repeat and the timeline in Apple Music. It says no when Windows asks for
//! these, so this uses the buttons in its window, the way a screen reader would.

use crate::{media::Repeat, sound};
use std::{
    sync::mpsc::{channel, Sender},
    time::Duration,
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::HWND,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId};

/// The part of its window with the player's buttons. Nothing outside of it is touched:
/// the "Shuffle" of a playlist would start playing that.
const BAR: &str = "TransportBar";
/// The timeline in there.
const LINE: &str = "LCDScrubber";

pub fn is_it(app: &str) -> bool {
    app.to_lowercase().contains("applemusic")
}

/// How the two buttons stand. None for one that cannot be found.
/// `seek` is whether there is a timeline that can be moved.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Side {
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub seek: bool,
    /// Where a jump has led to, in milliseconds.
    pub landed: Option<f64>,
}

#[derive(Clone, Copy)]
pub enum Ask {
    Look,
    Shuffle(bool),
    Repeat(Repeat),
    Seek(Place),
}

/// A place in a song that is so many seconds long.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub ms: f64,
    pub secs: f64,
}

/// The second to jump to, as Apple Music only knows whole ones. Mostly the one before, so
/// that no word is lost. Just before the next one, that is closer, and nothing from
/// the line before is heard.
fn second(ms: f64) -> f64 {
    (ms / 1000. + 0.3 + 1e-6).floor()
}

/// How much of a timeline is one second. Its length is often not quite that of the
/// song, and being off by a hair could lead to the second before.
fn scale(all: f64, secs: f64) -> f64 {
    let one = all / secs;
    [1., 1000.].into_iter().find(|n| (one / n - 1.).abs() < 0.02).unwrap_or(one)
}

/// Does it on a thread of its own, as Apple Music may take its time. `tell` hears how
/// the buttons stand after each.
pub fn start(app: String, tell: impl Fn(Side) + Send + 'static) -> Sender<Ask> {
    let (to, from) = channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(hand) = Hand::new() else { return };
        let mut kept = Kept::default();
        while let Ok(mut ask) = from.recv() {
            // Of several jumps in a row, only the last one matters.
            while let (Ask::Seek(_), Ok(next)) = (ask, from.try_recv()) {
                if !matches!(next, Ask::Seek(_)) {
                    tell(hand.go(&windows_of(&app), &mut kept, ask));
                }
                ask = next;
            }
            tell(hand.go(&windows_of(&app), &mut kept, ask));
        }
    });
    to
}

/// All top windows of the player.
fn windows_of(app: &str) -> Vec<isize> {
    unsafe extern "system" fn add(h: windows_sys::Win32::Foundation::HWND, out: isize) -> i32 {
        (*(out as *mut Vec<(isize, u32)>)).push((h as isize, {
            let mut p = 0;
            GetWindowThreadProcessId(h, &mut p);
            p
        }));
        1
    }
    let mut all: Vec<(isize, u32)> = vec![];
    unsafe { EnumWindows(Some(add), (&raw mut all) as isize) };
    let mut ids: Vec<u32> = all.iter().map(|w| w.1).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.retain(|p| sound::owner(*p).is_some_and(|(id, exe)| sound::belongs(app, &id, &exe)));
    all.into_iter().filter(|w| ids.contains(&w.1)).map(|w| w.0).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Which {
    Shuffle,
    Repeat,
}

/// Which of the two a button is, by the name programs know it by or else by its label.
fn which(id: &str, label: &str) -> Option<Which> {
    [id, label].iter().find_map(|s| {
        let s = s.to_lowercase();
        match (s.contains("shuffle"), s.contains("repeat")) {
            (true, false) => Some(Which::Shuffle),
            (false, true) => Some(Which::Repeat),
            _ => None,
        }
    })
}

/// What a label says about repeat.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Said {
    /// How it stands, like "Repeat One". Some apps mean what a press would do.
    Is(Repeat),
    /// Without doubt what a press would do, like "Turn Off Repeat".
    Does(Repeat),
}

fn told(label: &str) -> Option<Said> {
    let low = label.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |any: &[&str]| words.iter().any(|w| any.contains(w));
    let to = match () {
        _ if has(&["off", "none", "disable", "stop", "don"]) => Repeat::Off,
        _ if has(&["one", "1", "song", "track"]) => Repeat::One,
        _ if has(&["all", "on", "playlist", "album", "enable"]) => Repeat::All,
        // Nothing more than its name, so nothing is on.
        _ if has(&["repeat"]) && words.iter().all(|w| ["repeat", "mode", "button"].contains(w)) => Repeat::Off,
        _ => return None,
    };
    Some(if has(&["turn", "switch", "set", "enable", "disable", "stop"]) { Said::Does(to) } else { Said::Is(to) })
}

/// Everything about a button that may tell how it stands.
#[derive(Clone, PartialEq, Debug, Default)]
struct Face {
    state: Option<i32>,
    label: String,
    status: String,
}

impl Face {
    fn of(b: &IUIAutomationElement) -> Self {
        Self { state: state(b).map(|s| s.0), label: label(b), status: unsafe { b.CurrentItemStatus() }.unwrap_or_default().to_string() }
    }
    fn said(&self) -> Option<Said> {
        told(&self.status).or_else(|| told(&self.label))
    }
}

/// Reads repeat off its button, and learns from what presses do where that is unclear.
#[derive(Default)]
struct Reader {
    /// Its labels say what a press would do.
    does: bool,
    learned: Vec<(Face, Repeat)>,
}

impl Reader {
    /// What the button itself says.
    fn plain(&self, f: &Face) -> Option<Repeat> {
        // The one before it is on now.
        let before = |r: Repeat| r.next().next();
        f.said().map(|s| match s {
            Said::Is(r) if !self.does => r,
            Said::Is(r) | Said::Does(r) => before(r),
        })
    }

    fn read(&mut self, f: &Face) -> Repeat {
        self.does |= f.state.is_none() && matches!(f.said(), Some(Said::Does(_)));
        self.learned.iter().find(|l| l.0 == *f).map(|l| l.1).or_else(|| Self::toggled(f)).or_else(|| self.plain(f)).unwrap_or(Repeat::Off)
    }

    fn toggled(f: &Face) -> Option<Repeat> {
        f.state.map(|s| match ToggleState(s) {
            t if t == ToggleState_Off => Repeat::Off,
            t if t == ToggleState_On => Repeat::All,
            _ => Repeat::One,
        })
    }

    /// One press, meant to lead to `to`, has turned `was` into `is`.
    fn pressed(&mut self, was: &Face, is: &Face, to: Repeat) {
        self.learned.retain(|l| l.0 != *is);
        // Only where it does not say so itself.
        if was == is || Self::toggled(is).or_else(|| self.plain(is)).is_none() {
            self.learned.push((is.clone(), to));
            let extra = self.learned.len().saturating_sub(6);
            self.learned.drain(..extra);
        }
    }
}

/// The buttons from the last time, which go on working when a minimized window no
/// longer shows them.
#[derive(Default)]
struct Kept {
    shuffle: Option<IUIAutomationElement>,
    repeat: Option<IUIAutomationElement>,
    line: Option<IUIAutomationElement>,
    reader: Reader,
}

struct Hand(IUIAutomation);

impl Hand {
    fn new() -> Result<Self> {
        unsafe {
            let u: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // A player that hangs should not hold this up for long.
            if let Ok(u) = u.cast::<IUIAutomation2>() {
                let _ = u.SetConnectionTimeout(2000);
                let _ = u.SetTransactionTimeout(2000);
                // Or every press would bring Apple Music to the front.
                let _ = u.SetAutoSetFocus(false);
            }
            Ok(Self(u))
        }
    }

    fn bar(&self, windows: &[isize]) -> Option<IUIAutomationElement> {
        unsafe {
            let is = self.0.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BAR)).ok()?;
            windows.iter().find_map(|w| self.0.ElementFromHandle(HWND(*w as _)).ok()?.FindFirst(TreeScope_Subtree, &is).ok())
        }
    }

    /// Everything in the player's part of the window.
    fn all(&self, within: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        let find = || unsafe {
            let all = within.FindAll(TreeScope_Descendants, &self.0.CreateTrueCondition()?)?;
            Ok::<_, windows::core::Error>((0..all.Length()?).filter_map(|i| all.GetElement(i).ok()).collect())
        };
        find().unwrap_or_default()
    }

    /// The button for `w`. One that says how it stands goes before one that does not.
    fn button(&self, all: &[IUIAutomationElement], w: Which) -> Option<IUIAutomationElement> {
        let mut fit: Vec<_> = all.iter().filter(|e| which(&id(e), &label(e)) == Some(w) && (state(e).is_some() || pushes(e))).collect();
        fit.sort_by_key(|e| state(e).is_none());
        fit.first().map(|e| (*e).clone())
    }

    /// How the buttons stand after doing what was asked.
    fn go(&self, windows: &[isize], kept: &mut Kept, ask: Ask) -> Side {
        let all = self.bar(windows).map(|b| self.all(&b)).unwrap_or_default();
        kept.shuffle = self.button(&all, Which::Shuffle).or(kept.shuffle.take());
        kept.repeat = self.button(&all, Which::Repeat).or(kept.repeat.take());
        kept.line = all.iter().find(|e| id(e) == LINE && range(e).is_some()).cloned().or(kept.line.take());
        let mut landed = None;
        if let (Ask::Seek(to), Some((slide, low, high))) = (ask, kept.line.as_ref().and_then(range)) {
            let one = scale(high - low, to.secs);
            let done = unsafe { slide.SetValue((low + second(to.ms) * one).clamp(low, high)).and_then(|_| slide.CurrentValue()) };
            landed = done.ok().map(|v| (v - low) / one * 1000.);
        }
        match (ask, &kept.shuffle, &kept.repeat) {
            (Ask::Shuffle(to), Some(b), _) if mixed(b) != Some(to) => {
                press(b, || mixed(b));
            }
            // One click is one press, so nothing is ever skipped, whatever it says.
            (Ask::Repeat(to), _, Some(b)) => {
                let was = Face::of(b);
                if press(b, || Face::of(b)) {
                    kept.reader.pressed(&was, &Face::of(b), to);
                }
            }
            _ => {}
        }
        Side {
            shuffle: kept.shuffle.as_ref().and_then(mixed),
            repeat: kept.repeat.as_ref().map(|b| kept.reader.read(&Face::of(b))),
            seek: kept.line.as_ref().and_then(range).is_some(),
            landed,
        }
    }
}

fn id(b: &IUIAutomationElement) -> String {
    unsafe { b.CurrentAutomationId() }.unwrap_or_default().to_string()
}

fn label(b: &IUIAutomationElement) -> String {
    unsafe { b.CurrentName() }.unwrap_or_default().to_string()
}

/// Whether it can be pressed without having an on and off.
fn pushes(b: &IUIAutomationElement) -> bool {
    unsafe { b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }.is_ok()
}

/// A timeline that can be moved, with where it starts and ends.
fn range(b: &IUIAutomationElement) -> Option<(IUIAutomationRangeValuePattern, f64, f64)> {
    unsafe {
        let p = b.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).ok()?;
        let (low, high) = (p.CurrentMinimum().ok()?, p.CurrentMaximum().ok()?);
        (high > low && !p.CurrentIsReadOnly().ok()?.as_bool()).then_some((p, low, high))
    }
}

fn state(b: &IUIAutomationElement) -> Option<ToggleState> {
    unsafe { b.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).ok()?.CurrentToggleState().ok() }
}

fn mixed(b: &IUIAutomationElement) -> Option<bool> {
    state(b).map(|s| s != ToggleState_Off)
}

fn push(b: &IUIAutomationElement) -> bool {
    unsafe {
        match b.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            Ok(p) => p.Toggle(),
            _ => b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|p| p.Invoke()),
        }
    }.is_ok()
}

/// Presses it, and waits a moment for `look` to change. False if it cannot be pressed.
fn press<T: PartialEq>(b: &IUIAutomationElement, look: impl Fn() -> T) -> bool {
    let was = look();
    if !push(b) {
        return false;
    }
    for _ in 0..15 {
        std::thread::sleep(Duration::from_millis(50));
        if look() != was {
            break;
        }
    }
    true
}

/// What can be seen of the buttons, to find out why they do not work. Has no song names.
pub fn describe() -> String {
    let mut out = format!("Lyric Status {}\r\n", env!("CARGO_PKG_VERSION"));
    let mut say = |s: String| out.push_str(&(s + "\r\n"));
    let all = windows_of("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App");
    let small = all.iter().filter(|w| unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(**w as _) } != 0).count();
    say(format!("windows: {}, minimized: {small}", all.len()));
    let Ok(hand) = Hand::new() else { return "no accessibility".into() };
    let Some(bar) = hand.bar(&all) else {
        say("no player bar".into());
        return out;
    };
    let line = |b: &IUIAutomationElement, label: String| {
        let (kind, class) = unsafe { (b.CurrentControlType().unwrap_or_default().0, b.CurrentClassName().unwrap_or_default()) };
        format!("{kind} {class} {:?} {label:?} state {:?} status {:?} pushes {}", id(b), state(b).map(|s| s.0), Face::of(b).status, pushes(b))
    };
    for b in hand.all(&bar) {
        // Labels only of the buttons, as the others hold the song.
        let ours = which(&id(&b), &label(&b)).is_some() || state(&b).is_some() || id(&b).starts_with("TransportControl");
        say(line(&b, if ours { label(&b) } else { "-".into() }));
        if let Ok(p) = unsafe { b.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) } {
            let v = unsafe { [p.CurrentMinimum(), p.CurrentValue(), p.CurrentMaximum(), p.CurrentSmallChange()] }.map(|v| v.unwrap_or(-1.));
            say(format!("  slides {v:?}, read only {:?}", unsafe { p.CurrentIsReadOnly() }.map(|v| v.as_bool()).ok()));
        }
    }
    // In case it is somewhere else in the window.
    for w in &all {
        let Ok(top) = (unsafe { hand.0.ElementFromHandle(HWND(*w as _)) }) else { continue };
        for b in hand.all(&top).iter().filter(|b| id(b).to_lowercase().contains("repeat")) {
            say(format!("anywhere: {}", line(b, "-".into())));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, ShowWindowAsync, SW_SHOWMINNOACTIVE};

    #[test]
    fn knows_the_two_buttons() {
        assert_eq!(which("TransportControl_Shuffle", ""), Some(Which::Shuffle));
        assert_eq!(which("", "Repeat One"), Some(Which::Repeat));
        assert_eq!(which("RepeatButton", "Zufall"), Some(Which::Repeat));
        assert_eq!(which("TransportControl_PlayPauseStop", "Play"), None);
        let is = |r| Some(Said::Is(r));
        assert_eq!([told("Repeat Off"), told("Repeat All"), told("Repeat One"), told("Repeat")], [is(Repeat::Off), is(Repeat::All), is(Repeat::One), is(Repeat::Off)]);
        assert_eq!([told("Turn Off Repeat"), told("Phone"), told("Wiederholen")], [Some(Said::Does(Repeat::Off)), None, None]);
        assert!(is_it("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App") && !is_it("Spotify.exe"));
    }

    /// Clicks repeat the way the window does: always to the mode after the one it shows.
    /// `cargo test clicks_through -- --ignored --nocapture`, with STANDIN and KIND.
    #[test]
    #[ignore]
    fn clicks_through_repeat() {
        let w: isize = std::env::var("STANDIN").unwrap().trim().parse().unwrap();
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (hand, mut kept) = (Hand::new().unwrap(), Kept::default());
        let mut shows = hand.go(&[w], &mut kept, Ask::Look).repeat.unwrap();
        for i in 0..9 {
            let to = shows.next();
            shows = hand.go(&[w], &mut kept, Ask::Repeat(to)).repeat.unwrap();
            println!("click {i}: wanted {to:?}, shows {shows:?}");
        }
    }

    #[test]
    fn jumps_to_the_best_whole_second() {
        assert_eq!([0., 62_000., 62_100., 62_690., 62_700., 62_950.].map(second), [0., 62., 62., 62., 63., 63.]);
        assert_eq!([scale(332.8, 333.), scale(333_000., 333.4), scale(100., 200.)], [1., 1000., 0.5]);
    }

    /// However a button is labelled, one click is one step, and what is shown is true.
    #[test]
    fn repeat_can_always_be_turned_off() {
        let kinds: [(&str, [(Option<i32>, &str); 3], usize); 7] = [
            ("states", [(None, "Repeat Off"), (None, "Repeat All"), (None, "Repeat One")], 0),
            ("no word for off", [(None, "Repeat"), (None, "Repeat All"), (None, "Repeat One")], 0),
            // Only once "Turn Off" shows up is it clear what these mean.
            ("what a press does", [(None, "Repeat All"), (None, "Repeat One"), (None, "Turn Off Repeat")], 2),
            ("always the same", [(None, "Repeat"); 3], 0),
            ("another language", [(None, "Aus"), (None, "Alle"), (None, "Titel")], 0),
            ("three states", [(Some(0), "Repeat"), (Some(1), "Repeat"), (Some(2), "Repeat")], 0),
            ("two states", [(Some(0), "Repeat"), (Some(1), "Repeat"), (Some(1), "Repeat")], 0),
        ];
        for (name, faces, learns) in kinds {
            let face = |i: usize| Face { state: faces[i % 3].0, label: faces[i % 3].1.into(), ..Default::default() };
            let (mut reader, all) = (Reader::default(), [Repeat::Off, Repeat::All, Repeat::One]);
            let mut shows = reader.read(&face(0));
            for i in 1..12 {
                reader.pressed(&face(i - 1), &face(i), shows.next());
                shows = reader.read(&face(i));
                assert!(shows == all[i % 3] || i < learns, "{name}, click {i}: shows {shows:?}");
            }
        }
    }

    /// Presses the buttons of a stand-in window, whose number is in STANDIN.
    /// `cargo test stand_in_window -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn presses_a_stand_in_window() {
        let w: isize = std::env::var("STANDIN").unwrap().trim().parse().unwrap();
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let hand = Hand::new().unwrap();
        let mut kept = Kept::default();
        let mut go = |a, seen: bool| {
            let start = std::time::Instant::now();
            let s = hand.go(&[w][..seen as usize], &mut kept, a);
            println!("{s:?} in {} ms", start.elapsed().as_millis());
            assert_ne!(unsafe { GetForegroundWindow() } as isize, w, "it came to the front");
            s
        };
        // In sight, minimized, and minimized without being found again.
        for (minimized, seen) in [(false, true), (true, true), (true, false)] {
            if minimized {
                unsafe { ShowWindowAsync(w as _, SW_SHOWMINNOACTIVE) };
                std::thread::sleep(Duration::from_millis(400));
                assert_ne!(unsafe { IsIconic(w as _) }, 0);
            }
            println!("minimized {minimized}, found again {}", seen && hand.bar(&[w]).is_some());
            assert_eq!(go(Ask::Look, seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off), seek: true, landed: None });
            for (ms, to) in [(60_616., 60_000.), (215_816., 216_000.), (120_000., 120_000.)] {
                let s = go(Ask::Seek(Place { ms, secs: 240.4 }), seen);
                assert!(s.seek && (s.landed.unwrap() - to).abs() < 1., "{s:?}");
            }
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true));
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true), "it was on already");
            for r in [Repeat::All, Repeat::One, Repeat::Off, Repeat::All, Repeat::One, Repeat::Off] {
                assert_eq!(go(Ask::Repeat(r), seen).repeat, Some(r));
            }
            assert_eq!(go(Ask::Shuffle(false), seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off), seek: true, landed: None });
        }
        assert!(hand.bar(&[]).is_none());
        println!("done");
    }
}
