//! How loud a player is. Windows' media controls leave that out, so this goes to
//! the same place as the volume mixer.

use windows::{
    core::{Interface, Result, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::{
            Com::{CoCreateInstance, CLSCTX_ALL},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    },
};
use std::{sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst}, time::Duration};
use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;

/// Everything a player has in the volume mixer.
#[derive(Default)]
pub struct Sound(Vec<ISimpleAudioVolume>);

impl Sound {
    /// Looks on every device, since not everyone plays music on the default one.
    pub fn of(app: &str) -> Self {
        let find = || -> Result<Vec<ISimpleAudioVolume>> {
            let mut all = vec![];
            unsafe {
                let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                for d in (0..devices.GetCount()?).filter_map(|i| devices.Item(i).ok()) {
                    let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    let list = m.GetSessionEnumerator()?;
                    for s in (0..list.GetCount()?).filter_map(|i| list.GetSession(i).ok()) {
                        let id = s.cast::<IAudioSessionControl2>().and_then(|c| c.GetProcessId()).unwrap_or(0);
                        if id != 0 && owner(id).is_some_and(|(id, exe)| belongs(app, &id, &exe)) {
                            all.push(s.cast()?);
                        }
                    }
                }
            }
            Ok(all)
        };
        Self(find().unwrap_or_default())
    }

    /// From 0 to 1, muted being 0. None when the player makes no sound here.
    pub fn level(&self) -> Option<f32> {
        let one = |v: &ISimpleAudioVolume| unsafe { Some(if v.GetMute().ok()?.as_bool() { 0. } else { v.GetMasterVolume().ok()? }) };
        self.0.iter().filter_map(one).reduce(f32::max)
    }

    pub fn set(&self, level: f32) {
        for v in &self.0 {
            unsafe {
                let _ = v.SetMasterVolume(level.clamp(0., 1.), std::ptr::null());
                let _ = v.SetMute(false, std::ptr::null());
            }
        }
    }
}

/// How many players are being kept quiet right now, and whether that has to end at once.
static HUSHED: AtomicUsize = AtomicUsize::new(0);
static ENOUGH: AtomicBool = AtomicBool::new(false);

/// Keeps a player quiet for as long as this exists.
pub struct Hush(Vec<ISimpleAudioVolume>);

impl Sound {
    /// None when it makes no sound anyway.
    pub fn hush(&self) -> Option<Hush> {
        // What someone has muted themselves stays that way.
        let loud = self.0.iter().filter(|v| unsafe { v.GetMute() }.is_ok_and(|m| !m.as_bool()));
        let all: Vec<_> = loud.filter(|_| !ENOUGH.load(SeqCst)).cloned().collect();
        if all.is_empty() {
            return None;
        }
        HUSHED.fetch_add(1, SeqCst);
        let hush = Hush(all);
        hush.mute(true);
        Some(hush)
    }
}

impl Hush {
    fn mute(&self, on: bool) {
        for v in &self.0 {
            let _ = unsafe { v.SetMute(on, std::ptr::null()) };
        }
    }
    /// How loud it would be right now.
    pub fn peak(&self) -> f32 {
        let one = |v: &ISimpleAudioVolume| unsafe { v.cast::<IAudioMeterInformation>().ok()?.GetPeakValue().ok() };
        self.0.iter().filter_map(one).fold(0., f32::max)
    }
}

impl Drop for Hush {
    fn drop(&mut self) {
        self.mute(false);
        HUSHED.fetch_sub(1, SeqCst);
    }
}

pub fn hushed() -> bool {
    HUSHED.load(SeqCst) > 0
}

pub fn enough() -> bool {
    ENOUGH.load(SeqCst)
}

