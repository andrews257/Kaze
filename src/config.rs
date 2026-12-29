use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Controls when the Kaze notch/pill is visible on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VisibilityMode {
    /// Always visible on desktop and windowed apps; hides when a fullscreen app/game is active
    /// and slides back down when the cursor touches the top screen edge.
    SmartFullscreenHide,
    /// Always visible on top of all windows, including fullscreen apps.
    AlwaysVisible,
    /// Always hidden until the cursor touches the top screen edge.
    AutoHideTopHover,
}

impl VisibilityMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::SmartFullscreenHide => "Smart (hide in fullscreen & max)",
            Self::AlwaysVisible => "Always visible",
            Self::AutoHideTopHover => "Auto-hide (top-edge hover)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SmartFullscreenHide => {
                "Stays on desktop and floating apps; tucks away when maximized or fullscreen and peeks on top hover."
            }
            Self::AlwaysVisible => "Remains pinned at the top edge even over fullscreen apps.",
            Self::AutoHideTopHover => "Hidden by default; slides down whenever your cursor meets the top edge.",
        }
    }
}

/// Visual surface appearance of Kaze.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppearanceMode {
    /// Default translucent smoked liquid-glass surfaces with layered glass cards.
    LiquidGlass,
    /// True #000000 OLED-friendly Dynamic Island surface with borderless floating text.
    OledBlack,
}

impl Default for AppearanceMode {
    fn default() -> Self {
        Self::LiquidGlass
    }
}

impl AppearanceMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::LiquidGlass => "Liquid Glass",
            Self::OledBlack => "OLED Black",
        }
    }
}

/// Which monitor Kaze appears on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MonitorMode {
    /// Follow the cursor when summoning from the top edge and follow the active monitor.
    FollowActive,
    /// Always follow the Windows primary monitor.
    Primary,
    /// Stay pinned to `preferred_monitor` (falling back to primary if unplugged).
    Pinned,
}

impl Default for MonitorMode {
    fn default() -> Self {
        Self::FollowActive
    }
}

/// Horizontal anchor mode along the top edge of the active monitor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotchAnchor {
    /// Slides continuously along the top edge outside corner exclusion zones.
    #[default]
    Edge,
    /// Snapped into the top-left corner as an S10-style punch-hole pill.
    CornerLeft,
    /// Snapped into the top-right corner as an S10-style punch-hole pill.
    CornerRight,
}

/// Top attachment posture of Kaze.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Posture {
    /// Flush against the top screen edge (y = 0) with rounded bottom corners.
    Notch,
    /// Floating slightly below the top edge with rounded corners on all four sides.
    FloatingPill,
}

impl Posture {
    pub fn label(self) -> &'static str {
        match self {
            Self::Notch => "Top Notch",
            Self::FloatingPill => "Floating Pill",
        }
    }
}

/// Layout mode for the expanded Lyrics tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LyricsLayout {
    /// Lyrics stage card on top with a separate compact player bar underneath.
    Stacked,
    /// Apple Music–style unified liquid color stage with art & controls on the left and scrolling lyrics on the right.
    Split,
}

impl Default for LyricsLayout {
    fn default() -> Self {
        Self::Stacked
    }
}

/// Visual style for the Lyrics tab color-reactive background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LyricsBackdrop {
    /// Soft glowing color pools that drift and breathe with the beat.
    Aura,
    /// Continuous domain-warped silk color mesh with wide Gaussian blur.
    Silk,
}

impl LyricsBackdrop {
    pub const ALL: [Self; 2] = [Self::Aura, Self::Silk];

    pub fn label(self) -> &'static str {
        match self {
            Self::Aura => "Aura",
            Self::Silk => "Silk",
        }
    }
}

impl Default for LyricsBackdrop {
    fn default() -> Self {
        Self::Aura
    }
}

