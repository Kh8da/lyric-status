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
}

#[derive(Clone, Copy)]
pub enum Ask {
    Look,
    Shuffle(bool),
    Repeat(Repeat),
    /// To this part of the song, from 0 to 1.
    Seek(f64),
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

/// What a label says about repeat. One that names an action, like "Turn off repeat",
/// says nothing about how it stands.
fn told(label: &str) -> Option<Repeat> {
    let low = label.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |any: &[&str]| words.iter().any(|w| any.contains(w));
    match () {
        _ if has(&["turn", "switch", "set", "enable", "disable"]) => None,
        _ if has(&["off", "none"]) => Some(Repeat::Off),
        _ if has(&["one", "1", "song", "track"]) => Some(Repeat::One),
        _ if has(&["all", "on"]) => Some(Repeat::All),
        _ => None,
    }
}

/// The buttons from the last time, which go on working when a minimized window no
/// longer shows them.
#[derive(Default)]
struct Kept {
    shuffle: Option<IUIAutomationElement>,
    repeat: Option<IUIAutomationElement>,
    line: Option<IUIAutomationElement>,
    /// Where the presses led to, for a button that does not say how it stands.
    guess: Option<Repeat>,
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
        if let (Ask::Seek(part), Some((slide, low, high))) = (ask, kept.line.as_ref().and_then(range)) {
            let _ = unsafe { slide.SetValue(low + (high - low) * part.clamp(0., 1.)) };
        }
        match (ask, &kept.shuffle, &kept.repeat) {
            (Ask::Shuffle(to), Some(b), _) if mixed(b) != Some(to) => {
                press(b, || mixed(b));
            }
            // One press leads to the next of three.
            (Ask::Repeat(to), _, Some(b)) if round(b).is_some() => {
                for _ in 0..2 {
                    if round(b) == Some(to) || !press(b, || round(b)) {
                        break;
                    }
                }
            }
            (Ask::Repeat(to), _, Some(b)) if push(b) => kept.guess = Some(to),
            _ => {}
        }
        Side {
            shuffle: kept.shuffle.as_ref().and_then(mixed),
            repeat: kept.repeat.as_ref().map(|b| round(b).or(kept.guess).unwrap_or(Repeat::Off)),
            seek: kept.line.as_ref().and_then(range).is_some(),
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

fn round(b: &IUIAutomationElement) -> Option<Repeat> {
    state(b).map(|s| match s {
        _ if s == ToggleState_Off => Repeat::Off,
        _ if s == ToggleState_On => Repeat::All,
        _ => Repeat::One,
    }).or_else(|| told(&label(b))).or_else(|| told(&unsafe { b.CurrentItemStatus() }.unwrap_or_default().to_string()))
}

fn push(b: &IUIAutomationElement) -> bool {
    unsafe {
        match b.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            Ok(p) => p.Toggle(),
            _ => b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|p| p.Invoke()),
        }
    }.is_ok()
}

/// True once `look` has changed.
fn press<T: PartialEq>(b: &IUIAutomationElement, look: impl Fn() -> T) -> bool {
    let was = look();
    push(b) && (0..15).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        look() != was
    })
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
        format!("{kind} {class} {:?} {label:?} state {:?} pushes {}", id(b), state(b).map(|s| s.0), pushes(b))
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
        assert_eq!([told("Repeat Off"), told("Repeat All"), told("Repeat One"), told("Repeat")], [Some(Repeat::Off), Some(Repeat::All), Some(Repeat::One), None]);
        assert_eq!([told("Turn off repeat"), told("Phone")], [None, None]);
        assert!(is_it("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App") && !is_it("Spotify.exe"));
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
            assert_eq!(go(Ask::Look, seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off), seek: true });
            for part in [0.25, 0.9, 0.5] {
                assert!(go(Ask::Seek(part), seen).seek);
            }
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true));
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true), "it was on already");
            // One that does not say how it stands only knows the next step.
            let steps = [Repeat::All, Repeat::One, Repeat::Off, Repeat::One, Repeat::Off];
            for r in &steps[..if std::env::var("BLIND").is_ok() { 3 } else { 5 }] {
                let r = *r;
                assert_eq!(go(Ask::Repeat(r), seen).repeat, Some(r));
            }
            assert_eq!(go(Ask::Shuffle(false), seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off), seek: true });
        }
        assert!(hand.bar(&[]).is_none());
        println!("done");
    }
}