/// Before the program ends: Windows would remember a player as muted.
pub fn let_speak() {
    ENOUGH.store(true, SeqCst);
    for _ in 0..100 {
        if !hushed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Hears when the music begins again after a jump.
#[derive(Default)]
pub struct Onset {
    quiet: Option<f64>,
    gap: bool,
}

impl Onset {
    /// Takes how loud it is at a moment, in milliseconds. Says when it began, once it has.
    pub fn hears(&mut self, t: f64, peak: f32) -> Option<f64> {
        if peak < 0.0004 {
            self.gap |= t - *self.quiet.get_or_insert(t) >= 20.;
            return None;
        }
        self.quiet = None;
        // What was still on its way from before the jump does not count. Windows holds on to
        // a peak for a tenth of a second, so a shorter gap is never seen.
        if self.gap { Some(t) } else { (t > 250.).then_some(100.) }
    }
}

/// What Windows calls the app a process is from, if it came from the Store, and
/// the name of its file.
pub fn owner(process: u32) -> Option<(String, String)> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let (mut path, mut n) = ([0u16; 1024], 1024);
        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n).is_ok();
        let (mut id, mut len) = ([0u16; 256], 256);
        let store = GetApplicationUserModelId(h.0, &mut len, id.as_mut_ptr()) == 0;
        let _ = CloseHandle(h);
        let text = |b: &[u16], n: u32| String::from_utf16_lossy(&b[..(n as usize).min(b.len())]).trim_end_matches('\0').to_string();
        named.then(|| (if store { text(&id, len) } else { String::new() }, text(&path, n)))
    }
}

/// Whether a process is part of the player that goes by `app`.
pub fn belongs(app: &str, id: &str, exe: &str) -> bool {
    let family = |s: &str| s.split('!').next().unwrap_or_default().to_lowercase();
    if app.contains('!') || !id.is_empty() {
        return family(app) == family(id);
    }
    let name = |s: &str| s.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase().trim_end_matches(".exe").to_string();
    let exe = name(exe);
    // Firefox gives a number instead of its name.
    if app.len() == 16 && app.bytes().all(|b| b.is_ascii_hexdigit()) {
        return exe == "firefox";
    }
    // "Spotify.exe", "Chrome.UserData.Profile1", "com.squirrel.TIDAL.TIDAL".
    !exe.is_empty() && name(app).split('.').any(|p| p == exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_the_music_begin_again() {
        let first = |loud: &dyn Fn(f64) -> bool| {
            let mut o = Onset::default();
            (0..400).map(|i| i as f64 * 5.).find_map(|t| o.hears(t, if loud(t) { 0.2 } else { 0. }))
        };
        assert_eq!(first(&|t| !(60. ..240.).contains(&t)), Some(240.));
        assert_eq!(first(&|t| t >= 130.), Some(130.));
        assert_eq!(first(&|t| t != 50.), Some(100.), "a moment between two waves is no gap");
        assert_eq!(first(&|_| false), None);
    }

    #[test]
    fn finds_the_program_behind_a_player() {
        for (app, id, exe) in [
            ("AppleInc.AppleMusicWin_x!App", "AppleInc.AppleMusicWin_x!App", r"C:\a\AppleMusic.exe"),
            ("AppleInc.AppleMusicWin_x!App", "AppleInc.AppleMusicWin_x!Helper", r"C:\a\Other.exe"),
            ("Spotify.exe", "", r"C:\a\Spotify.exe"),
            ("Chrome.UserData.Profile1", "", r"C:\a\chrome.exe"),
            ("308046B0AF4A39CB", "", r"C:\a\firefox.exe"),
            (r"{6D809377-6AF0-444B-8957-A3773F02200E}\VideoLAN\VLC\vlc.exe", "", r"C:\a\vlc.exe"),
        ] {
            assert!(belongs(app, id, exe), "{app}");
        }
        for (app, id, exe) in [("Spotify.exe", "", r"C:\Spotify\chrome.exe"), ("Spotify.exe", "A_x!App", r"C:\a\Spotify.exe"), ("A_x!App", "", r"C:\a\a.exe"), ("", "", "")] {
            assert!(!belongs(app, id, exe), "{app}");
        }
    }
}