/// Global shortcut preset to expand or collapse Kaze from anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToggleHotkey {
    #[serde(alias = "CtrlAltK")]
    CtrlShiftSpace,
    CtrlShiftK,
    #[serde(alias = "AltShiftK")]
    CtrlShiftU,
    Off,
}

impl Default for ToggleHotkey {
    fn default() -> Self {
        Self::CtrlShiftSpace
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AdjustmentHotkeys {
    #[default]
    CtrlAlt,
    CtrlAltShift,
    Off,
}

impl AdjustmentHotkeys {
    pub const ALL: [Self; 3] = [Self::CtrlAlt, Self::CtrlAltShift, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlAlt => "Ctrl+Alt",
            Self::CtrlAltShift => "Ctrl+Alt+Shift",
            Self::Off => "Off",
        }
    }

    pub fn modifiers(self) -> Option<u32> {
        match self {
            Self::CtrlAlt => Some(0x0001 | 0x0002),
            Self::CtrlAltShift => Some(0x0001 | 0x0002 | 0x0004),
            Self::Off => None,
        }
    }
}

impl ToggleHotkey {
    pub const ALL: [Self; 4] = [
        Self::CtrlShiftSpace,
        Self::CtrlShiftK,
        Self::CtrlShiftU,
        Self::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlShiftSpace => "Ctrl+Shift+Space",
            Self::CtrlShiftK => "Ctrl+Shift+K",
            Self::CtrlShiftU => "Ctrl+Shift+U",
            Self::Off => "Off",
        }
    }

    /// Returns `(win32_modifiers, virtual_key)` including `MOD_NOREPEAT`, or `None` when disabled.
    pub fn registration(self) -> Option<(u32, u32)> {
        const MOD_CONTROL: u32 = 0x0002;
        const MOD_SHIFT: u32 = 0x0004;
        const MOD_NOREPEAT: u32 = 0x4000;
        match self {
            Self::CtrlShiftSpace => Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 0x20)),
            Self::CtrlShiftK => Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 0x4B)),
            Self::CtrlShiftU => Some((MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 0x55)),
            Self::Off => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn from_hex(input: &str) -> Option<Self> {
        let s = input.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }
}

