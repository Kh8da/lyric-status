<p align="center"><img src="docs/hero.webp" width="900" alt="The Lyric Status window next to the card it puts on a Discord profile. The song is teeth by blair."></p>

<p align="center">
Lyric Status shows the lyrics of the song you are playing on your Discord profile, line by line.<br>
It's one small Windows program, about 1 MB, and there's nothing else to install.
</p>

<p align="center">
<a href="https://bunq.me/pouvid?description=Donate"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/donate-dark.svg"><img src="docs/donate-light.svg" width="148" height="46" alt="Donate"></picture></a>
</p>

## Word by word

<p align="center"><img src="docs/words.webp" width="900" alt="Words lighting up in the window as they are sung"></p>

Lines glide by with the song, and with **Word by word** on, each word lights up as it's sung. Some songs on LRCLib have exact times for every word. For the rest, the app works them out from the length of the words and the times of the lines, so expect it to be a little off here and there. This part is still in beta.

## Colours from the cover

<p align="center"><img src="docs/colours.webp" width="900" alt="The window in blue for teeth by blair and in dark red for Teeth (Interlude) by XXXTENTACION"></p>

The window takes its colours from the cover of the song, so it looks different with every album. You can turn that off in the settings.

## Sync lyrics yourself

<p align="center"><img src="docs/sync.webp" width="900" alt="’O sole mio by Enrico Caruso, first without times and then on the page for tapping along"></p>

Some lyrics come without times, so the app can show them but doesn't know which line is being sung. You can add the times by tapping along:

1. If the song has no lyrics yet, copy them from anywhere. Press the magnifying glass, then **Paste**.
2. Press **Sync with the song**. It starts again from the beginning if your player allows that.
3. Press Space as each line starts. To time every word, switch to **Word by word** first and press Space on each word.

Backspace takes back your last tap. If you stop halfway, your taps are kept and you can carry on later. To redo lyrics that already have times, right-click them and choose **Sync again by tapping**.

The result is an ordinary `.lrc` file in the app's `lyrics` folder, and the app uses it every time you play that song.

## Find other lyrics, change the settings

<p align="center"><img src="docs/pages.webp" width="900" alt="The search page and the settings"></p>

## Every feature

**On Discord**

- A card with the song, the current line, the album, the cover and a progress bar
- The current line next to your name in the member list, unless you've set a custom status
- Click the cover to open the song on Spotify. If no Spotify link turns up, it opens Deezer or Apple Music
- A **Get Lyric Status** button that other people see on your card
- Your custom status instead of the card, if you prefer (read the warning below first)
- The song title before each line of a custom status
- Clears when you pause, and you can turn that off
- Songs without lyrics can be shown too
- Lines that mix Persian or Arabic with English keep their words in the right order

**Lyrics**

- Found by themselves on [LRCLib](https://lrclib.net), with no account or API key
- Search by title, artist or a line you remember, and pick the version you want
- Paste your own, with or without times
- Word by word lighting (beta)
- Sync by tapping, per line or per word, with undo
- Lyrics without times still show in the window
- Everything is saved for each song, so it's there the next time
- Remove lyrics that don't belong, copy one line or all of them

**Player**

- Works with any player that shows up in Windows' own media controls, including Spotify, Apple Music and music in your browser
- Play, pause, next, previous, move along the timeline, change the volume or mute
- Right-click a line and choose **Play from here** to jump to it

Not every player allows all of that. Apple Music, for one, doesn't let other programs move the timeline.

**The app**

- Colours that follow the cover
- Lives in the tray. Rest the mouse on the icon to see the current line, click it to open the window, right-click it for the menu
- Right-click menus throughout the window
- Works from the keyboard too: Space plays and pauses, Ctrl+F searches, Esc goes back
- Follows Windows' setting for animations
- Starts with Windows if you want it to
- Its own installer, which also updates and removes the app, and doesn't need administrator rights

## Getting started

There's no ready-made download of this version yet, so you build it yourself. You need Rust and the Visual Studio C++ build tools.

```
git clone https://github.com/Kh8da/lyric-status.git
cd lyric-status
cargo build --release
```

1. Run `target\release\LyricStatus.exe`. To install it properly, copy it to `LyricStatusSetup.exe` and run that. A copy with `setup` in its name is the installer.
2. Open Discord on the same PC.
3. Play a song.

`cargo test` runs the tests and saves pictures of every window in `target\look`.

## Activity or custom status

**Activity** is the default. It's the card in the picture at the top, sent through the Discord app on your PC. It needs no password or token.

**Custom status** puts the line in your own status text and needs your Discord token. Discord's rules forbid this kind of automation, and it can get your account banned. It's off unless you turn it on. When you pause the song or quit the app, your old status comes back.

Discord only takes five changes every 20 seconds, so it can't follow single words. With **Word by word** on, it gets long, slow lines in pieces instead.

Songs without lyrics, or whose lyrics have no times, stay off your profile. Turn on **Show songs without lyrics** in the settings if you want them there anyway. Videos and web pages that don't name an artist still stay off.

## What it stores and sends

- Settings and lyrics are kept in `%APPDATA%\LyricStatus`.
- A token, if you add one, is encrypted by Windows for your account and only ever sent to discord.com.
- Song names go to LRCLib to find lyrics. For the Discord card they also go to Deezer, then Apple, to find the cover, and to ListenBrainz to find the Spotify link.
- Videos and web pages that don't name an artist aren't looked up unless you search for them.

## The old version

Version 1 ran on Node.js and opened in the browser. It's still here under the [v1.0.0 tag](https://github.com/Kh8da/lyric-status/tree/v1.0.0).

<p align="center">
<a href="https://bunq.me/pouvid?description=Donate"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/donate-dark.svg"><img src="docs/donate-light.svg" width="148" height="46" alt="Donate"></picture></a>
</p>

<p align="center">Made by <a href="https://kh8da.com">Kh8da</a>. MIT License. The songs and covers in the pictures belong to their owners.</p>
