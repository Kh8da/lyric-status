//! How loud a player is. Windows' media controls leave that out, so this goes to
//! the same place as the volume mixer.

use windows::{
    core::{Interface, Result, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Media::Audio::*,
        System::{
            Com::{CoCreateInstance, CLSCTX_ALL},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    },
};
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
