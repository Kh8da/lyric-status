# Lyric Status

Lyric Status shows the lyrics of the song you are playing on your Discord profile, line by line. It's one small Windows program with its own window, and there's nothing else to install.

## Getting started

1. Run `LyricStatusSetup.exe` and press **Install**. You don't need administrator rights.
2. Open Discord on the same PC.
3. Play a song.

The app stays in the tray. Rest the mouse on its icon to see the current line, click it to open the window, or right-click it for the menu.

It works with any player that shows up in Windows' own media controls, including Spotify, Apple Music and music in your browser. The lyrics come from [LRCLib](https://lrclib.net). If a song has none, or the wrong ones, press the magnifying glass to pick others or paste your own.

## Two ways to show lyrics

**Activity** is the default. Your profile says "Listening to" and the line, sent through the Discord app on your PC. It needs no password or token.

**Custom status** puts the line in your own status text and needs your Discord token. Discord's rules forbid this kind of automation, and it can get your account banned. It's off unless you turn it on. When you pause the song or quit the app, your old status comes back.

## What it stores and sends

- Settings and lyrics are kept in `%APPDATA%\LyricStatus`.
- A token, if you add one, is encrypted by Windows for your account and only ever sent to discord.com.
- Song names go to LRCLib to find lyrics, and to Deezer to find the cover for your Discord activity. Videos and web pages that don't name an artist aren't looked up unless you search for them.

## Building it

You need Rust and the Visual Studio C++ build tools.

```
cargo build --release
```

The program is `target\release\LyricStatus.exe`. A copy whose name contains `setup` is the installer. `cargo test` runs the tests and saves pictures of every window in `target\look`.

Made by [Kh8da](https://kh8da.com). MIT License.
