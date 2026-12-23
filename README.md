<div align="center">

<img src="assets/kaze-icon.png" alt="Kaze icon" width="128">

# Kaze

**A native Windows notch and control hub that lives at the top edge of your screen.**

Collapsed, it is a tiny clock, battery and now-playing pill. Expanded, it is a glass control center with synced lyrics, weather, live stats, clipboard history, an app launcher, a drag-and-drop shelf, and more.

[![Release](https://img.shields.io/github/v/release/andrews257/Kaze?include_prereleases&label=release)](https://github.com/andrews257/Kaze/releases)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-0078D4)
![Built with](https://img.shields.io/badge/built%20with-Rust-orange)
![No Electron](https://img.shields.io/badge/no-Electron%20%2F%20WebView-brightgreen)

<br>

[![Download Kaze](https://img.shields.io/badge/Download%20for%20Windows-Latest%20Release-5CE0A8?style=for-the-badge&logo=windows&logoColor=black)](https://github.com/andrews257/Kaze/releases/latest)

</div>

> **v0.3.2 is out.** Bug reports and feedback are very welcome.

<div align="center">
<img src="docs/screenshots/lyrics-glass.png" alt="Kaze in Liquid Glass mode showing synced lyrics" width="820">
</div>

---

## Table of contents

- [Highlights](#highlights)
- [Screenshots](#screenshots)
- [Two looks](#two-looks)
- [Install](#install)
- [Features](#features)
- [Using Kaze](#using-kaze)
- [Settings and customization](#settings-and-customization)
- [Privacy and network use](#privacy-and-network-use)
- [Performance and architecture](#performance-and-architecture)
- [Build from source](#build-from-source)
- [Known limitations](#known-limitations)
- [Uninstall](#uninstall)

---

## Highlights

- **Fully native.** Written in Rust on Win32 with Direct2D and DirectWrite. No Electron, no WebView2, no browser engine.
- **Tiny.** The release executable is small and the installer is about 2.6 MB. Only a handful of crates (`serde`, `serde_json`, `semver`, `windows`, `windows-core`) are used.
- **Light on memory.** RAM use stayed under 80 MB in testing on the author's laptop.
- **Per-user install.** No admin rights and no UAC prompt. Statically linked, so no Visual C++ Redistributable is needed.
- **Two looks.** Liquid Glass (Windows Acrylic blur with layered dark glass) or pure OLED Black.
- **Minimal anonymous version count.** No usage tracking, crash reporting, or personal data. Kaze sends one anonymous install/update ping with only the version number. See [Privacy](#privacy-and-network-use) for every network call Kaze makes.

---

## Screenshots

**Collapsed**

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/pill-playing-glass.png" alt="Now Playing pill"><br><sub>Now Playing pill, with the current lyric line</sub></td>
    <td align="center"><img src="docs/screenshots/pill-idle.png" alt="Idle pill showing time and battery"><br><sub>Idle pill: time and battery</sub></td>
  </tr>
</table>

**Expanded**

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/stats.png" alt="Stats tab" width="480"><br><sub>Stats: live gauges, top apps and a speed test</sub></td>
    <td align="center"><img src="docs/screenshots/lyrics-glass-red.png" alt="Lyrics tab with a red accent from the album art" width="480"><br><sub>Lyrics: the accent and backdrop follow the album art</sub></td>
  </tr>
</table>

---

## Two looks

Switch between them any time in **Settings → Appearance**. In both, the accent color follows the album art while music is playing.

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/controls-glass.png" alt="Controls tab in Liquid Glass mode" width="480"><br><sub><b>Liquid Glass</b> (default): Acrylic blur and layered dark glass</sub></td>
    <td align="center"><img src="docs/screenshots/controls-oled.png" alt="Controls tab in OLED Black mode" width="480"><br><sub><b>OLED Black</b>: pure black, no blur or borders</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/lyrics-glass.png" alt="Lyrics tab in Liquid Glass mode" width="480"><br><sub>Lyrics in Liquid Glass</sub></td>
    <td align="center"><img src="docs/screenshots/lyrics-oled.png" alt="Lyrics tab in OLED Black mode" width="480"><br><sub>Lyrics in OLED Black</sub></td>
  </tr>
</table>

---

## Install

1. Download `Kaze-Setup-<version>.exe` from the [latest release](https://github.com/andrews257/Kaze/releases).
2. Run it. Kaze installs to `%LOCALAPPDATA%\Programs\Kaze` and does not need administrator rights.
3. Optionally tick the options to create a desktop shortcut and to launch Kaze when Windows starts.

> **SmartScreen warning:** Kaze's executables are not code-signed yet, so Windows SmartScreen or Defender may warn you on download or first launch. Choose **More info → Run anyway** if you trust the source. You can also [build it yourself](#build-from-source).

**Requirements:** Windows 10 or 11, x64. Windows 11 is recommended, since some visuals (rounded corners, Segoe UI Variable fonts) are Windows 11 features. Kaze falls back gracefully on Windows 10.

### Updating

Kaze checks GitHub Releases for stable versions on startup and every 12 hours (toggleable in **Settings → Updates**). Manual checks also include pre-releases. When an update is available, a badge appears on the Kaze logo in the expanded header and on **Updates** in Settings. The next time you expand the notch (waiting until you collapse if it is already open), Kaze shows a compact update card with **Install** and **Install later** buttons. Clicking **Install later** dismisses the badge until the next restart; clicking **Install** downloads and verifies the installer before closing Kaze to apply it. Nothing is installed without your click.

---

## Features

### Compact notch

- **Idle pill:** the time and, on devices with a battery, the percentage, a charging bolt and a mini battery bar. A small accent dot appears while a Focus timer is running or the Shelf holds items.
- **Battery banners:** the pill briefly expands when you plug in, unplug, reach 100%, or hit 20%, 15%, 10% and 5%.
- **Now Playing pill:** album art, track title (or the current lyric line), previous / play-pause / next buttons and a 5-bar reactive equalizer. Works with anything that reports to Windows media controls.
- Grows slightly on hover.

### Tabs

| Tab | What it does |
|---|---|
| **Controls** | Wi-Fi, Bluetooth and Audio pickers, Stay Awake, volume and brightness sliders, Night Light, Dark Mode, and a Now Playing card. |
| **Lyrics** | Synced lyrics with a reactive audio visualizer. Appears when lyrics mode is on. |
| **Today** | Clock and date, weather, week strip, focus timer and quick to-dos. |
| **Stats** | Live CPU, GPU and RAM gauges, top apps, and an on-demand speed test. |
| **Clipboard** | Searchable clipboard history for text, links and images. Opt-in. |
| **Apps** | Start Menu app launcher with search. |
| **Shelf** | A temporary drag-and-drop file shelf. |
| **Wallpaper** | Spring-animated 3D wallpaper wheel with import, drag-and-drop, and removal. |
| **Power** | Lock, Sleep, Restart and Shut down, each with a confirmation step. |

### Controls

- **Wi-Fi picker:** scan networks, see signal and security, connect to saved networks, and join Open, Enhanced Open, WPA, WPA2 and WPA3 Personal networks with a password. Enterprise and WEP networks hand off to Windows Settings.
- **Bluetooth picker:** see connected, paired and nearby devices, then pair, connect or disconnect.
- **Audio picker:** output and mic volume, mute, and switching the default input and output devices.
- **Brightness:** laptop panels and external monitors via WMI, LCD IOCTL or DDC/CI, with a `D1`/`D2` display selector on multi-monitor setups. Shows `N/A` where the hardware doesn't support it.
- **Night Light and Dark Mode** toggles.
- **Fluid glass styling** with spring-driven liquid slider fills and OLED-aware glass treatments across controls, progress bars, selection pills, and gauges.

### Lyrics

- Synced `.lrc` lyrics fetched from [LRCLIB](https://lrclib.net) for whatever is playing.
- **Two layouts:** *Stacked* (centered lyrics plus a compact player bar) and *Split* (album art and controls on the left, lyrics on the right).
- **Two backdrop styles:** *Aura* (soft drifting color pools) and *Silk* (continuous domain-warped fluid waves with wide Gaussian blur), rendered as a dithered `f32` mesh to prevent 8-bit banding. Switch in **Settings → Appearance**.
- A real-time audio visualizer using WASAPI loopback capture and a built-in FFT, driving the equalizer, reactive wavy progress bars, and the pulsing color backdrop derived from the album art.
- **Interactive playback:** seek with the progress bar (with drag preview), click any synced lyric line to jump to it, or scroll lyrics manually with a smooth return to the active line.
- **Per-track timing nudge** in 0.5 s steps (up to ±10 s), remembered for each track.
- Skipping tracks while in lyrics mode keeps the notch visible for 12 seconds while the next lyrics load.

### Today

- Weather from [Open-Meteo](https://open-meteo.com): temperature (click to switch °C / °F), conditions, feels-like and wind, with city search autocomplete, a reload sync animation, a last-updated timestamp, and an Open-Meteo attribution toggle. Refreshes every 30 minutes.
- Focus timer with a dedicated view, configurable multi-phase focus/break sessions, animated transitions for controls, presets and countdowns, break-mode colors across Liquid Glass and OLED Black, and an optional completion sound.
- To-dos saved locally.

### Stats

- CPU, GPU and RAM ring gauges with live temperatures, updated about once per second **only while the tab is open**.
- Top 5 apps by CPU or RAM, grouped by executable.
- A speed test (latency, download, upload) that runs only when you click **Run Test**.

### Clipboard

- **Off by default.** The first time you open the tab, Kaze asks before capturing anything.
- Captures text, links and images. Keeps up to 100 unpinned items. Pinned items are never trimmed.
- Search, filter by type, click to copy back, pin, delete, and clear unpinned items.

### Apps

- Scans your Start Menu shortcuts (noise like "uninstall" or "readme" is filtered out), loads icons lazily, and filters as you type.
- Press **Enter** to launch the top match.

### Shelf

- Drag files or folders onto Kaze and it jumps to the Shelf tab (or onto the **Wallpaper** tab to add images to the wheel).
- Multi-select items and drag them back out into Explorer, browsers or any other app. **Drag All** moves everything at once.
- Stores **paths only**. Files are never copied.

### Wallpaper

- Spring-animated 3D wallpaper wheel with looping navigation.
- Scans up to 60 images from your chosen folder, your current wallpaper's folder, `Pictures\Wallpapers`, `Pictures` and the Windows wallpaper folder.
- Pick a custom folder, import multiple images, drag-and-drop images to add them, remove items non-destructively from the list, and apply with one click.

### Power

- Lock, Sleep, Restart and Shut down, each behind an inline confirmation.
- Shows a live battery or AC power summary.

---

## Using Kaze

**Expand**
- Click the compact notch.
- Left-click the tray icon.
- Drag files onto the notch (opens the Shelf).

**Collapse**
- Click the chevron in the top-right.
- Click anywhere outside the panel.
- Press `Esc` while Kaze has keyboard focus.
- Left-click the tray icon.

**Quit:** right-click the tray icon → **Quit Kaze**.

**Tray menu:** Expand/Collapse, Customize & Settings, visibility mode (Smart / Always visible / Auto-hide), Monitor (Follow cursor & active monitor / Primary / pinned display), Launch on Windows startup, Quit.

### Visibility modes

| Mode | Behavior |
|---|---|
| **Smart** *(default)* | Visible on the desktop and over windowed apps. Hides for fullscreen apps and games, presentations, and maximized windows. |
| **Always visible** | Stays on top of everything, including fullscreen apps. |
| **Auto-hide** | Hidden until you move the cursor to the top-center of the screen. |

Kaze never auto-hides while expanded, while a battery banner is showing, or while lyrics mode is active.

> **Global hotkey:** press `Ctrl+Shift+Space` (default) from anywhere to expand or collapse Kaze. Change it to `Ctrl+Shift+K`, `Ctrl+Shift+U`, or `Off` in **Settings → Behavior**.

---

## Settings and customization

Open Settings from the gear icon or the tray menu.

- **Appearance** contains the *Top Notch* and *Floating Pill* postures, the *Liquid Glass* and *OLED Black* themes, the Glass Frost slider for Liquid Glass, the **Lyrics backdrop** toggle (*Aura* or *Silk*), and accent colors. Pick a preset, enter a custom `#RRGGBB` value, or use your wallpaper color.
- **Behavior** contains the Smart hide, Always visible, and Auto-hide modes, the live fullscreen detector, Windows startup toggle, lyric lookups toggle, focus timer completion sound toggle, global toggle hotkey, and multi-monitor placement (*Follow cursor & active monitor*, *Primary*, or pinned to a specific display).
- **Privacy** contains the weather master toggle, IP-based location (off by default), city search with autocomplete, and clipboard history. Use **Clear unpinned history** to keep pinned clips while removing the rest.
- **Feedback** lets you send bug reports, feedback, or feature requests and view replies (only when feedback delivery is configured in the build and you explicitly submit a report).
- **Updates** shows the installed version, lets you toggle automatic update checks, check manually, install a release, or postpone it.

| Preset | Color |
|---|---|
| Sage Mint (default) | `#5CE0A8` |
| Glacier Cyan | `#4DC8F0` |
| Warm Amber | `#F4B35E` |
| Coral Rose | `#F2727D` |
| Cobalt | `#5E9CFF` |
| Violet Dusk | `#A685F7` |
| Silver | `#D8DEE9` |

While media is playing, the accent follows the album art.

**Advanced:** the width of the auto-hide trigger zone (`hover_trigger_width`, default 340) can only be changed by editing `config.json`.

### Where your data lives

Everything is stored locally in `%APPDATA%\Kaze\`:

| File | Contents |
|---|---|
| `config.json` | App settings |
| `today.json` | To-dos, temperature unit, cached weather and location |
| `clipboard\` | Clipboard history and saved images |
| `shelf.json` | Paths of items on the Shelf |
| `timer.json` | Focus timer duration and remaining time |
| `lyric_offsets.json` | Per-track lyric timing nudges (max 500) |
| `wallpaper_folder.txt` | Your custom wallpaper folder |

Update installers are staged temporarily in `%TEMP%`, along with an updater log.

---

## Privacy and network use

Kaze has **no usage analytics, tracking, or crash reporting**. It sends only a single anonymous version ping on fresh install or update to count installs per version. All network traffic is HTTPS and happens only for the reasons below.

| Service | When | What is sent |
|---|---|---|
| **GitHub Releases** (`api.github.com`, `github.com`) | On startup, every 12 hours, and when you check manually. Downloads the installer only when you click Install. | A standard request for the release list. |
| **[LRCLIB](https://lrclib.net)** | Whenever media is playing, to fetch synced lyrics. | Track title, artist, album (if known) and duration. |
| **[Open-Meteo](https://open-meteo.com)** (forecast and geocoding) | Only if weather is enabled and a location is set. | Coordinates, or your manual city name. |
| **[ipwho.is](https://ipwho.is)** | Only if you turn on **Auto IP Location** (off by default). | Your IP address, as with any web request. |
| **Cloudflare** (`speed.cloudflare.com`, plus ping to `1.1.1.1` and `8.8.8.8`) | Only when you click **Run Test**. | Test traffic. |
| **Install / version counter** (Cloudflare Worker `/ping`) | Once on fresh install, and once when you update to a new version (never on regular launches). | Only `{ "event": "install", "version": "<ver>" }` or `{ "event": "update", "from": "<prev>", "to": "<ver>" }`. No IP addresses, usernames, device IDs, or timestamps are stored. |
| **Feedback relay** *(optional, build-time configured)* | Only when you explicitly click **Send** in **Settings → Feedback**. | Report type, your message, and app version. |

Everything else stays on your machine: settings, clipboard history (off by default), to-dos, shelf paths, app lists, system stats, the audio visualizer, lyric offsets, and Wi-Fi and Bluetooth control (handled through Windows APIs). Wi-Fi passwords you type are held only briefly in memory and wiped afterwards. Feedback reports are only sent when you explicitly submit them.

---

## Performance and architecture

- **Stack:** Rust (2021 edition) with Win32, Direct2D, DirectWrite, DWM/Acrylic, WIC, WASAPI, WinRT (media sessions, radios, Bluetooth), the WLAN API, PDH, OLE drag and drop, and WinINet.
- **Release profile:** size-optimized, LTO, single codegen unit, stripped, `panic = "abort"`, static CRT.
- **Single executable** with the icon and version info embedded. No sidecar DLLs or asset folders.
- **Memory:** stayed under 80 MB in testing on the author's laptop. Your numbers will vary with what you use.
- **Idle-friendly:** the UI thread sleeps when nothing is animating. Stats polling, icon extraction, wallpaper thumbnails and audio capture run only while the relevant tab or playback is active.

---

## Build from source

**Prerequisites**

- [Rust](https://rustup.rs) (stable, MSVC toolchain, `x86_64-pc-windows-msvc`)
- Visual Studio 2022 C++ Build Tools with the Windows 10/11 SDK
- [Inno Setup 6](https://jrsoftware.org/isinfo.php) (only for building the installer): `winget install --id JRSoftware.InnoSetup -e`

**Build the executable**

```powershell
cargo build --release --locked
```

The output is `target\release\kaze.exe`.

**Build the installer**

```powershell
.\installer\build_installer.ps1
```

The output is `dist\Kaze-Setup-<tag>.exe` and `dist\Kaze-Setup-<tag>.exe.sha256`.

---

## Known limitations

- Windows only, and x64 only.
- Executables are **unsigned**, so expect a SmartScreen warning. The built-in updater verifies the asset name, GitHub download URL, `MZ` header, and SHA-256 checksum (`.sha256`) before launching an update.
- Some features use undocumented Windows behavior and could break after a Windows update: the Acrylic blur, the Night Light toggle and default audio device switching.
- Brightness control depends on your display hardware.
- Wi-Fi networks using enterprise (802.1X), WEP or unknown security can't be joined inside Kaze.
- Pre-releases are included only when you check for updates manually.

---

## Uninstall

Use **Settings → Apps → Installed apps → Kaze**. This removes the program, shortcuts and the startup entry. Your data in `%APPDATA%\Kaze\` is kept. Delete that folder if you want a completely clean removal.

---

## License

MIT License. See [LICENSE](LICENSE).

---

<div align="center">

Made by [@andrews257](https://github.com/andrews257)

</div>
