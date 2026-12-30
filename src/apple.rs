//! Shuffle and repeat in Apple Music. It says no when Windows asks for these, so this
//! presses the buttons in its window, the way a screen reader would.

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

pub fn is_it(app: &str) -> bool {
    app.to_lowercase().contains("applemusic")
}

/// How the two buttons stand. None for one that cannot be found.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Side {
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Clone, Copy)]
pub enum Ask {
    Look,
    Shuffle(bool),
    Repeat(Repeat),
}

/// Does it on a thread of its own, as Apple Music may take its time. `tell` hears how
/// the buttons stand after each.
pub fn start(app: String, tell: impl Fn(Side) + Send + 'static) -> Sender<Ask> {
    let (to, from) = channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(hand) = Hand::new() else { return };
        let mut kept = vec![];
        while let Ok(ask) = from.recv() {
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

    fn buttons(&self, bar: &IUIAutomationElement) -> Vec<(Which, IUIAutomationElement)> {
        let find = || -> Result<Vec<_>> {
            unsafe {
                let is = self.0.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
                let all = bar.FindAll(TreeScope_Descendants, &is)?;
                let name = |e: &IUIAutomationElement| which(&e.CurrentAutomationId().unwrap_or_default().to_string(), &e.CurrentName().unwrap_or_default().to_string());
                Ok((0..all.Length()?).filter_map(|i| all.GetElement(i).ok()).filter_map(|e| Some((name(&e)?, e))).collect())
            }
        };
        find().unwrap_or_default()
    }

    /// How the buttons stand after doing what was asked. `kept` are the ones from the
    /// last time, which go on working when a minimized window no longer shows them.
    fn go(&self, windows: &[isize], kept: &mut Vec<(Which, IUIAutomationElement)>, ask: Ask) -> Side {
        let fresh = self.bar(windows).map(|b| self.buttons(&b)).unwrap_or_default();
        if !fresh.is_empty() {
            *kept = fresh;
        }
        let buttons = &*kept;
        let get = |w: Which| buttons.iter().find(|b| b.0 == w).map(|b| &b.1);
        let (shuffle, repeat) = (get(Which::Shuffle), get(Which::Repeat));
        match ask {
            Ask::Look => {}
            Ask::Shuffle(to) => {
                if let Some(b) = shuffle.filter(|b| mixed(b) != Some(to)) {
                    press(b, || mixed(b));
                }
            }
            Ask::Repeat(to) => {
                if let Some(b) = repeat {
                    // One press leads to the next of three.
                    for _ in 0..2 {
                        if round(b) == Some(to) || !press(b, || round(b)) {
                            break;
                        }
                    }
                }
            }
        }
        Side { shuffle: shuffle.and_then(mixed), repeat: repeat.and_then(round) }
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
    })
}

/// True once `look` has changed.
fn press<T: PartialEq>(b: &IUIAutomationElement, look: impl Fn() -> T) -> bool {
    let was = look();
    let done = unsafe { b.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).and_then(|p| p.Toggle()) };
    done.is_ok() && (0..15).any(|_| {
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
    unsafe {
        let Ok(is) = hand.0.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0)) else { return out };
        let Ok(list) = bar.FindAll(TreeScope_Descendants, &is) else { return out };
        for b in (0..list.Length().unwrap_or(0)).filter_map(|i| list.GetElement(i).ok()) {
            let id = b.CurrentAutomationId().unwrap_or_default().to_string();
            // Labels only of the two that matter.
            let label = b.CurrentName().unwrap_or_default().to_string();
            let label = if which(&id, &label).is_some() { label } else { "-".into() };
            say(format!("button {id:?} {label:?} state {:?} usable {}", state(&b).map(|s| s.0), b.CurrentIsEnabled().is_ok_and(|v| v.as_bool())));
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
        let mut kept = vec![];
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
            assert_eq!(go(Ask::Look, seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off) });
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true));
            assert_eq!(go(Ask::Shuffle(true), seen).shuffle, Some(true), "it was on already");
            for r in [Repeat::All, Repeat::One, Repeat::Off, Repeat::One, Repeat::Off] {
                assert_eq!(go(Ask::Repeat(r), seen).repeat, Some(r));
            }
            assert_eq!(go(Ask::Shuffle(false), seen), Side { shuffle: Some(false), repeat: Some(Repeat::Off) });
        }
        assert!(hand.bar(&[]).is_none());
    }
}
