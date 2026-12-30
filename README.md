<div align="center">

<img src="https://capsule-render.vercel.app/api?type=waving&color=1DB954&height=160&section=header&text=Lyric%20Status&fontSize=42&fontColor=ffffff&fontAlignY=38&desc=Live%20song%20lyrics%20→%20your%20Discord%20custom%20status&descAlignY=58&descSize=16&descColor=aaaaaa" width="100%"/>

<br/>

[![Node.js](https://img.shields.io/badge/Node.js-18%2B-1DB954?style=for-the-badge&logo=node.js&logoColor=white)](https://nodejs.org)
[![.NET](https://img.shields.io/badge/.NET-8.0-512BD4?style=for-the-badge&logo=dotnet&logoColor=white)](https://dotnet.microsoft.com/download)
[![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://www.microsoft.com/windows)
[![Discord](https://img.shields.io/badge/Discord-Status-5865F2?style=for-the-badge&logo=discord&logoColor=white)](https://discord.com)

<br/>

**Lyric Status** sees what you're playing through Windows, finds the time-synced lyrics, and sets each line as your Discord custom status while the song plays. You only need to paste in your Discord token. There's no Spotify API key or extra account to set up.

<br/>

</div>

## Features

- Works with Spotify, browsers, VLC or any other media player, without API keys. It reads the current track from Windows Media Transport Controls (SMTC).
- Finds lyrics by itself. It searches [LRCLib](https://lrclib.net) by artist and song title and picks the best synced match.
- If it picks the wrong lyrics, you can search LRCLib yourself or paste your own in LRC format.
- Each line goes to your Discord custom status as it plays, accurate to about 100 ms.
- A green and black dashboard at `http://127.0.0.1:3030` shows the current track, live lyric, progress bar and settings.
- You can turn the lyric status on or off, clear it when you pause, and put the song title in front of each line.

## Preview

The dashboard in a browser while Spotify is playing:

<img width="1914" height="939" alt="image" src="https://github.com/user-attachments/assets/65f3ec77-2987-49d1-91cf-214ab76c495a" />


## Requirements

| Tool | Version | Link |
|---|---|---|
| Windows | 10 or 11 | |
| Node.js | 18 or newer | [nodejs.org](https://nodejs.org) |
| .NET SDK | 8.0 | [dotnet.microsoft.com](https://dotnet.microsoft.com/download) |

## Setup

### 1. Clone the repo

```bash
git clone https://github.com/Kh8da/lyric-status.git
cd lyric-status
```

### 2. Double-click `start.bat`

The batch file will:
- Check that Node.js is installed
- Install the npm dependencies
- Build the C# track helper (`get-track.exe`)
- Start the server and open `http://127.0.0.1:3030` in your browser

### 3. Add your Discord token

Open the dashboard → **Settings** tab → paste your Discord user token → **Save token**.

<details>
<summary><b>How to find your Discord token</b></summary>

<br/>

First method:

1. Open Discord in your browser or desktop app
2. Press **F12** to open DevTools
3. Go to the **Network** tab
4. Filter by `science`
5. Click any request → **Headers** → copy the value next to `Authorization`

Second method:

1. Open Discord in your browser
2. Press **F12** to open DevTools
3. Go to the **Application** tab
4. Open local storage and select https://discord.com
5. Scroll down till you find **token**
6. Copy the value

> ⚠️ **Your token works like the password to your account. Never share it or paste it anywhere except this app.** It's stored on your PC in `.config.json` and only ever sent to `discord.com`.

</details>

## Lyrics

When a new song starts, Lyric Status runs three LRCLib searches at once with the artist and track title, scores all the results, and uses the best synced match.

If it gets the wrong one, go to the **Lyrics** tab in the dashboard:

| Option | What it does |
|---|---|
| **Search** | Search LRCLib for anything, look through the scored results and click "Use this" |
| **Manual editor** | Paste LRC-format lyrics with timestamps (`[0:12.34] Line text`) or plain text (auto-spaced 3s apart) |

Lyrics are saved in `.lyrics.json` on your PC and reused the next time you play the song.

## Settings

| Setting | Default | Description |
|---|---|---|
| Lyric status | On | Push each lyric line to your Discord custom status |
| Clear on pause | On | Remove the Discord status when playback pauses |
| Title prefix | Off | Prefix each line with `♪ Song Title — ` |

## File structure

```
lyric-status/
├── src/
│   └── server.js           ← Node.js backend (track polling, lyrics, Discord)
├── public/
│   ├── index.html          ← Dashboard UI
│   ├── app.css             ← Styles (green & black theme)
│   └── app.js              ← Frontend logic
├── track-helper/           ← Built .exe lives here after first run
├── get-track.cs            ← C# source — reads SMTC track info
├── get-track.csproj        ← .NET project file
├── start.bat               ← One-click launcher (run this)
├── package.json
├── .config.json            ← Auto-created — stores your token & settings
└── .lyrics.json            ← Auto-created — lyrics cache
```

## FAQ

**Does it work with Spotify Free?**
Yes. It reads the track from Windows, not from Spotify's API, so it doesn't matter which Spotify plan you have.

**Does it work with YouTube / browsers?**
Yes. Any media player that registers with Windows SMTC works, such as Spotify, Chrome, Edge, Firefox, VLC and foobar2000.

**Will Discord ban me for using a user token?**
Using a user token for automation is against Discord's ToS. This tool only updates your custom status, with a single PATCH request per lyric line, which is the same thing you'd do manually. Use it at your own discretion.

**Lyrics are wrong / not loading?**
Go to the **Lyrics** tab and use the search box to find the correct LRCLib entry, or paste your own LRC file in the manual editor.

**How do I run it on startup?**
Press `Win + R`, type `shell:startup`, press Enter, then copy a shortcut to `start.bat` into that folder.

## Manual build (if `start.bat` doesn't work)

```bat
:: Install dependencies
npm install

:: Build the track helper
dotnet build get-track.csproj -c Release -o track-helper

:: Start the server
node src/server.js
```

Then open `http://127.0.0.1:3030`.

<div align="center">

Made by **[kh8da](https://guns.lol/Pxrsa)**

</div>