/// Curated accent presets so users can express their own style immediately.
pub const ACCENT_PRESETS: [(&str, RgbColor); 7] = [
    ("Sage Mint", RgbColor::new(0x5C, 0xE0, 0xA8)),
    ("Glacier Cyan", RgbColor::new(0x4D, 0xC8, 0xF0)),
    ("Warm Amber", RgbColor::new(0xF4, 0xB3, 0x5E)),
    ("Coral Rose", RgbColor::new(0xF2, 0x72, 0x7D)),
    ("Cobalt", RgbColor::new(0x5E, 0x9C, 0xFF)),
    ("Violet Dusk", RgbColor::new(0xA6, 0x85, 0xF7)),
    ("Silver", RgbColor::new(0xD8, 0xDE, 0xE9)),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub visibility_mode: VisibilityMode,
    /// Whether Kaze enables Live coding agents (Today Live card & local session/hook polling).
    pub live_agents_enabled: bool,
    pub agent_notch_pinned: bool,
    pub posture: Posture,
    /// Horizontal placement mode along the top edge (`Edge`, `CornerLeft`, or `CornerRight`).
    pub notch_anchor: NotchAnchor,
    /// Normalized horizontal offset (`0.0..=1.0`, default `0.5` = top center) along the top edge.
    pub notch_offset: f32,
    pub appearance_mode: AppearanceMode,
    /// Controls frosted glass density over live background blur (0.0 = very clear glass, 1.0 = deep smoked frost).
    pub glass_frost: f32,
    pub accent: RgbColor,
    /// When true (default), accent falls back to the active desktop wallpaper's color when no song is in the player.
    pub accent_from_wallpaper: bool,
    /// Horizontal width of the top-edge hover zone (in DIPs) when hidden.
    pub hover_trigger_width: f32,
    /// Whether Kaze launches automatically when the user signs in to Windows.
    pub launch_on_startup: bool,
    /// Whether live weather fetching & display is enabled.
    pub weather_enabled: bool,
    /// Whether automatic IP-based location detection (HTTPS via ipwho.is) is enabled when no manual city is set.
    pub weather_auto_location: bool,
    /// Optional manual city/location label (geocoded over HTTPS via Open-Meteo).
    pub weather_city: String,
    /// Optional exact latitude chosen from the city picker so duplicate city names resolve accurately.
    pub weather_lat: Option<f64>,
    /// Optional exact longitude chosen from the city picker.
    pub weather_lon: Option<f64>,
    /// Whether local clipboard history capture is enabled (off by default on new installations).
    pub clipboard_enabled: bool,
    /// Whether the user has made/dismissed the first-run clipboard history choice.
    pub clipboard_prompt_dismissed: bool,
    /// Whether Kaze fetches synced lyrics from LRCLIB while media is playing.
    pub lyrics_enabled: bool,
    /// Whether Kaze checks GitHub Releases automatically on startup and every 12 hours.
    pub auto_update_checks: bool,
    /// Whether the Focus Timer plays a gentle system chime when a session finishes.
    pub timer_sound_enabled: bool,
    /// Preferred layout mode for the expanded Lyrics tab.
    pub lyrics_layout: LyricsLayout,
    /// Visual style for the Lyrics tab color-reactive background (`Aura` or `Silk`).
    pub lyrics_backdrop: LyricsBackdrop,
    /// Global shortcut to expand or collapse Kaze from anywhere.
    pub toggle_hotkey: ToggleHotkey,
    pub adjustment_hotkeys: AdjustmentHotkeys,
    pub trackpad_edge_shortcuts: bool,
    /// Which monitor Kaze appears on (`FollowActive` by default).
    pub monitor_mode: MonitorMode,
    /// Optional Win32 display device name (e.g. `\\.\DISPLAY2`) to pin Kaze to when `monitor_mode` is `Pinned`.
    pub preferred_monitor: Option<String>,
    /// Last app version reported via the one-time anonymous `/ping` counter.
    pub last_reported_version: Option<String>,
    /// Random per-event ID preserved across retries until the current version ping is acknowledged.
    /// Cleared immediately on 2xx; never used as a persistent device or user identifier.
    #[serde(default)]
    pub pending_ping_event_id: Option<String>,
    /// Last release welcome notice presented to this profile.
    pub last_release_notice: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            visibility_mode: VisibilityMode::SmartFullscreenHide,
            live_agents_enabled: false,
            agent_notch_pinned: false,
            posture: Posture::Notch,
            notch_anchor: NotchAnchor::Edge,
            notch_offset: 0.5,
            appearance_mode: AppearanceMode::LiquidGlass,
            glass_frost: 0.28,
            accent: ACCENT_PRESETS[0].1,
            accent_from_wallpaper: true,
            hover_trigger_width: 340.0,
            launch_on_startup: true,
            weather_enabled: true,
            weather_auto_location: false,
            weather_city: String::new(),
            weather_lat: None,
            weather_lon: None,
            clipboard_enabled: false,
            clipboard_prompt_dismissed: false,
            lyrics_enabled: true,
            auto_update_checks: true,
            timer_sound_enabled: true,
            lyrics_layout: LyricsLayout::Stacked,
            lyrics_backdrop: LyricsBackdrop::Aura,
            toggle_hotkey: ToggleHotkey::CtrlShiftSpace,
            adjustment_hotkeys: AdjustmentHotkeys::default(),
            trackpad_edge_shortcuts: true,
            monitor_mode: MonitorMode::FollowActive,
            preferred_monitor: None,
            last_reported_version: None,
            pending_ping_event_id: None,
            last_release_notice: None,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        app_data_dir().map(|dir| dir.join("config.json"))
    }

    pub fn load() -> Self {
        Self::load_with_meta().0
    }

    /// Loads config and reports whether `config.json` already existed on disk.
    pub fn load_with_meta() -> (Self, bool) {
        let Some(path) = Self::config_path() else {
            return (Self::default(), false);
        };
        let existed = path.exists();
        let Ok(raw) = fs::read_to_string(&path) else {
            return (Self::default(), existed);
        };
        let mut cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        // Legacy configs saved before `monitor_mode` used `preferred_monitor: Some(...)` to pin.
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if val.get("monitor_mode").is_none() && cfg.preferred_monitor.is_some() {
                cfg.monitor_mode = MonitorMode::Pinned;
            }
            // Profiles created before the Live agents switch already opted in by
            // connecting an integration. Preserve that choice, including Codex approvals.
            if val.get("live_agents_enabled").is_none() {
                cfg.live_agents_enabled = crate::sys::integrations::INTEGRATIONS_AGENTS.iter().copied()
                    .any(crate::sys::integrations::is_connected);
            }
        }
        cfg.glass_frost = cfg.glass_frost.clamp(0.0, 1.0);
        cfg.notch_offset = if cfg.notch_offset.is_finite() {
            cfg.notch_offset.clamp(0.0, 1.0)
        } else {
            0.5
        };
        (cfg, existed)
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

