# Lyric Status

Lyric Status shows the lyrics of the song you are playing on your Discord profile, line by line. It's one small Windows program with its own window, and there's nothing else to install.

## Getting started

1. Run `LyricStatusSetup.exe` and press **Install**. You don't need administrator rights.
2. Open Discord on the same PC.
3. Play a song.

The app stays in the tray. Rest the mouse on its icon to see the current line, click it to open the window, or right-click it for the menu.

It works with any player that shows up in Windows' own media controls, including Spotify, Apple Music and music in your browser. The lyrics come from [LRCLib](https://lrclib.net). If a song has none, or the wrong ones, press the magnifying glass to pick others or paste your own.

You can also play, pause, skip, jump around in the song and change the player's volume from the window. Not every player allows all of that. Apple Music, for one, doesn't let other programs move the timeline.

## Two ways to show lyrics

**Activity** is the default. Your profile gets a card with the song, the current line, the album and the cover, sent through the Discord app on your PC. It needs no password or token. Next to your name, Discord shows the line too, unless you've set a custom status.

**Custom status** puts the line in your own status text and needs your Discord token. Discord's rules forbid this kind of automation, and it can get your account banned. It's off unless you turn it on. When you pause the song or quit the app, your old status comes back.

Songs without lyrics, or whose lyrics have no times, stay off your profile. Turn on **Show songs without lyrics** in the settings if you want them there anyway. Videos and web pages that don't name an artist still stay off.

## Syncing lyrics yourself

Some lyrics come without times, so the app can show them but doesn't know which line is being sung. You can add the times by tapping along:

1. If the song has no lyrics yet, copy them from anywhere. Press the magnifying glass, then **Paste**.
2. Press **Sync with the song**. It starts again from the beginning if your player allows that.
3. Press Space as each line starts. To time every word, switch to **Word by word** first and press Space on each word.

Backspace takes back your last tap. If you stop halfway, your taps are kept and you can carry on later. To redo lyrics that already have times, right-click them and choose **Sync again by tapping**.

The result is an ordinary `.lrc` file in the app's `lyrics` folder, and the app uses it every time you play that song.

## Word by word (beta)

Turn this on in the settings to light up each word as it's sung. Some songs on LRCLib have exact times for every word. For the rest, the app works them out from the length of the words and the times of the lines, so expect it to be a little off here and there.

Discord only takes five changes every 20 seconds, so it can't follow single words. It gets long, slow lines in pieces instead.

## What it stores and sends

- Settings and lyrics are kept in `%APPDATA%\LyricStatus`.
- A token, if you add one, is encrypted by Windows for your account and only ever sent to discord.com.
- Song names go to LRCLib to find lyrics, and to Deezer, then Apple, to find the cover for your Discord activity. Videos and web pages that don't name an artist aren't looked up unless you search for them.

## Building it

You need Rust and the Visual Studio C++ build tools.

```
cargo build --release
```

The program is `target\release\LyricStatus.exe`. A copy whose name contains `setup` is the installer. `cargo test` runs the tests and saves pictures of every window in `target\look`.

Made by [Kh8da](https://kh8da.com). MIT License.
