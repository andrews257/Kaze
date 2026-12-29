<div align="center">

<img src="assets/kaze-icon.png" alt="Kaze icon" width="128">

# Kaze

**A native Windows notch and control hub that lives at the top edge of your screen.**

Collapsed, it is a tiny clock, battery, now-playing, focus-countdown, or live-agent pill, with quick feedback for brightness and volume adjustments. Expanded, it is a native control center with synced lyrics, weather, live stats, clipboard history, an app launcher, a drag-and-drop shelf, a 3D wallpaper wheel, and live coding-agent monitoring.

[![Release](https://img.shields.io/github/v/release/andrews257/Kaze?include_prereleases&label=release)](https://github.com/andrews257/Kaze/releases)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-0078D4)
![Built with](https://img.shields.io/badge/built%20with-Rust-orange)
![No Electron](https://img.shields.io/badge/no-Electron%20%2F%20WebView-brightgreen)
[![Microsoft Store](https://img.shields.io/badge/Microsoft%20Store-Available-0078D4?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyMSAyMSI%2BPHBhdGggZmlsbD0iI2YyNTAyMiIgZD0iTTEgMWg5djlIMXoiLz48cGF0aCBmaWxsPSIjN2ZiYTAwIiBkPSJNMTEgMWg5djloLTl6Ii8%2BPHBhdGggZmlsbD0iIzAwYTRlZiIgZD0iTTEgMTFoOXY5SDF6Ii8%2BPHBhdGggZmlsbD0iI2ZmYjkwMCIgZD0iTTExIDExaDl2OWgtOXoiLz48L3N2Zz4%3D)](https://apps.microsoft.com/detail/9MWZGCNFKLJJ)

<br>

[![Download from GitHub](https://img.shields.io/badge/Download%20from-GitHub%20(Recommended)-5CE0A8?style=for-the-badge&logo=github&logoColor=black)](https://github.com/andrews257/Kaze/releases/latest) &nbsp; [![Get it from Microsoft](https://img.shields.io/badge/Get%20it%20from-Microsoft%20Store-2B2B2B?style=for-the-badge&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyMSAyMSI%2BPHBhdGggZmlsbD0iI2YyNTAyMiIgZD0iTTEgMWg5djlIMXoiLz48cGF0aCBmaWxsPSIjN2ZiYTAwIiBkPSJNMTEgMWg5djloLTl6Ii8%2BPHBhdGggZmlsbD0iIzAwYTRlZiIgZD0iTTEgMTFoOXY5SDF6Ii8%2BPHBhdGggZmlsbD0iI2ZmYjkwMCIgZD0iTTExIDExaDl2OWgtOXoiLz48L3N2Zz4%3D)](https://apps.microsoft.com/detail/9MWZGCNFKLJJ)

<sub><b>GitHub</b> is recommended for faster updates and in-app update prompts &nbsp;·&nbsp; <b>Microsoft Store</b> is available for automatic background updates with no SmartScreen prompt &nbsp;·&nbsp; <a href="https://github.com/andrews257/Kaze/releases/latest">Release notes</a></sub>

<p>
  <img src="docs/blobs/antigravity.svg" alt="Antigravity blob" width="32" title="Antigravity">
  <img src="docs/blobs/happy.svg" alt="Happy Claude blob" width="32" title="Claude">
  <img src="docs/blobs/working.svg" alt="Working Codex blob" width="32" title="Codex">
  <img src="docs/blobs/cursor.svg" alt="Cursor blob" width="32" title="Cursor">
  <img src="docs/blobs/gemini.svg" alt="Gemini blob" width="32" title="Gemini">
  <img src="docs/blobs/copilot.svg" alt="Copilot blob" width="32" title="Copilot">
  <img src="docs/blobs/windsurf.svg" alt="Windsurf blob" width="32" title="Windsurf">
  <img src="docs/blobs/terminal.svg" alt="Terminal blob" width="32" title="Terminal">
  <img src="docs/blobs/sleeping.svg" alt="Sleeping Kaze blob" width="32" title="All quiet">
</p>

</div>

> **v0.4.1** adds click-and-hold drag placement along the top edge and corners with magnetic center snapping, a redesigned **Today → Live** dashboard for coding agents, session-aware approval cards, adaptive telemetry and timeline **Details**, hoverable rate-limit reset tooltips, spring-driven transitions, and 1-click **Settings → Integrations** — alongside everything Kaze already does. Every bug report and suggestion is welcome, even the smallest one.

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
  - [Live agent monitoring](#live-agent-monitoring)
- [Using Kaze](#using-kaze)
  - [Adjustment shortcuts](#adjustment-shortcuts)
- [Settings and customization](#settings-and-customization)
- [Privacy and network use](#privacy-and-network-use)
- [Performance and architecture](#performance-and-architecture)
- [Build from source](#build-from-source)
- [Known limitations](#known-limitations)
- [Uninstall](#uninstall)

---

## Highlights

- **Fully native.** Written in Rust on Win32 with Direct2D and DirectWrite. No Electron, no WebView2, no browser engine.
- **Tiny.** The v0.4.1 executable is about **2.2 MB** and its installer is about **2.9 MB**. The main dependencies are `serde`, `serde_json`, `semver`, `windows`, and `windows-core`.
- **Fluid, spring-driven motion.** Curved damped harmonic springs, tactile hover/press feedback, stretchy selection pills, eased gauges and rings, and reactive audio visuals across the notch and expanded hub.
- **Light on memory.** Lazy thumbnail loading, shared image data, bounded caches, ambient pacing for idle blobs, and releasing expanded-panel graphics resources when returning to the compact notch.
- **Per-user install.** No admin rights and no UAC prompt. Statically linked, so no Visual C++ Redistributable is needed.
- **Two looks.** Liquid Glass (Windows Acrylic blur with layered dark glass) or OLED Black (a pure-black shell with subdued controls).
- **Optional agent monitoring.** Today › Live tracks active coding sessions, approvals, available telemetry, and recent events for agents you connect in **Settings › Integrations**.
- **Minimal anonymous version count.** No usage tracking or crash reporting. Kaze sends a one-time anonymous install/update ping with version information. See [Privacy](#privacy-and-network-use) for network requests, including optional feedback.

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

<table>
  <tr>
    <td>
      Switch between them any time in <b>Settings → Appearance</b>. In both, the accent color follows available album art while a media session is active, including when paused. Otherwise, Kaze uses the wallpaper accent if enabled or your selected color.
    </td>
    <td width="58" align="center"><img src="docs/blobs/cursor.svg" alt="Cursor blob" width="42"></td>
  </tr>
</table>

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/controls-glass.png" alt="Controls tab in Liquid Glass mode" width="480"><br><sub><b>Liquid Glass</b> (default): Acrylic blur and layered dark glass</sub></td>
    <td align="center"><img src="docs/screenshots/controls-oled.png" alt="Controls tab in OLED Black mode" width="480"><br><sub><b>OLED Black</b>: pure-black shell, no Acrylic blur, with subdued controls</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/lyrics-glass.png" alt="Lyrics tab in Liquid Glass mode" width="480"><br><sub>Lyrics in Liquid Glass</sub></td>
    <td align="center"><img src="docs/screenshots/lyrics-oled.png" alt="Lyrics tab in OLED Black mode" width="480"><br><sub>Lyrics in OLED Black</sub></td>
  </tr>
</table>

---

## Install

### Direct installer — GitHub Releases *(recommended)*

Recommended for **faster updates** (releases go live immediately with in-app update notifications).

1. Download the Windows installer from the [latest release](https://github.com/andrews257/Kaze/releases/latest).
2. Run it. Kaze installs to `%LOCALAPPDATA%\Programs\Kaze` and does not need administrator rights.
3. Optionally tick the options to create a desktop shortcut and to launch Kaze when Windows starts.

### Microsoft Store

<a href="https://apps.microsoft.com/detail/9MWZGCNFKLJJ"><img src="https://get.microsoft.com/images/en-us%20dark.svg" width="180" alt="Get it from Microsoft"></a>

Install [Kaze for Desktop from the Microsoft Store](https://apps.microsoft.com/detail/9MWZGCNFKLJJ) if you prefer a verified install with no SmartScreen prompt and automatic background updates. Updates arrive slightly later than GitHub due to Store certification, and checking for updates in **Settings → Updates** opens the Store page directly.

> **SmartScreen warning:** Unsigned Kaze executables may trigger Windows SmartScreen or Defender on download or first launch. Choose **More info → Run anyway** if you trust the source. You can also [build it yourself](#build-from-source).

**Requirements:** Windows 10 or 11, x64. Windows 11 is recommended, since some visuals (rounded corners, Segoe UI Variable fonts) are Windows 11 features. Kaze falls back gracefully on Windows 10.

### Updating

Kaze checks GitHub Releases for stable versions on startup and every 12 hours (toggleable in **Settings → Updates**). Manual checks also include pre-releases. When an update is available, a badge appears on the Kaze logo in the expanded header and on **Updates** in Settings. The next time you expand the notch (waiting until you collapse if it is already open), Kaze shows a compact update card with **Install** and **Install later** buttons. Clicking **Install later** dismisses the badge until the next restart; clicking **Install** downloads and verifies the installer before closing Kaze to apply it. Nothing is installed without your click.

After updating, a one-time **What's new** card greets you on the next expansion — and you can revisit it anytime via **Settings → Updates → What's new**.

---

## Features

### Compact notch

<table>
  <tr>
    <td>
      <ul>
        <li><b>Idle pill</b> shows the time and, on devices with a battery, the percentage, charging bolt and mini battery bar. A small status dot indicates Shelf items or an unread developer reply.</li>
        <li><b>Battery banners:</b> the pill briefly expands when you plug in, unplug, reach 100%, or hit 20%, 15%, 10% and 5%.</li>
        <li><b>Now Playing pill</b> shows album art, track title (or the current lyric line), previous / play-pause / next buttons, and a 5-bar reactive equalizer. Works with apps that expose a Windows media session. The compact Lyrics button switches between the track title and synced lyrics when available.</li>
        <li><b>Focus &amp; live-agent pages</b> show the running <i>or paused</i> focus/break countdown (only clearing on reset or completion) and active coding-agent sessions. Scroll on the compact notch to cycle pages using an <b>iOS-style 5-dot sliding indicator</b> with faded overflow edge dots.</li>
        <li><b>Approval banners</b> surface pending agent permissions directly in the notch so you can allow or deny without leaving your window.</li>
        <li><b>Adjustment feedback</b> briefly shows the brightness or volume level when you use the keyboard or trackpad shortcuts, even when the notch would otherwise be hidden.</li>
        <li><b>Click &amp; hold to drag anywhere:</b> hold the compact notch or floating pill to move it along the top edge or into the left/right corners, with magnetic center snapping and a subtle centerline cue.</li>
        <li>Grows slightly on hover.</li>
      </ul>
    </td>
    <td width="58" align="center" valign="middle"><img src="docs/blobs/copilot.svg" alt="Copilot blob" width="44"></td>
  </tr>
</table>

### Tabs

| Tab | What it does |
|---|---|
| **Controls** | Wi-Fi, Bluetooth and Audio pickers, Stay Awake with a screen-on option, volume and brightness sliders, Night Light, Dark Mode, and a Now Playing card. |
| **Lyrics** | Synced lyrics with a reactive audio visualizer. Available whenever a media session is active, independently of compact lyrics mode. |
| **Today** | Clock and date, weather, week strip, focus timer, quick to-dos, and the **Live** coding-agent dashboard. |
| **Stats** | Live CPU, GPU and RAM gauges, top apps, and an on-demand speed test. |
| **Clipboard** | Searchable clipboard history for text, links and images. Opt-in. |
| **Apps** | Start Menu app launcher with search. |
| **Shelf** | A temporary drag-and-drop file shelf. |
| **Wallpaper** | Spring-animated 3D wallpaper wheel with import, drag-and-drop, and removal. |
| **Power** | Lock, Sleep, Restart and Shut down, each with a confirmation step. |

### Controls

- **Wi-Fi picker** scans networks, shows signal and security, connects to saved networks, and lets you join Open, Enhanced Open, WPA, WPA2 and WPA3 Personal networks, entering a password when needed. Enterprise and WEP networks hand off to Windows Settings.
- **Bluetooth picker:** see connected, paired and nearby devices, then pair, connect or disconnect.
- **Audio picker** has separate, independently scrollable output and microphone columns, animated active-device highlights, horizontal level sliders, mute controls, and default-device switching. The microphone column includes a live input meter when available.
- **Brightness** supports laptop panels and compatible external monitors via WMI, LCD IOCTL or DDC/CI, with a D1 / D2 display selector when multiple supported monitors are connected. Shows `N/A` where the hardware does not support control.
- **Scrollable sliders** let you adjust volume, mic, and brightness with your scroll wheel or trackpad right over the sliders.
- **Keyboard and touchpad shortcuts** adjust brightness and volume from anywhere, with on-screen level feedback. See [Adjustment shortcuts](#adjustment-shortcuts).
- **Stay Awake** prevents system sleep while enabled and Kaze is running. Switch **Screen: Auto** to **Screen: On** to also prevent the display from sleeping.
- **Unavailable controls** for Wi-Fi or Bluetooth are muted and non-interactive when Windows cannot provide their state.
- **Now Playing** includes larger artwork, track information, an animated seek bar with elapsed and total time, and transport controls. The speaker and sun icons reflect their current volume and brightness levels.
- **Night Light and Dark Mode** toggles.
- **Fluid glass styling** with spring-driven liquid slider fills and OLED-aware glass treatments across controls, progress bars, selection pills, and gauges.

### Lyrics

- Synced `.lrc` lyrics fetched from [LRCLIB](https://lrclib.net) for supported tracks in the active media session. The expanded Lyrics tab continues scrolling even when compact lyrics mode is off. If lyric lookups are disabled, it offers an in-tab control to enable them.
- **Two layouts:** *Stacked* (centered lyrics plus a compact player bar) and *Split* (album art and controls on the left, lyrics on the right).
- **Two backdrop styles** include *Aura* (soft drifting color pools, default) and *Silk* (continuous domain-warped fluid waves with wide Gaussian blur), rendered as dithered floating-point color meshes to reduce 8-bit banding. Switch in **Settings → Appearance**. Silk prepares its mesh on a background thread and softly fades in as Lyrics expands.
- A real-time audio visualizer using WASAPI loopback capture and a built-in FFT drives the equalizer, reactive wavy progress bars, and album-art color backdrop. Liquid drift stays calmer between beats and speeds up with bass pulses.
- **Interactive playback** supports animated progress, click or drag seeking with a preview, clicking synced lyric lines to seek, and manual lyric scrolling with a smooth return to the active line. Seeking depends on support from the media session.
- **Per-track timing nudge** in 0.5 s steps (up to ±10 s), remembered for each track.
- Skipping tracks while in compact lyrics mode keeps the notch visible for up to 12 seconds while the next lyrics load. The expanded Lyrics tab remains available while media is active and returns to the last non-Lyrics tab when appropriate.

### Today

- Weather from [Open-Meteo](https://open-meteo.com): temperature (click to switch °C / °F), conditions, feels-like and wind, with city search autocomplete, a reload sync animation, a last-updated timestamp, and an Open-Meteo attribution toggle. Refreshes every 30 minutes.
- Focus timer with a dedicated view, configurable multi-phase focus/break sessions, animated controls and countdowns, break alerts, an optional completion sound, and a compact countdown page that stays visible while paused. The saved focus or break phase and remaining time are restored in a paused state when Kaze restarts.
- To-dos saved locally.
- **Live card** showing a gently breathing sleeping blob when everything is quiet, or your highest-priority active coding agent. Click it to open **Live agent monitoring** below.

### Live agent monitoring

<table>
  <tr>
    <td width="64" align="center"><img src="docs/blobs/working.svg" alt="Codex working" width="46"></td>
    <td>
      <b>Working Station</b><br>
      Active coding sessions live in one structured dashboard: agent identity, project folder, active tool &amp; command, borderless token throughput (<code>Input</code>, <code>Output</code>, <code>Cached</code>), context &amp; emerald-green plan progress bars, and paired <code>5h</code> / <code>7d</code> rate-limit meters. Up to 2 rich cards per page with smooth paging and spring-driven slot reordering.
    </td>
  </tr>
  <tr>
    <td width="64" align="center"><img src="docs/blobs/happy.svg" alt="Claude done" width="46"></td>
    <td>
      <b>Approvals &amp; Adaptive Details</b><br>
      Pending approvals jump straight to Page 1 with independent <b>Allow</b> / <b>Deny</b> actions and session-grouped counters (e.g., <code>3 approvals</code>). Open <b>Details</b> for an adaptive dashboard — circular context/plan ring, token cache-hit ratio, prominent <b>Project</b> &amp; <b>Session ID</b>, and a vertical <b>Timeline</b> feed.
    </td>
  </tr>
  <tr>
    <td width="64" align="center"><img src="docs/blobs/waiting.svg" alt="Antigravity waiting" width="46"></td>
    <td>
      <b>Agent Station</b><br>
      Connected agents chill in the left dock as floating animated blobs — awake only when a real visible window is open, peacefully napping when closed. Dual-arc rings show active <code>5h</code> and <code>7d</code> budgets; hover to reveal live reset countdowns.
    </td>
  </tr>
</table>

<div align="center">
<img src="docs/screenshots/live-station.png" alt="Kaze Today Live Working Station in OLED Black mode" width="820">
<br><br>
<table>
  <tr>
    <td align="center"><img src="docs/screenshots/agent-details.png" alt="Adaptive Agent Details dashboard showing context ring, token usage, rate limits, project and session ID" width="480"><br><sub><b>Details → Overview:</b> context ring, cache-hit ratio, rate limits &amp; session ID</sub></td>
    <td align="center"><img src="docs/screenshots/integrations.png" alt="Settings Integrations page showing verified Codex and Antigravity agents" width="480"><br><sub><b>Settings → Integrations:</b> 1-click setup, verified badges &amp; live previews</sub></td>
  </tr>
</table>
</div>

Connect supported agents in **Settings → Integrations** — automatic 1-click hook installers write clean entries (with backups and a `Repair` button if your executable moves).

| Agent | Integration | What shows up |
|---|---|---|
| <img src="docs/blobs/claude.svg" width="20" align="absmiddle"> **Claude** | 1-click hook (`~/.claude/settings.json`) | Live tools, progress, tokens, limits\*, approvals, focus |
| <img src="docs/blobs/codex.svg" width="20" align="absmiddle"> **Codex** | 1-click hook (`~/.codex/hooks.json`) | Live tools, progress, tokens, limits, approvals, focus |
| <img src="docs/blobs/antigravity.svg" width="20" align="absmiddle"> **Antigravity** | 1-click hook (`~/.gemini/config/hooks.json`) | Live tools, progress, focus |
| <img src="docs/blobs/cursor.svg" width="20" align="absmiddle"> **Cursor** | 1-click hook (`~/.cursor/hooks.json`) | Live tools, focus |
| <img src="docs/blobs/gemini.svg" width="20" align="absmiddle"> **Gemini** | 1-click hook (`~/.gemini/settings.json`) | Live tools, focus |
| <img src="docs/blobs/copilot.svg" width="20" align="absmiddle"> **Copilot** | 1-click hook (`~/.copilot/hooks/kaze.json`) | Live tools, focus |
| <img src="docs/blobs/windsurf.svg" width="20" align="absmiddle"> **Windsurf** | 1-click hook (`~/.codeium/windsurf/hooks.json`) | Live tools, focus |
| <img src="docs/blobs/terminal.svg" width="20" align="absmiddle"> **Terminal / IPC** | Copyable PowerShell snippet | Command status &amp; custom alerts |

<sub>\* Rate limits appear whenever reported by the agent or its local session files. Expired windows are automatically cleared.</sub>

### Stats

- CPU, GPU and RAM ring gauges with live temperatures, updated about once per second **only while the tab is open**.
- Top 5 apps by CPU or RAM, grouped by executable.
- A speed test (latency, download, upload) that runs only when you click **Run Test**.

### Clipboard

- **Off by default.** The first time you open the tab, Kaze asks before capturing anything.
- Captures text, links and images. Keeps up to 100 unpinned items. Pinned items are never trimmed.
- Search, filter by type, click to copy back with confirmed copy feedback, pin, delete, and clear unpinned items. Saved image thumbnails are decoded lazily when the tab is open, and cached image data is shared to reduce memory use. At most 24 saved-image thumbnails are restored per session; older images can still be copied from history.

### Apps

- Scans your Start Menu shortcuts (noise like "uninstall" or "readme" is filtered out), loads icons lazily, and filters as you type.
- Press **Enter** to launch the top match.

### Shelf

- Drag files or folders onto Kaze and it jumps to the Shelf tab (or onto the **Wallpaper** tab to add images to the wheel).
- Multi-select items and drag them back out into Explorer, browsers or any other app. **Drag All** drags all items together.
- Stores **paths only**. Files are never copied.

### Wallpaper

- Spring-animated 3D wallpaper wheel with looping navigation and metadata that follows the card's 3D tilt.
- Scans up to 60 images from your chosen folder, your current wallpaper's folder, `Pictures\Wallpapers`, `Pictures` and the Windows wallpaper folder.
- Pick a custom folder, import multiple images, drag-and-drop images to add them, remove items non-destructively from the list, and apply with one click.

### Power

- Lock, Sleep, Restart and Shut down, each behind an inline confirmation.
- Shows a live battery or AC power summary.

### Feedback

- Submit bug reports, suggestions, and feature requests in **Settings → Feedback** (up to 2,000 UTF-16 units per message). Feedback delivery is configured in standard builds.
- Developer replies appear in a notification card at the top of Feedback. Each reply's full text automatically fits its card, with scrolling for long or multiline messages.
- A red status dot and a brief notch notification let you know about new replies. **Got it** acknowledges the oldest unread reply and reveals the next unread one, if any.
- Report history also displays full replies, including Unicode text. Save reports to keep them beyond the 15-day local retention period, subject to the 30-report history limit.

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
| **Always visible** | Requests visibility over fullscreen and maximized apps. |
| **Auto-hide** | Hidden until you move the cursor to the top-center of the screen. |

Kaze remains visible while expanded, while a battery, focus, agent-approval, developer-message or brightness/volume adjustment notification is showing, or while compact lyrics mode is displaying synced lyrics or holding for the next track during a track change. It can still hide briefly while moving between monitors.

> **Global toggle hotkey** — press `Ctrl+Shift+Space` (default) from anywhere to expand or collapse Kaze. Change it to `Ctrl+Shift+K`, `Ctrl+Shift+U`, or `Off` in **Settings → Behavior**. Use `Ctrl+Alt+M` to cycle to the next connected monitor.

### Adjustment shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+Alt+↑` / `Ctrl+Alt+↓` | Increase / decrease output volume |
| `Ctrl+Alt+→` / `Ctrl+Alt+←` | Increase / decrease brightness |
| Hold `Ctrl+Alt` and swipe up / down with one finger at the **left trackpad edge** | Increase / decrease brightness |
| Hold `Ctrl+Alt` and swipe up / down with one finger at the **right trackpad edge** | Increase / decrease volume |

Keyboard adjustments change levels in five-percentage-point steps. In **Settings → Behavior**, change the keyboard modifier to `Ctrl+Alt+Shift` or turn keyboard shortcuts off. Trackpad edge gestures always use `Ctrl+Alt` and can be enabled or disabled independently. Gestures require a compatible Windows Precision Touchpad or HID touchpad. If a shortcut is already registered by another program or a device is unavailable, Kaze shows the corresponding status.

---

## Settings and customization

Open Settings from the gear icon or the tray menu.

- **Appearance** contains the *Top Notch* and *Floating Pill* postures, the *Liquid Glass* and *OLED Black* themes, the Glass Frost slider for Liquid Glass, the **Lyrics backdrop** toggle (*Aura* or *Silk*), and accent colors. Pick a preset, enter a custom `#RRGGBB` value, or use your wallpaper color.
- **Behavior** contains the Smart hide, Always visible, and Auto-hide modes, the live fullscreen detector, Windows startup toggle, lyric lookups toggle, focus timer completion sound toggle, global toggle hotkey, brightness/volume keyboard shortcuts and trackpad edge gestures, and multi-monitor placement (*Follow cursor & active monitor*, *Primary*, or pinned to a specific display).
- **Integrations** connects supported coding agents (Claude, Codex, Antigravity, Cursor, Gemini, Copilot, Windsurf) with live connection status, persisted green `Verified` badges, stale-path `Repair`, previews, a toggle to turn live coding agents off anytime, and a copyable PowerShell snippet for Terminal/IPC alerts.
- **Privacy** contains the weather master toggle, IP-based location (off by default), city search with autocomplete, and clipboard history. Use **Clear unpinned history** to keep pinned clips while removing the rest.
- **Feedback** lets you explicitly send reports, read developer replies, acknowledge unread messages, and save reports in your history. See [Feedback](#feedback) above.
- **Updates** shows the installed version, lets you reopen **What's new**, toggle automatic update checks, check manually, install a release, or postpone it.

| Preset | Color |
|---|---|
| Sage Mint (default) | `#5CE0A8` |
| Glacier Cyan | `#4DC8F0` |
| Warm Amber | `#F4B35E` |
| Coral Rose | `#F2727D` |
| Cobalt | `#5E9CFF` |
| Violet Dusk | `#A685F7` |
| Silver | `#D8DEE9` |

When available, album art supplies the accent for both playing and paused media. When no media artwork is available, Kaze uses the wallpaper accent if enabled, otherwise the configured color.

**Advanced:** the width of the auto-hide trigger zone (`hover_trigger_width`, default 340) can only be changed by editing `config.json`.

### Where your data lives

Kaze's local data is stored in `%APPDATA%\Kaze\`:

| File | Contents |
|---|---|
| `config.json` | App settings |
| `today.json` | To-dos, temperature unit, cached weather and location |
| `clipboard\` | Clipboard history and saved images |
| `shelf.json` | Paths of items on the Shelf |
| `timer.json` | Focus timer settings, saved phase and remaining time |
| `feedback.json` | Recent report IDs, read tokens, report snippets, replies, saved and read status |
| `lyric_offsets.json` | Per-track lyric timing nudges (max 500) |
| `wallpaper_folder.txt` | Your custom wallpaper folder |

Update installers are staged temporarily in `%TEMP%`, along with an updater log. Older `%APPDATA%\Athena` profiles are migrated when the Kaze data folder is absent.

---

## Privacy and network use

<table>
  <tr>
    <td>
      Kaze has <b>no usage analytics, tracking, or crash reporting</b>. It sends a single anonymous version ping on fresh install or update to count installs per version. Web API requests use HTTPS. The optional speed test also makes TCP latency probes.
    </td>
    <td width="58" align="center"><img src="docs/blobs/gemini.svg" alt="Gemini blob" width="42"></td>
  </tr>
</table>

| Service | When | What is sent |
|---|---|---|
| **GitHub Releases** (`api.github.com`, `github.com`) | On startup and every 12 hours if automatic checks are enabled, and when you check manually. Downloads the installer only when you click Install. | A standard request for the release list. |
| **[LRCLIB](https://lrclib.net)** | When a media session is active and lyric lookups are enabled, to fetch synced lyrics. | Track title, artist, album (if known) and duration. |
| **[Open-Meteo](https://open-meteo.com)** (forecast and geocoding) | Only if weather is enabled and a location is set. | Coordinates, or your manual city name. |
| **[ipwho.is](https://ipwho.is)** | Only if you turn on **Auto IP Location** (off by default). | Your IP address, as with any web request. |
| **Cloudflare speed test** (`speed.cloudflare.com`) | Only when you click **Run Test**. | HTTPS test download/upload traffic, and TCP latency probes to `1.1.1.1:443` and `8.8.8.8:443`. |
| **Install / version counter** (Cloudflare Worker `/ping`) | Once on fresh install, and once when you update to a new version (never on regular launches). | Event type (`install` or `update`), current version, previous version (if updating), compile-time distribution channel (`github` or `microsoft_store`), and a random per-event deduplication ID cleared after acknowledgment. Only the UTC date (`YYYY-MM-DD`) is stored — no IP addresses, usernames, persistent device IDs, fingerprints, sub-day timestamps, or ongoing usage tracking. |
| **Feedback relay** *(build-time configured)* | Only when you explicitly click **Send report** in **Settings → Feedback**. | Report type, your message, and app version, forwarded to the Kaze team's Discord channel. |
| **Developer replies** (feedback relay) | For users with submitted reports, on startup, when opening Settings or Feedback, and about every 20 minutes while Kaze is running. | Report IDs and private read tokens, used to retrieve replies for those reports. |

Settings, clipboard history (off by default), to-dos, shelf paths, app lists, system stats, audio visualizer processing, agent hook events, local agent session log reads, and lyric offsets stay on your machine. Wi-Fi and Bluetooth control uses Windows APIs. Network passwords entered in Kaze are handled locally for connection and cleared from the input afterwards. Report messages are sent only when explicitly submitted. Local report history keeps up to 30 entries, prioritizing saved reports. Unsaved reports expire after 15 days, and the feedback service keeps reply records for up to 60 days.

---

## Performance and architecture

- **Stack:** Rust (2021 edition) with Win32, Direct2D, DirectWrite, DWM/Acrylic, WIC, WASAPI, WinRT (media sessions, radios, Bluetooth), the WLAN API, PDH, OLE drag and drop, WinINet, and named-pipe IPC for live agent hooks.
- **Release profile:** size-optimized, LTO, single codegen unit, stripped, `panic = "abort"`, static CRT.
- **Single executable** with its embedded icon and static CRT. No sidecar DLLs or asset folders.
- **Memory:** clipboard images and wallpaper previews use shared or bounded caches; saved clipboard thumbnails load only when needed, and expanded-panel graphics caches are released when the notch settles back to compact. Memory use varies with your media, tabs, and stored content.
- **Idle-friendly:** the UI thread can sleep when nothing is animating. Ambient agent blobs use the low-rate ambient timer when no spring transition is running. Stats polling, icon extraction, wallpaper thumbnails, clipboard previews, and audio visualization are gated by relevant visibility or playback. Silk mesh generation runs off the UI thread, with Direct2D resource updates on the UI thread.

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

The output is `target\release\kaze.exe`. Run the automated tests with `cargo test --release --locked` (currently 137 passing unit tests).

**Build the installer**

```powershell
.\installer\build_installer.ps1
```

The output is `dist\Kaze-Setup-<tag>.exe` and `dist\Kaze-Setup-<tag>.exe.sha256`. Defaults to `v<version>` from `Cargo.toml`; if a Git tag points to `HEAD`, it must match the `Cargo.toml` version.

---

## Known limitations

- Windows only, and x64 only.
- Direct GitHub executables are **unsigned**, so expect a SmartScreen warning on download or first launch. (The [Microsoft Store](https://apps.microsoft.com/detail/9MWZGCNFKLJJ) install avoids this.) The built-in updater verifies the asset name, GitHub download URL, `MZ` header, and SHA-256 checksum (`.sha256`) before launching an update.
- Agent telemetry (tokens, context %, plan progress, rate limits, approvals) depends on what each coding agent emits via hooks or local session files; fields not reported by an agent are cleanly omitted rather than shown as placeholders.
- Focusing an agent window requires a visible top-level window for that agent (e.g., Codex Desktop or Codex inside a ChatGPT window). Headless CLI-only processes without a visible window cannot be brought to the front.
- Some features use undocumented Windows behavior and could break after a Windows update: the Acrylic blur, the Night Light toggle and default audio device switching.
- Brightness control depends on display hardware and driver support. Some external monitors require DDC/CI to be enabled.
- Trackpad edge gestures require a compatible touchpad that exposes usable raw HID touch contacts. Other devices can use the keyboard shortcuts. Global hotkeys may be unavailable if another application already registered them.
- Visibility over exclusive fullscreen applications and some Windows visual effects depend on the Windows version and display configuration.
- Media seeking and synced lyrics depend on Windows media-session capabilities and tracks available in LRCLIB.
- Developer replies require an internet connection and the configured feedback service; replies can only be retrieved while their server records remain available.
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

<img src="docs/blobs/windsurf.svg" alt="Windsurf blob" width="32">
<img src="docs/blobs/sleeping.svg" alt="Sleeping Kaze blob" width="38">
<img src="docs/blobs/antigravity.svg" alt="Antigravity blob" width="32">

<br>

Made by [@andrews257](https://github.com/andrews257)

</div>
