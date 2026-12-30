//! Installing, updating and removing the program. Everything stays within the
//! current user's own folders and registry, so no administrator rights are needed.

use crate::{app, com, config, reg, win::wide};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    ptr::null,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LyricStatus";
pub const SITE: &str = "https://github.com/Kh8da/lyric-status";
pub const MAKER: &str = "https://github.com/Kh8da";
pub const DONATE: &str = "https://bunq.me/pouvid?description=Donate";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const NAME: &str = "Lyric Status";
const EXE: &str = "LyricStatus.exe";

fn me() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

// ---- start with Windows ----

fn quoted(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Starts in the tray, without opening the window.
fn at_start(exe: &Path) -> String {
    format!("{} --tray", quoted(exe))
}

fn starts(exe: &Path) -> bool {
    reg::text(RUN, "LyricStatus").is_some_and(|v| v.eq_ignore_ascii_case(&at_start(exe)))
}

fn set_start(exe: &Path, on: bool) -> bool {
    if on { reg::set_text(RUN, "LyricStatus", &at_start(exe)) } else { reg::remove(RUN, "LyricStatus") }
}

pub fn starts_with_windows() -> bool {
    starts(&me())
}

pub fn set_start_with_windows(on: bool) -> bool {
    set_start(&me(), on)
}

// ---- where things are ----

/// Where it is installed now, if it is.
pub fn home() -> Option<PathBuf> {
    let d = PathBuf::from(reg::text(APPS, "InstallLocation")?);
    d.join(EXE).exists().then_some(d)
}

fn default_dir() -> PathBuf {
    home().unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\Lyric Status"))
}

fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The folder someone typed. The program always gets one of its own inside it.
pub fn dir_in(typed: &str) -> Option<PathBuf> {
    let p = PathBuf::from(typed.trim().trim_matches('"').trim());
    // "C:lyrics" and "\lyrics" depend on where the program was started.
    if !p.is_absolute() {
        return None;
    }
    Some(if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(NAME)) { p } else { p.join(NAME) })
}

fn start_menu() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Lyric Status.lnk")
}

// ---- the running copy ----

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Asks a running copy to close and waits for it. `only` limits this to a copy
/// in that folder. False when it is still there.
fn close_running(only: Option<&Path>) -> bool {
    unsafe {
        let window = FindWindowW(wide(app::CLASS).as_ptr(), null());
        if window.is_null() {
            return true;
        }
        let mut id = 0;
        GetWindowThreadProcessId(window, &mut id);
        let p = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if p.is_null() {
            return false;
        }
        let p = Process(p);
        let (mut b, mut n) = ([0u16; 2048], 2048);
        QueryFullProcessImageNameW(p.0, 0, b.as_mut_ptr(), &mut n);
        let exe = PathBuf::from(String::from_utf16_lossy(&b[..n as usize]));
        if only.is_some_and(|d| !same(&d.join(EXE), &exe)) {
            return true;
        }
        PostMessageW(window, WM_CLOSE, 0, 0);
        WaitForSingleObject(p.0, 9000) == WAIT_OBJECT_0
    }
}

/// Files can stay locked for a moment after a program ends.
fn patiently<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..50 {
        match f() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(100)),
            r => return r,
        }
    }
    f()
}

// ---- install ----

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub dir: PathBuf,
    pub startup: bool,
}

impl Plan {
    /// What the installer suggests: the present choices when updating.
    pub fn suggest() -> Self {
        Self { dir: default_dir(), startup: home().is_none_or(|d| starts(&d.join(EXE))) }
    }
}

/// Installs or updates the program and starts it. `say` hears how far along it
/// is, and `hidden` keeps its window closed. Ok may carry a note about something optional that did not work.
pub fn install(plan: &Plan, hidden: bool, say: impl Fn(f32, &str)) -> Result<Option<String>, String> {
    let (dir, exe) = (&plan.dir, plan.dir.join(EXE));
    say(0.2, "Copying files");
    let before = home();
    fs::create_dir_all(dir).map_err(|e| format!("The folder could not be created: {e}"))?;
    if !close_running(None) {
        return Err("Lyric Status is still running. Quit it from the tray, then try again.".into());
    }
    if !same(&me(), &exe) {
        // Written next to the old copy first, so a failure never leaves half a program.
        let new = dir.join("LyricStatus.new");
        let copy = || {
            let bytes = fs::read(me())?;
            patiently(|| fs::write(&new, &bytes))?;
            patiently(|| fs::rename(&new, &exe))
        };
        if let Err(e) = copy() {
            let _ = fs::remove_file(&new);
            return Err(format!("The program could not be copied: {e}"));
        }
    }

    say(0.6, "Adding it to Windows");
    let mut note = None;
    if plan.startup != starts(&exe) && !set_start(&exe, plan.startup) && plan.startup {
        note = Some("It could not be set to start with Windows.".to_string());
    }
    com::shortcut(&start_menu(), &exe, "Shows song lyrics on Discord");
    list_in_windows(&exe);
    // Moved to another folder: the old copy goes.
    if let Some(old) = before.filter(|d| !same(d, dir)) {
        let _ = patiently(|| fs::remove_file(old.join(EXE)));
        let _ = fs::remove_dir(old);
    }

    say(0.95, "Starting");
    Command::new(&exe).args(hidden.then_some("--tray")).current_dir(dir).spawn().map_err(|e| format!("It is installed but did not start: {e}"))?;
    Ok(note)
}

