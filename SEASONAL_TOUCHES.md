# Kaze Seasonal Touches — Christmas Plan (v0.3.0)

A small, tasteful, self-expiring Christmas theme that fits Kaze's restrained glass aesthetic, adds virtually zero RAM, and automatically disables itself on **December 26 at 00:00** (local time).

---

## 1. Logo Comparison

| Asset | Details | Verdict |
|---|---|---|
| `assets/kaze-christmas.png` | Clean Kaze mark + Santa hat + 5 string lights along the top ridge | **Best for in-app & tray icons.** Keeps the silhouette crisp and recognizable even at 16–48 px. |
| `assets/kaze-christmas-v2.png` | Adds pine/holly branches, berries, hanging ornaments, snowflakes, and sparkles | **Best for GitHub release notes / social preview.** Too detailed for small UI/tray icons where fine needles and berries turn noisy. |

---

## 2. Active Window & Auto-Expiry

- **Active window:** Local time **December 22 00:00** through **December 25 23:59:59**.
- **Expiry:** At **December 26 00:00:00 local time** (checked on startup and lazily during existing monitor ticks — no extra timer):
  - All seasonal visuals immediately turn off.
  - The tray icon reverts to the standard Kaze icon.
  - The **Seasonal touches** toggle disappears from **Settings → Appearance**.
  - No follow-up release (`v0.3.1`) is needed to clean it up.

---

## 3. Settings Control

- Add `seasonal_touches: bool` to `AppConfig` (default: `true`, backward-compatible via `#[serde(default)]`).
- In **Settings → Appearance**, show a single **Seasonal touches** toggle **only** while the Christmas date window is active.
- Turning it **off** immediately:
  - Restores the standard Kaze logo in Settings.
  - Restores the standard system tray icon live (`Shell_NotifyIconW(NIM_MODIFY, ...)`).
  - Stops and removes the snowfall immediately.

---

## 4. Technical Note: `.exe` Icon vs. Live Tray Icon

Windows does not allow a running app to safely rewrite its own `.exe` icon resource on disk:
- Running executables are locked by the OS.
- Patching an `.exe` breaks file hashes/checksums (breaking the updater's SHA-256 verification) and triggers antivirus false positives.
- Explorer caches shortcut/Start Menu icons aggressively.

**What we swap live instead (instant revert when toggled off or at Dec 26 00:00):**
1. **System tray icon** via `Shell_NotifyIconW(NIM_MODIFY, ...)`.
2. **In-app Kaze logo** in Settings.

The `.exe`, installer, and desktop/Start Menu shortcut icons stay as the clean, timeless `assets/kaze.ico`.

---

## 5. Keeping RAM Impact Near Zero

Instead of embedding and decoding a full 220 KB PNG into RAM:
- **Settings Kaze logo:** Draw the Santa hat and 5 small lights **vectorially with Direct2D** directly on top of the existing vector mark in `src/render/icons.rs` — matches Kaze's existing crisp scaling at every DPI and adds **0 KB** of image assets.
- **Tray icon:** Use a single tiny pre-sized 32×32 icon resource (a few KB total), created lazily only when seasonal touches are active and destroyed when reverted.

---

## 6. Subtle In-App Touches (No Countdown)

1. **Christmas Kaze logo** in Settings (matching `assets/kaze-christmas.png`).
2. **Christmas system tray icon** (live-swapped via `NIM_MODIFY`).
3. **Minimal ambient snowfall:**
   - Very sparse (10–14 tiny soft white flakes, low alpha ~0.18–0.38).
   - Slow, gentle vertical drift with slight horizontal sway using deterministic math (no extra heap allocations).
   - Clipped strictly to the panel **background layer** (drawn *behind* cards, sliders, buttons, and lyrics text) so contrast, readability, and hit-testing are completely unaffected.
   - Active only while Kaze is **visible** (never wakes or ticks while hidden), and disabled immediately if **Seasonal touches** is off or after Dec 25.

---

## 7. Implementation Plan

1. **Date gate & config** (`src/config.rs`, `src/sys/today.rs` or small helper)
   - Add `seasonal_touches: bool` (default `true`) to `AppConfig`.
   - Add `is_christmas_window() -> bool` using Win32 `GetLocalTime` (`month == 12 && (22..=25).contains(&day)`).
   - Add `AppState::seasonal_active() -> bool` (`self.config.seasonal_touches && self.is_christmas_window`).
2. **Live tray icon swap** (`src/sys/tray.rs`)
   - Add a `set_seasonal(&mut self, active: bool)` method using `Shell_NotifyIconW(NIM_MODIFY, ...)`.
   - Store both normal and tiny 32×32 Christmas `HICON` handles cleanly with proper `DestroyIcon` on drop.
3. **Vector Christmas logo + light snowfall** (`src/render/icons.rs`, `src/render/shell.rs`, `src/render/settings.rs`)
   - Draw the Santa hat + 5 tiny lights over Kaze's vector logo when `seasonal_active()` is true.
   - Draw the subtle background snowfall inside the shell clip behind foreground cards/text when `seasonal_active()` is true.
4. **Settings toggle & runtime sync** (`src/state/actions.rs`, `src/render/settings.rs`, `src/main.rs`)
   - Add `HitAction::ToggleSeasonalTouches`.
   - Show the toggle in **Settings → Appearance** only while `is_christmas_window` is true.
   - Update `is_christmas_window` lazily on `tick_monitor` (at most once per minute) so Dec 26 00:00 turns everything off live even if Kaze stays open overnight.
5. **Verify**
   - `cargo check --release --locked` and `cargo test --release --locked` (including unit tests for the Dec 21 / Dec 22 / Dec 25 / Dec 26 boundary).
   - Check Liquid Glass and OLED Black with seasonal touches on and off.
