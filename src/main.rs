//! Lyric Status: shows the lyrics of the song you are playing on Discord.
#![windows_subsystem = "windows"]

mod app;
mod apple;
mod art;
mod card;
mod clip;
mod clock;
mod com;
mod config;
mod discord;
mod field;
mod float;
mod flow;
mod geom;
mod gfx;
mod http;
mod json;
mod list;
mod lrc;
mod lrclib;
mod matching;
mod media;
mod menu;
mod music;
mod note;
mod pixels;
mod plan;
mod reg;
mod screen;
mod secret;
mod setup;
mod sound;
mod store;
mod sync;
mod ui;
mod view;
mod win;
mod wizard;
mod words;

use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
    System::{Com::CoInitializeEx, LibraryLoader::*, Threading::CreateMutexW},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

/// True when this is the only running copy.
fn only_copy() -> bool {
    unsafe {
        let m = CreateMutexW(null(), 0, win::wide("Local\\LyricStatus").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(m);
            return false;
        }
        true // the handle is kept until the process ends
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |s: &str| args.iter().any(|a| a == s);
    unsafe {
        // Only Windows' own libraries, never one lying next to a download.
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(null(), 2); // for windows and the shell
    }
    if has("--apple-music") {
        // For finding out why shuffle and repeat are missing there.
        let _ = std::fs::write(std::env::temp_dir().join("lyric-status-apple-music.txt"), apple::describe());
        return;
    }
    // The installer, the program and the uninstaller are all this one file.
    let named_setup = std::env::current_exe().is_ok_and(|p| p.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup")));
    let removing = has("--uninstall");
    if removing || named_setup || has("--setup") {
        let from = if removing {
            let Some(d) = setup::uninstall_from_outside(&args) else { return };
            Some(d)
        } else {
            None
        };
        if has("--quiet") {
            std::process::exit(setup::quietly(&args, from));
        }
        return wizard::run(from);
    }
    if !only_copy() {
        // Already running: show its window instead.
        unsafe {
            let h = FindWindowW(win::wide(app::CLASS).as_ptr(), null());
            AllowSetForegroundWindow(u32::MAX);
            PostMessageW(h, app::WM_OPEN, 0, 0);
        }
        return;
    }
    app::run(!has("--tray"));
}
