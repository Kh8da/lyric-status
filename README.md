<h1 align="center">Lyric Status: live song lyrics on your Discord profile</h1>

<p align="center"><img src="docs/hero.webp" width="900" alt="Lyric Status: play a song and your friends read along on Discord. The app window shows teeth by blair, next to the Discord card with the same line."></p>

**Lyric Status is a free Windows app that shows the lyrics of the song you're playing on your Discord profile, line by line as it's sung.** It works with Spotify, Apple Music, music in your browser and any other player that shows up in Windows' media controls. It doesn't need a Discord token, a Spotify API key or an account. The whole app is one file of about 1 MB, written in Rust.

<p align="center">
<a href="https://github.com/Kh8da/lyric-status/releases/latest/download/LyricStatusSetup.exe"><b>Download for Windows</b></a> &nbsp;·&nbsp; <a href="#every-feature"><b>Every feature</b></a> &nbsp;·&nbsp; <a href="#questions-and-answers"><b>Questions and answers</b></a> &nbsp;·&nbsp; <a href="#what-it-stores-and-sends"><b>Privacy</b></a>
</p>

<p align="center">
<a href="https://bunq.me/pouvid?description=Donate"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/donate-dark.svg"><img src="docs/donate-light.svg" width="148" height="46" alt="Donate"></picture></a>
</p>

<p align="center"><img src="docs/words.webp" width="900" alt="Lights up word by word: each word of the lyrics shines the moment it is sung"></p>

With **Word by word** on, the words in the window light up one after another, like on a karaoke screen. Some songs on LRCLib have exact times for every word. For the rest, the app works them out from the length of the words and the times of the lines, so expect it to be a little off here and there. This part is still in beta, and it's off until you turn it on in the settings.

<p align="center"><img src="docs/player.webp" width="900" alt="Your player, right here: opening the volume, turning on shuffle, skipping to the next song and turning on repeat in Lyric Status"></p>

The buttons under the lyrics control the player you already use, such as Spotify, Apple Music or your browser. Rest the mouse on the speaker to open the volume, and drag the timeline to move along the song. The app only shows the buttons that work with your player.

<p align="center"><img src="docs/lines.webp" width="900" alt="Jump to any line: a click on a line of the lyrics moves the song there"></p>

Missed a line, or want to hear one again? Click it. Lines light up under the mouse, so you can see which one you're about to play. Apple Music only jumps to whole seconds, so there it can start slightly before or after the line.

<p align="center"><img src="docs/click.webp" width="900" alt="Click the cover, hear the song: a click on the cover in the Discord card opens the song"></p>

People who see your card can click the cover to open the song. The app looks for it on Spotify first. If no Spotify link turns up, the cover opens the song on Deezer or Apple Music.

<p align="center"><img src="docs/colours.webp" width="900" alt="Every cover sets the mood: the window changes from blue to red as the next song starts"></p>

The window takes its colours from the cover, so it looks different with every album. When the next song starts, they fade over. You can turn that off in the settings.

<p align="center"><img src="docs/sync.webp" width="900" alt="No times? Tap along. Pressing Space as each line of ’O sole mio starts gives the lyrics their times"></p>

Some lyrics come without times, so the app can show them but doesn't know which line is being sung. You can add the times by tapping along:

1. If the song has no lyrics yet, copy them from anywhere. Press the magnifying glass, then **Paste**.
2. Press **Sync with the song**. It starts again from the beginning if your player allows that.
3. Press Space as each line starts. To time every word, switch to **Word by word** first and press Space on each word.

Backspace takes back your last tap. If you stop halfway, your taps are kept and you can carry on later. To redo lyrics that already have times, right-click them and choose **Sync again by tapping**. The result is an ordinary `.lrc` file in the app's `lyrics` folder, and the app uses it every time you play that song.

<p align="center"><img src="docs/find.webp" width="900" alt="Wrong lyrics? Pick others: the search page and the settings of Lyric Status"></p>

If the app picked the wrong version, press the magnifying glass. You can search by title, artist or a line you remember, and each result says whether it has times. Your choice is saved for that song.

## Every feature

**On Discord**

- A card (Discord calls it an activity, or Rich Presence) with the song, the current line, the album, the cover and a progress bar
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
- Play, pause, next, previous, shuffle and repeat, right on the player itself
- Shuffle, repeat and the timeline work in Apple Music for Windows too
- Drag the timeline to move along the song
- Rest the mouse on the speaker to open the volume, click it to mute, or turn the wheel over it
- Click a line to jump to it

- Only follows music. Videos and random sounds from websites stay out

Not every player allows all of that, and the app only shows the buttons that work.

**The app**

- Colours that follow the cover
- Lives in the tray. Rest the mouse on the icon to see the current line, click it to open the window, right-click it for the menu
- Right-click menus throughout the window
- Works from the keyboard too: Space plays and pauses, Ctrl+F searches, Esc goes back
- Follows Windows' setting for animations
- Starts with Windows if you want it to
- Its own installer, which also updates and removes the app, and doesn't need administrator rights