/// Puts it among Windows' installed apps.
fn list_in_windows(exe: &Path) {
    let size = fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    let dir = exe.parent().unwrap_or(exe);
    let gone = format!("{} --uninstall", quoted(exe));
    for (n, v) in [
        ("DisplayName", NAME), ("DisplayVersion", VERSION), ("Publisher", "Kh8da"),
        ("DisplayIcon", &exe.display().to_string()), ("InstallLocation", &dir.display().to_string()),
        ("UninstallString", &gone), ("QuietUninstallString", &format!("{gone} --quiet")), ("URLInfoAbout", SITE),
    ] {
        reg::set_text(APPS, n, v);
    }
    for (n, v) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        reg::set_number(APPS, n, v);
    }
}

// ---- uninstall ----

/// Removes the program from `dir`. Only files it made are deleted.
pub fn uninstall(dir: &Path, keep_data: bool, say: impl Fn(f32, &str)) -> Result<(), String> {
    let exe = dir.join(EXE);
    say(0.2, "Closing Lyric Status");
    if !close_running(Some(dir)) {
        return Err("Lyric Status is still running. Quit it from the tray, then try again.".into());
    }
    say(0.6, "Removing files");
    match patiently(|| fs::remove_file(&exe)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("{EXE} could not be deleted: {e}")),
        _ => {}
    }
    let _ = fs::remove_file(dir.join("LyricStatus.new"));
    // Fails, as it should, when anything else is in there.
    let _ = fs::remove_dir(dir);
    if starts(&exe) {
        set_start(&exe, false);
    }
    if !keep_data {
        forget(&config::folder());
    }
    let _ = fs::remove_file(start_menu());
    reg::remove_key(APPS);
    say(1., "Done");
    Ok(())
}

/// Deletes the settings, the saved lyrics and the links to covers, and nothing else that may be there.
fn forget(data: &Path) {
    let lyrics = data.join("lyrics");
    for f in fs::read_dir(&lyrics).into_iter().flatten().flatten() {
        if f.path().extension().is_some_and(|e| e == "lrc" || e == "tmp") {
            let _ = fs::remove_file(f.path());
        }
    }
    let _ = fs::remove_dir(lyrics);
    for f in ["settings.ini", "settings.tmp", "covers.txt", "covers.tmp"] {
        let _ = fs::remove_file(data.join(f));
    }
    let _ = fs::remove_dir(data);
}

/// A program cannot delete itself, so a copy in the temporary folder does it.
/// Returns the folder to clean once running as that copy.
pub fn uninstall_from_outside(args: &[String]) -> Option<PathBuf> {
    if let Some(d) = args.iter().find_map(|a| a.strip_prefix("--from=")) {
        return Some(d.into());
    }
    let me = me();
    // Only ever an installed copy: a portable one is just a file to delete.
    let dir = home()?;
    if !same(me.parent()?, &dir) {
        return Some(dir);
    }
    // In a folder of its own, where nobody else has put anything.
    let at = std::env::temp_dir().join(format!("Lyric Status {:x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    let copy = at.join("Uninstall.exe");
    let started = fs::create_dir(&at).and_then(|_| fs::read(&me)).and_then(|b| fs::write(&copy, &b)).and_then(|_| {
        unsafe { AllowSetForegroundWindow(u32::MAX) };
        Command::new(&copy).args(args).arg(format!("--from={}", dir.display())).current_dir(std::env::temp_dir()).spawn()
    });
    // Without a copy, everything but the program file itself can still go.
    if started.is_ok() { None } else { Some(dir) }
}

/// Installs or removes without showing anything. Returns the exit code.
pub fn quietly(args: &[String], uninstall_dir: Option<PathBuf>) -> i32 {
    let has = |s: &str| args.iter().any(|a| a == s);
    let result = match uninstall_dir {
        Some(d) => uninstall(&d, !has("--forget"), |_, _| {}),
        None => {
            let mut p = Plan::suggest();
            if let Some(d) = args.iter().find_map(|a| a.strip_prefix("--dir=")) {
                p.dir = d.into();
            }
            p.startup &= !has("--no-startup");
            install(&p, true, |_, _| {}).map(|_| ())
        }
    };
    result.is_err() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gets_its_own_folder() {
        let p = |s: &str| dir_in(s);
        assert_eq!(p(r"D:\Apps"), Some(r"D:\Apps\Lyric Status".into()));
        assert_eq!(p(r#" "D:\Apps\lyric status" "#), Some(r"D:\Apps\lyric status".into()));
        assert_eq!(p(r"D:\"), Some(r"D:\Lyric Status".into()));
        for bad in ["", "Apps", r"\Apps", "D:Apps", r"..\x"] {
            assert_eq!(p(bad), None, "{bad}");
        }
    }

    #[test]
    fn forgetting_leaves_other_files_alone() {
        let d = std::env::temp_dir().join("LyricStatus forget test");
        fs::create_dir_all(d.join("lyrics")).unwrap();
        for f in ["settings.ini", "covers.txt", "lyrics/a.lrc", "lyrics/mine.txt"] {
            fs::write(d.join(f), "x").unwrap();
        }
        forget(&d);
        assert!(!d.join("settings.ini").exists() && !d.join("covers.txt").exists() && !d.join("lyrics/a.lrc").exists());
        assert!(d.join("lyrics/mine.txt").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