pub fn app_data_dir() -> Option<PathBuf> {
    Some(resolve_app_data_dir(PathBuf::from(
        std::env::var_os("APPDATA")?,
    )))
}

fn resolve_app_data_dir(appdata: PathBuf) -> PathBuf {
    let current = appdata.join("Kaze");
    let legacy = appdata.join("Athena");

    if current.exists() || !legacy.exists() {
        return current;
    }

    if fs::rename(&legacy, &current).is_ok() {
        current
    } else {
        legacy
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_app_data_dir;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn migrates_existing_app_data_to_kaze_directory() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let appdata = std::env::temp_dir().join(format!(
            "kaze_app_data_migration_{}_{}",
            std::process::id(),
            unique
        ));
        let legacy = appdata.join("Athena");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("config.json"), b"existing settings").unwrap();

        let resolved = resolve_app_data_dir(appdata.clone());

        assert_eq!(resolved, appdata.join("Kaze"));
        assert_eq!(
            fs::read(resolved.join("config.json")).unwrap(),
            b"existing settings"
        );
        fs::remove_dir_all(appdata).unwrap();
    }

    #[test]
    fn partial_and_invalid_configs_fall_back_safely_and_clamp_frost() {
        let partial: super::AppConfig =
            serde_json::from_str(r#"{"glass_frost": 4.5, "posture": "FloatingPill"}"#).unwrap();
        assert_eq!(partial.posture, super::Posture::FloatingPill);
        assert!(!partial.clipboard_enabled, "clipboard must default off");
        assert!(!partial.live_agents_enabled, "live agents must default off");
        assert!(partial.lyrics_enabled, "lyrics must default on");
        assert!(partial.auto_update_checks, "auto update checks must default on");
        assert!(partial.timer_sound_enabled, "timer sound must default on");
        assert_eq!(partial.toggle_hotkey, super::ToggleHotkey::CtrlShiftSpace);
        assert_eq!(partial.monitor_mode, super::MonitorMode::FollowActive);
        assert!(partial.preferred_monitor.is_none());
        assert!(super::ToggleHotkey::CtrlShiftSpace.registration().is_some());
        assert!(super::ToggleHotkey::Off.registration().is_none());
        assert!(partial.accent_from_wallpaper);
        assert_eq!(partial.glass_frost.clamp(0.0, 1.0), 1.0);

        let fallback: super::AppConfig = serde_json::from_str("{not valid json").unwrap_or_default();
        assert_eq!(fallback.appearance_mode, super::AppearanceMode::LiquidGlass);
        assert_eq!(fallback.posture, super::Posture::Notch);
        assert_eq!(fallback.notch_anchor, super::NotchAnchor::Edge);
        assert_eq!(fallback.notch_offset, 0.5);
    }
}