## Getting started

Lyric Status is made for Windows 10 and 11, 64-bit, and needs the Discord app on the same PC.

1. Download [LyricStatusSetup.exe](https://github.com/Kh8da/lyric-status/releases/latest/download/LyricStatusSetup.exe) (about 1 MB) and run it. It doesn't need administrator rights.
2. Open Discord on the same PC.
3. Play a song.

The file isn't signed, so Windows may say "Windows protected your PC" the first time. Press **More info**, then **Run anyway**.

To use it without installing, download [LyricStatus.exe](https://github.com/Kh8da/lyric-status/releases/latest/download/LyricStatus.exe) instead and run that.

### Build it yourself

You need Rust and the Visual Studio C++ build tools.

```
git clone https://github.com/Kh8da/lyric-status.git
cd lyric-status
cargo build --release
```

The app is `target\release\LyricStatus.exe`. A copy with `setup` in its name is the installer. `cargo test` runs the tests and saves pictures of every window in `target\look`.

## Questions and answers

### How do I show song lyrics on my Discord profile?

Install Lyric Status, open the Discord app on the same PC and play a song. The app finds the lyrics by itself and puts the current line on your profile. There's nothing to set up.

### Which music players does it work with?

Any player that shows up in Windows' own media controls. That includes Spotify, Apple Music and music in your browser. Videos and random sounds from websites stay out: something in your browser only counts when Deezer, Apple or LRCLib knows it as a song. It reads the song from Windows and not from Spotify's API, so your Spotify plan doesn't matter.

### Do I need my Discord token?

No. The card on your profile goes through the Discord app on your PC, the same way games show what you're playing. Only the optional **Custom status** needs a token, and it's off by default.

### Can it get my Discord account banned?

The card uses the feature Discord made for this. The optional **Custom status** is different: Discord's rules forbid automating your account with a token, and it can get you banned. The app warns you before you turn it on.

### Why don't I see shuffle and repeat?

Your player doesn't let other apps control them, and the buttons appear by themselves with a player that does.

### Do shuffle and repeat work with Apple Music on Windows?

Yes. Apple Music doesn't offer those two or its timeline to other apps, so Lyric Status finds them in Apple Music's window and presses them there, without bringing it to the front. It uses the same Windows feature as screen readers. If the buttons are missing, open Apple Music's window once.

### Where do the lyrics come from?

From [LRCLib](https://lrclib.net), a free and open lyrics library. If a song isn't there, you can paste the lyrics and sync them yourself.

### Why does my song have no lyrics?

LRCLib may not have it, or may know it under another name. Press the magnifying glass and search for it with fewer words, or paste your own.

### Is it free?

Yes. It's open source under the MIT License, and there are no ads. If you like it, you can donate any amount you want.

### Does it work on Mac or Linux?

No, only on Windows.

## Activity or custom status

**Activity** is the default. It's the card in the picture at the top, sent through the Discord app on your PC. It needs no password or token.

**Custom status** puts the line in your own status text and needs your Discord token. Discord's rules forbid this kind of automation, and it can get your account banned. It's off unless you turn it on. When you pause the song or quit the app, your old status comes back.

Discord only takes five changes every 20 seconds. When lines come faster than that, the second one goes in the row below, where the album usually is, so none is left out. The limit is also why Discord can't follow single words. With **Word by word** on, it gets long, slow lines in pieces instead.

Songs without lyrics, or whose lyrics have no times, stay off your profile. Turn on **Show songs without lyrics** in the settings if you want them there anyway. Videos and web pages that aren't songs still stay off.

## What it stores and sends

- Settings, lyrics and links to covers are kept in `%APPDATA%\LyricStatus`.
- A token, if you add one, is encrypted by Windows for your account and only ever sent to discord.com.
- Song names go to LRCLib to find lyrics. For the Discord card they also go to Deezer and Apple to find the cover, and to ListenBrainz to find the Spotify link.
- When something plays in your browser and names an artist, its title goes to Deezer, Apple and LRCLib to check that it's a song. Pages that don't name an artist aren't looked up.

## The old version

Version 1 ran on Node.js and opened in the browser. It's still here under the [v1.0.0 tag](https://github.com/Kh8da/lyric-status/tree/v1.0.0).

## More from Kh8da

- [Snap](https://github.com/Kh8da/Snap): a tiny screenshot tool for Windows
- [unhidden](https://github.com/Kh8da/unhidden): switch to any Steam account saved on your PC, including the ones Steam hides
- [BestMessageLogger](https://github.com/Kh8da/BestMessageLogger): a Vencord plugin that shows deleted and edited Discord messages

<p align="center">
<a href="https://bunq.me/pouvid?description=Donate"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/donate-dark.svg"><img src="docs/donate-light.svg" width="148" height="46" alt="Donate"></picture></a>
</p>

<p align="center">Made by <a href="https://kh8da.com">Kh8da</a>. MIT License. The songs and covers in the pictures belong to their owners.<br>Not affiliated with Discord, Spotify, Apple or Deezer.</p>
