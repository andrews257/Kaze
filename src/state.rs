use crate::config::{
    AppConfig, AppearanceMode, LyricsBackdrop, LyricsLayout, MonitorMode, Posture, RgbColor,
    AdjustmentHotkeys, ToggleHotkey, VisibilityMode,
};
use crate::sys::adjustment::AdjustmentKind;
use crate::sys::clipboard::ClipboardFilter;
use crate::sys::fullscreen::{resolve_monitor_index, MonitorEntry};
use crate::sys::lyrics::LyricOffsetStore;
use crate::sys::power::{PowerAction, PowerStatusInfo};
use crate::sys::spectrum::AudioSpectrum;
use crate::sys::stats::StatsSort;
use crate::sys::today::read_compact_time;
use crate::sys::updater::UpdateStatus;
use crate::sys::worker::LiveSnapshot;
use crate::theme::metrics;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LYRICS_HOLD_DURATION: Duration = Duration::from_secs(12);
const SELECTION_LEAD_STIFFNESS: f32 = 680.0;
const SELECTION_LEAD_DAMPING: f32 = 46.0;
const SELECTION_TRAIL_STIFFNESS: f32 = 340.0;
const SELECTION_TRAIL_DAMPING: f32 = 32.0;
const SETTINGS_SELECTION_EPSILON: f32 = 0.0015;

/// Dual-edge selection indicator where the leading edge heading toward the
/// target travels slightly faster than the trailing edge, producing a smooth
/// elastic stretch on every move and reversal.
#[derive(Debug, Clone, Copy)]
pub struct StretchyPill {
    pub start: Spring,
    pub end: Spring,
}

impl StretchyPill {
    pub const fn new(start: f32, end: f32) -> Self {
        Self {
            start: Spring::new(start),
            end: Spring::new(end),
        }
    }

    pub fn set(&mut self, start: f32, end: f32) {
        self.start.set(start);
        self.end.set(end);
    }

    pub fn is_moving(&self, target_start: f32, target_end: f32, eps: f32) -> bool {
        self.start.is_moving(target_start, eps) || self.end.is_moving(target_end, eps)
    }

    pub fn step(&mut self, target_start: f32, target_end: f32, dt: f32, eps: f32) -> bool {
        let delta_center = (target_start + target_end) - (self.start.value + self.end.value);
        let (sk, sd, ek, ed) = if delta_center >= 0.0 {
            (
                SELECTION_TRAIL_STIFFNESS,
                SELECTION_TRAIL_DAMPING,
                SELECTION_LEAD_STIFFNESS,
                SELECTION_LEAD_DAMPING,
            )
        } else {
            (
                SELECTION_LEAD_STIFFNESS,
                SELECTION_LEAD_DAMPING,
                SELECTION_TRAIL_STIFFNESS,
                SELECTION_TRAIL_DAMPING,
            )
        };
        let moved_start = self.start.step(target_start, dt, sk, sd, eps);
        let moved_end = self.end.step(target_end, dt, ek, ed, eps);
        moved_start || moved_end
    }

    pub fn span(&self) -> (f32, f32) {
        (self.start.value, self.end.value.max(self.start.value))
    }

    pub fn center_slot(&self) -> f32 {
        (self.start.value + self.end.value - 1.0) * 0.5
    }
}

/// Damped harmonic spring for natural, smooth UI motion across any refresh rate.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
}

impl Spring {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    pub fn set(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
    }

    pub fn is_moving(&self, target: f32, eps: f32) -> bool {
        (target - self.value).abs() > eps || self.velocity.abs() > eps * 8.0
    }

    /// Advances the spring toward `target` using sub-stepped semi-implicit Euler integration.
    pub fn step(
        &mut self,
        target: f32,
        dt: f32,
        stiffness: f32,
        damping: f32,
        eps: f32,
    ) -> bool {
        if !self.is_moving(target, eps) {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }
        let steps = ((dt / 0.006).ceil() as u32).clamp(1, 16);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let accel = stiffness * (target - self.value) - damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        if !self.is_moving(target, eps) {
            self.value = target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Spring-driven liquid slider state: weighted fill level plus a velocity-coupled
/// meniscus wave so drags, scroll steps, and hardware keys feel like dense liquid.
#[derive(Debug, Clone, Copy)]
pub struct FluidSliderState {
    pub level: Spring,
    /// Symmetric crest/trough deflection (`-1.0..=1.0`, positive = center crests up).
    pub wave: Spring,
    /// Subtle horizontal slosh tilt (`-1.0..=1.0`) for organic asymmetry during quick flicks.
    pub tilt: Spring,
    /// Current fill speed (`units/sec`) used to drive subtle internal specular shimmer.
    pub speed: f32,
    /// Phase (`0..2π`) advancing only while the slider is moving.
    pub shimmer_phase: f32,
    /// Last frame's level velocity for impulse injection.
    prev_vel: f32,
}

impl FluidSliderState {
    pub const fn new(initial: f32) -> Self {
        Self {
            level: Spring::new(initial),
            wave: Spring::new(0.0),
            tilt: Spring::new(0.0),
            speed: 0.0,
            shimmer_phase: 0.0,
            prev_vel: 0.0,
        }
    }

    pub fn is_moving(&self, target: f32) -> bool {
        self.level.is_moving(target, 0.0012)
            || self.wave.is_moving(0.0, 0.004)
            || self.tilt.is_moving(0.0, 0.004)
            || self.speed > 0.02
    }

    /// Advances the fluid slider physics. Returns `true` while any component is still moving.
    pub fn step(&mut self, target: f32, dt: f32, dragging: bool, oled_t: f32) -> bool {
        let dt_c = dt.clamp(0.0, 0.05);
        if dt_c <= 0.0 {
            return self.is_moving(target);
        }

        // Slightly stiffer while actively dragging so pointer tracking stays snappy.
        let (lvl_k, lvl_d) = if dragging {
            (720.0, 44.0)
        } else {
            (400.0, 32.0)
        };
        let mut moving = self.level.step(target, dt_c, lvl_k, lvl_d, 0.0012);

        // Compute acceleration/velocity impulse into the meniscus wave.
        let vel = self.level.velocity;
        let dv = vel - self.prev_vel;
        self.prev_vel = vel;

        // Dragging up (vel > 0) crests the center upward; stopping adds a subtle reverse ripple.
        let impulse = (vel * 0.68 + dv * 0.14).clamp(-5.2, 5.2);
        self.wave.velocity += impulse * 22.0 * dt_c;
        self.tilt.velocity += (dv * 0.22).clamp(-3.8, 3.8) * 16.0 * dt_c;
        self.wave.value = self.wave.value.clamp(-1.45, 1.45);
        self.tilt.value = self.tilt.value.clamp(-1.0, 1.0);

        // Keep OLED crisp and responsive, just slightly tighter than Liquid Glass.
        let oled = oled_t.clamp(0.0, 1.0);
        let wave_k = 175.0 + oled * 18.0;
        let wave_d = 9.2 + oled * 1.4;
        let tilt_k = 135.0 + oled * 15.0;
        let tilt_d = 8.4 + oled * 1.0;

        moving |= self.wave.step(0.0, dt_c, wave_k, wave_d, 0.004);
        moving |= self.tilt.step(0.0, dt_c, tilt_k, tilt_d, 0.004);

        let target_speed = vel.abs().clamp(0.0, 4.0);
        self.speed += (target_speed - self.speed) * (1.0 - (-12.0 * dt_c).exp());
        if self.speed < 0.015 {
            self.speed = 0.0;
        } else {
            moving = true;
            self.shimmer_phase =
                (self.shimmer_phase + dt_c * (2.6 + self.speed * 1.4)) % std::f32::consts::TAU;
        }

        moving
    }
}

pub fn live_activity_action_key(activity_id: &str, action_id: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    activity_id.hash(&mut hasher);
    action_id.hash(&mut hasher);
    hasher.finish()
}

pub fn action_key(action: HitAction) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    action.hash(&mut hasher);
    hasher.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabId {
    Controls,
    Lyrics,
    Today,
    Stats,
    Clipboard,
    Apps,
    Shelf,
    Wallpaper,
    Power,
}

impl TabId {
    pub const ALL: [TabId; 9] = [
        TabId::Controls,
        TabId::Lyrics,
        TabId::Today,
        TabId::Stats,
        TabId::Clipboard,
        TabId::Apps,
        TabId::Shelf,
        TabId::Wallpaper,
        TabId::Power,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Controls => "Controls",
            Self::Lyrics => "Lyrics",
            Self::Today => "Today",
            Self::Stats => "Stats",
            Self::Clipboard => "Clipboard",
            Self::Apps => "Apps",
            Self::Shelf => "Shelf",
            Self::Wallpaper => "Wallpaper",
            Self::Power => "Power",
        }
    }

    #[allow(dead_code)]
    pub fn summary(self) -> &'static str {
        match self {
            Self::Controls => "System toggles, volume/brightness slider, and live media playback.",
            Self::Lyrics => "Live synced lyrics with beat-reactive ambient glow.",
            Self::Today => "Date, weather, weekly calendar, focus timer, and quick to-dos.",
            Self::Stats => "Live CPU, GPU, RAM gauges, top apps, and on-demand speed test.",
            Self::Clipboard => "Searchable disk-backed clipboard history for text, links, and images.",
            Self::Apps => "Instant Start Menu & app launcher with lazily cached icons.",
            Self::Shelf => "Dropshelf: drag files onto Kaze to hold them, then drag out anywhere.",
            Self::Wallpaper => "Thumbnail carousel to preview and switch desktop wallpapers.",
            Self::Power => "Quick Lock, Sleep, Restart, and Shut down with safety confirmation.",
        }
    }

    #[allow(dead_code)]
    pub fn section_number(self) -> u8 {
        match self {
            Self::Controls => 2,
            Self::Power => 3,
            Self::Stats => 4,
            Self::Clipboard => 5,
            Self::Today => 6,
            Self::Apps => 7,
            Self::Wallpaper => 8,
            Self::Shelf => 9,
            Self::Lyrics => 10,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Controls => 0,
            Self::Lyrics => 1,
            Self::Today => 2,
            Self::Stats => 3,
            Self::Clipboard => 4,
            Self::Apps => 5,
            Self::Shelf => 6,
            Self::Wallpaper => 7,
            Self::Power => 8,
        }
    }

    /// Tailored expanded dimensions (width, height) in logical DIPs per tab.
    /// Every tab respects MIN_EXPANDED_WIDTH so the tab strip never wraps or squishes.
    pub fn expanded_size(self) -> (f32, f32) {
        let _ = metrics::MIN_EXPANDED_WIDTH;
        match self {
            Self::Controls => (720.0, 298.0),
            Self::Lyrics => (730.0, 392.0),
            Self::Today => (730.0, 368.0),
            Self::Stats => (730.0, 366.0),
            Self::Clipboard => (744.0, 416.0),
            Self::Apps => (730.0, 400.0),
            Self::Shelf => (730.0, 310.0),
            Self::Wallpaper => (730.0, 276.0),
            Self::Power => (684.0, 214.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryBannerKind {
    PluggedIn { pct: u8 },
    Unplugged { pct: u8 },
    LowBattery { pct: u8, threshold: u8 },
    FullyCharged,
}

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }

    pub fn interpolate(self, end: Self, t: f32) -> Self {
        Self::new(
            self.x + (end.x - self.x) * t,
            self.y + (end.y - self.y) * t,
            self.w + (end.w - self.w) * t,
            self.h + (end.h - self.h) * t,
        )
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        if right > left && bottom > top {
            Some(Self::new(left, top, right - left, bottom - top))
        } else {
            None
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Behavior,
    Integrations,
    Privacy,
    Updates,
    Feedback,
}

impl SettingsSection {
    pub const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Behavior,
        Self::Integrations,
        Self::Privacy,
        Self::Updates,
        Self::Feedback,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Behavior => "Behavior",
            Self::Integrations => "Integrations",
            Self::Privacy => "Privacy",
            Self::Updates => "Updates",
            Self::Feedback => "Feedback",
        }
    }

    fn slot(self) -> f32 {
        self as usize as f32
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackKind {
    Bug,
    #[default]
    Feedback,
    Feature,
}

impl FeedbackKind {
    pub const ALL: [Self; 3] = [Self::Bug, Self::Feedback, Self::Feature];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bug => "Bug report",
            Self::Feedback => "Feedback",
            Self::Feature => "Feature suggestion",
        }
    }
}

pub const FEEDBACK_LIMIT: usize = 2000;

#[derive(Debug, Clone, Copy)]
pub enum SettingsChoice {
    Posture,
    Theme,
    LyricsBackdrop,
    Visibility,
    Hotkey,
    AdjustmentHotkey,
    FeedbackKind,
}

impl SettingsChoice {
    const ALL: [Self; 7] = [
        Self::Posture,
        Self::Theme,
        Self::LyricsBackdrop,
        Self::Visibility,
        Self::Hotkey,
        Self::AdjustmentHotkey,
        Self::FeedbackKind,
    ];

    fn section(self) -> SettingsSection {
        match self {
            Self::Posture | Self::Theme | Self::LyricsBackdrop => SettingsSection::Appearance,
            Self::Visibility | Self::Hotkey | Self::AdjustmentHotkey => SettingsSection::Behavior,
            Self::FeedbackKind => SettingsSection::Feedback,
        }
    }

    pub fn target(self, config: &AppConfig, feedback_kind: FeedbackKind) -> f32 {
        match self {
            Self::Posture => match config.posture {
                Posture::Notch => 0.0,
                Posture::FloatingPill => 1.0,
            },
            Self::Theme => match config.appearance_mode {
                AppearanceMode::LiquidGlass => 0.0,
                AppearanceMode::OledBlack => 1.0,
            },
            Self::LyricsBackdrop => match config.lyrics_backdrop {
                LyricsBackdrop::Aura => 0.0,
                LyricsBackdrop::Silk => 1.0,
            },
            Self::Visibility => match config.visibility_mode {
                VisibilityMode::SmartFullscreenHide => 0.0,
                VisibilityMode::AlwaysVisible => 1.0,
                VisibilityMode::AutoHideTopHover => 2.0,
            },
            Self::Hotkey => match config.toggle_hotkey {
                ToggleHotkey::CtrlShiftSpace => 0.0,
                ToggleHotkey::CtrlShiftK => 1.0,
                ToggleHotkey::CtrlShiftU => 2.0,
                ToggleHotkey::Off => 3.0,
            },
            Self::AdjustmentHotkey => config.adjustment_hotkeys as usize as f32,
            Self::FeedbackKind => feedback_kind as usize as f32,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UiToast {
    pub message: String,
    pub is_error: bool,
    pub until: Instant,
}

#[derive(Debug, Clone, Copy)]
pub struct AdjustmentFeedback {
    pub kind: AdjustmentKind,
    pub percent: Option<u8>,
    pub started: Instant,
    pub until: Instant,
}

impl AdjustmentFeedback {
    pub fn alpha(self, now: Instant) -> f32 {
        let enter = (now.saturating_duration_since(self.started).as_secs_f32() / 0.14).clamp(0.0, 1.0);
        let leave = (self.until.saturating_duration_since(now).as_secs_f32() / 0.16).clamp(0.0, 1.0);
        let t = enter.min(leave);
        t * t * (3.0 - 2.0 * t)
    }

    fn animating(self, now: Instant) -> bool {
        now < self.until && (now.saturating_duration_since(self.started) < Duration::from_millis(140)
            || self.until.saturating_duration_since(now) < Duration::from_millis(160))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitAction {
    ExpandPill,
    SelectTab(TabId),
    ToggleSettings,
    SelectSettingsSection(SettingsSection),
    SetFeedbackKind(FeedbackKind),
    FocusFeedbackMessage,
    SendFeedback,
    DismissFeedbackReply(u64),
    ToggleSaveFeedbackReport(usize),
    CheckForUpdates,
    InstallUpdate,
    ConfirmInstallUpdate,
    CancelInstallUpdate,
    DismissUpdate,
    DismissReleaseNotice,
    ReleaseNoticeFeedback,
    OpenReleaseNotice,
    Collapse,
    SetVisibility(VisibilityMode),
    SetToggleHotkey(ToggleHotkey),
    SetAdjustmentHotkeys(AdjustmentHotkeys),
    ToggleTrackpadEdgeShortcuts,
    SetPreferredMonitor(usize),
    SetPosture(Posture),
    SetAppearanceMode(AppearanceMode),
    SetLyricsBackdrop(LyricsBackdrop),
    ToggleLaunchOnStartup,
    FrostSlider,
    SelectAccent(RgbColor),
    UseWallpaperAccent,
    OpenCustomHexPrompt,
    ToggleWeatherEnabled,
    ToggleWeatherAutoLocation,
    FocusCityInput,
    SelectCitySuggestion(usize),
    ClearManualCity,
    OpenWeatherSettings,
    ToggleClipboardEnabled,
    ToggleLyricsEnabled,
    ToggleAutoUpdateChecks,
    ToggleTimerSound,
    EnableClipboardFromPrompt,
    DismissClipboardPrompt,

    // Section 2: Controls & Media
    ToggleWifi,
    ToggleBluetooth,
    OpenWifiPicker,
    OpenBluetoothPicker,
    OpenAudioPicker,
    CloseControlsSubView,
    RefreshWifi,
    RefreshBluetooth,
    RefreshAudioDevices,
    OpenSoundSettings,
    SelectWifiIdx(usize),
    SelectBluetoothIdx(usize),
    FocusWifiPassword,
    ToggleWifiPasswordVisibility,
    ConnectSelectedWifi,
    ActOnSelectedBluetooth,
    OpenWifiSettings,
    OpenBluetoothSettings,
    SelectAudioOutput(usize),
    SelectAudioInput(usize),
    ToggleMute,
    ToggleMicMute,
    ToggleNightLight,
    ToggleDarkMode,
    ToggleKeepAwake,
    ToggleKeepScreenOn,
    VolumeSlider,
    MicVolumeSlider,
    BrightnessSlider,
    CycleBrightnessMonitor(i8),
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaSeekBar,
    SeekLyricLine(usize),
    ToggleLyrics,
    ToggleLyricsLayout,
    EnableLyrics,
    NudgeLyrics(i8),

    // Section 3: Power
    RequestPower(PowerAction),
    ConfirmPower,
    CancelPower,

    // Live Events & Activities
    DismissLiveEvent,
    ToggleAgentNotchPin,
    ToggleTodayActivityView,
    OpenAgentDetails(usize),
    CloseAgentDetails,
    ToggleAgentTimeline,
    AgentTimelinePage(i32),
    AgentSessionPage(i32),
    DismissLiveActivity(usize),
    OpenLiveActivityTarget(usize),
    TriggerLiveActivityAction(u64),
    ClearRecentLiveEvents,

    // Settings -> Integrations
    SelectIntegrationAgent(LiveSource),
    ConnectIntegration(LiveSource),
    DisconnectIntegration(LiveSource),
    CopyIntegrationSnippet(LiveSource),
    TestIntegrationPing(LiveSource),
    OpenCodexHookReview,
    FocusAgentSource(LiveSource),
    OpenIntegrationsSettings,

    // Section 4: Stats
    SetStatsSort(StatsSort),
    ToggleSpeedTest,

    // Section 5: Clipboard
    FocusClipSearch,
    ClearClipSearch,
    SetClipFilter(ClipboardFilter),
    ClearUnpinnedClips,
    CopyClip(u64),
    TogglePinClip(u64),
    DeleteClip(u64),

    // Section 6: Today
    ToggleTempUnit,
    RefreshWeather,
    ToggleWeatherInfo,
    SetFocusPreset(u32),
    ToggleFocusTimer,
    ResetFocusTimer,
    OpenFocusSubView,
    CloseFocusSubView,
    FocusBreakCountDelta(i32),
    FocusBreakMinsDelta(i32),
    SkipFocusPhase,
    FocusWheelStep(i32),
    FocusWheelDrag,
    FocusHourWheelStep(i32),
    FocusHourWheelDrag,
    FocusTodoInput,
    ToggleTodo(u64),
    DeleteTodo(u64),
    ClearDoneTodos,

    // Section 7: Apps
    FocusAppsSearch,
    ClearAppsSearch,
    RefreshApps,
    LaunchApp(u64),

    // Section 8: Wallpaper
    SelectWallpaper(u64),
    ApplyWallpaper,
    RefreshWallpapers,
    PickWallpaperFolder,
    ScrollWallpapers(i32),
    ToggleWallpaperAddMode,
    PickWallpaperFiles,
    ToggleWallpaperDeleteMode,
    DeleteSelectedWallpapers,

    // Section 9: Shelf (Dropshelf)
    ToggleSelectShelfItem(u64),
    ShelfItemDrag(u64),
    DragAllShelf,
    RemoveShelfItem(u64),
    AddShelfFiles,
    ClearShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlsSubView {
    Main,
    WifiPicker,
    BluetoothPicker,
    AudioPicker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodaySubView {
    Main,
    FocusTimer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FocusPhase {
    Focus { segment: u32 },
    Break { index: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactPage {
    Idle,
    Media,
    Focus,
    Activity(usize),
}

pub const MAX_LIVE_ACTIVITIES: usize = 64;
pub const MAX_RECENT_LIVE_EVENTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiveSource {
    Antigravity,
    Claude,
    Codex,
    Cursor,
    Gemini,
    Copilot,
    Windsurf,
    Terminal,
    System,
    Custom,
}

impl LiveSource {
    pub fn is_agent(self) -> bool {
        matches!(self, Self::Antigravity | Self::Claude | Self::Codex | Self::Cursor | Self::Gemini | Self::Copilot | Self::Windsurf)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Gemini => "Gemini",
            Self::Copilot => "Copilot",
            Self::Windsurf => "Windsurf",
            Self::Terminal => "Terminal",
            Self::System => "System",
            Self::Custom => "Activity",
        }
    }

    pub fn mascot_color(
        self,
        fallback_accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    ) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        use crate::theme::rgba;
        match self {
            Self::Antigravity => rgba(77, 166, 255, 0.98), // Sky blue
            Self::Claude => rgba(232, 122, 74, 0.98),      // Orange
            Self::Codex => rgba(154, 163, 178, 0.98),      // Cool grey
            Self::Cursor => rgba(167, 139, 250, 0.98),     // Purple
            Self::Gemini => rgba(123, 140, 255, 0.98),     // Blue-violet
            Self::Copilot => rgba(56, 189, 248, 0.98),     // Cyan
            Self::Windsurf => rgba(45, 212, 191, 0.98),    // Teal
            Self::Terminal => rgba(110, 231, 183, 0.98),   // Mint-slate
            Self::System | Self::Custom => fallback_accent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveItemState {
    Info,
    Working,
    Waiting,
    Done,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveAction {
    pub id: String,
    pub label: String,
    pub is_primary: bool,
    pub is_destructive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAlertIcon {
    AudioOut,
    AudioIn,
    Wifi,
    Bluetooth,
    Download,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LiveEvent {
    pub id: String,
    pub source: LiveSource,
    pub state: LiveItemState,
    pub title: String,
    pub detail: Option<String>,
    pub progress: Option<f32>,
    pub priority: u8,
    pub started: Instant,
    pub until: Option<Instant>,
    pub sticky: bool,
    pub paused_remaining: Option<Duration>,
    pub actions: Vec<LiveAction>,
    pub target_hwnd: Option<isize>,
    pub target_url: Option<String>,
    pub system_icon: Option<SystemAlertIcon>,
}

impl LiveEvent {
    pub fn is_expired(&self, now: Instant) -> bool {
        if self.sticky || self.paused_remaining.is_some() {
            return false;
        }
        self.until.is_some_and(|u| now >= u)
    }

    pub fn remaining_frac(&self, now: Instant) -> Option<f32> {
        if self.sticky {
            return None;
        }
        let until = self.until?;
        let total = until.saturating_duration_since(self.started).as_secs_f32();
        if total <= 0.001 {
            return Some(0.0);
        }
        let rem = self
            .paused_remaining
            .unwrap_or_else(|| until.saturating_duration_since(now))
            .as_secs_f32();
        Some((rem / total).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LiveActivity {
    pub id: String,
    pub source: LiveSource,
    pub state: LiveItemState,
    pub title: String,
    pub detail: Option<String>,
    pub progress: Option<f32>,
    pub started: Instant,
    pub started_unix_ms: u64,
    pub updated: Instant,
    pub actions: Vec<LiveAction>,
    pub target_hwnd: Option<isize>,
    pub target_url: Option<String>,
    pub telemetry: AgentTelemetry,
}

impl LiveActivity {
    pub fn session_id(&self) -> &str {
        crate::sys::agents::hook_session_id(&self.id)
    }

    pub fn is_approval_request(&self) -> bool {
        self.source.is_agent() && self.session_id() != self.id
    }

    pub fn is_pending_agent_approval(&self) -> bool {
        self.source.is_agent()
            && self.state == LiveItemState::Waiting
            && self.actions.iter().any(|action| action.id == "allow")
            && self.actions.iter().any(|action| action.id == "deny")
    }

    /// Includes a permission decision that has been sent but not yet acknowledged.
    pub fn is_unresolved_agent_approval(&self) -> bool {
        self.is_pending_agent_approval() || (self.is_approval_request() && self.state == LiveItemState::Waiting)
    }

    pub fn is_working_station_item(&self) -> bool {
        matches!(
            self.state,
            LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
        )
    }

    /// Lower values surface first in Working Station (approvals always take Page 1).
    pub fn station_priority(&self) -> u8 {
        if self.is_unresolved_agent_approval() {
            0
        } else if matches!(self.state, LiveItemState::Waiting | LiveItemState::Error) {
            1
        } else {
            2
        }
    }

    pub fn has_token_telemetry(&self) -> bool {
        self.telemetry.input_tokens.is_some()
            || self.telemetry.output_tokens.is_some()
            || self.telemetry.cached_tokens.is_some()
    }

    pub fn has_context_telemetry(&self) -> bool {
        self.telemetry.context_percent.is_some_and(|p| p.is_finite())
            || self.progress.is_some_and(|p| p.is_finite())
    }

    /// Exact logical DIP height of this card in Today -> Live Working Station.
    pub fn working_card_height(&self, has_limits: bool) -> f32 {
        if self.is_unresolved_agent_approval() {
            return 102.0;
        }
        let has_telemetry = self.has_token_telemetry() || self.has_context_telemetry();
        // Top pad (10) + Header band (38) + Footer action row (21) + bottom pad (9)
        let mut h = 78.0;
        if has_telemetry {
            // Hairline gap (5) + divider/gap (6) + telemetry strip (36)
            h += 47.0;
        }
        if has_limits {
            // Gap before rate-limit meters (7) + paired meter row (24)
            h += 31.0;
        }
        // Gap before footer actions (6)
        h += 6.0;
        h
    }
}

/// Optional values reported by the agent. Missing values remain unknown.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AgentTelemetry {
    pub session: Option<String>,
    pub hook_event: Option<String>,
    pub project: Option<String>,
    pub model: Option<String>,
    pub tool: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub context_percent: Option<f32>,
    pub limit_percent: Option<f32>,
    pub limit_reset: Option<String>,
    pub secondary_limit_percent: Option<f32>,
    pub secondary_limit_reset: Option<String>,
}

impl AgentTelemetry {
    fn fill_missing(&mut self, previous: &Self) {
        if self.project.is_none() { self.project = previous.project.clone(); }
        if self.model.is_none() { self.model = previous.model.clone(); }
        if self.session.is_none() { self.session = previous.session.clone(); }
        if self.input_tokens.is_none() { self.input_tokens = previous.input_tokens; }
        if self.output_tokens.is_none() { self.output_tokens = previous.output_tokens; }
        if self.cached_tokens.is_none() { self.cached_tokens = previous.cached_tokens; }
        if self.context_percent.is_none() { self.context_percent = previous.context_percent; }
        if self.limit_percent.is_none() { self.limit_percent = previous.limit_percent; }
        if self.limit_reset.is_none() { self.limit_reset = previous.limit_reset.clone(); }
        if self.secondary_limit_percent.is_none() { self.secondary_limit_percent = previous.secondary_limit_percent; }
        if self.secondary_limit_reset.is_none() { self.secondary_limit_reset = previous.secondary_limit_reset.clone(); }
    }
}

#[derive(Debug, Clone)]
pub struct AgentHistoryEntry {
    pub at: Instant,
    pub state: LiveItemState,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusBannerKind {
    BreakStarted {
        elapsed_mins: u32,
        break_mins: u32,
        break_num: u32,
        total_breaks: u32,
    },
    BreakEnded {
        next_part: u32,
        total_parts: u32,
        segment_mins: u32,
    },
    SessionComplete {
        focus_mins: u32,
        breaks_taken: u32,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: HitAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveDrag {
    Frost,
    Volume,
    MicVolume,
    Brightness,
    MediaSeek,
    FocusWheel,
    FocusHourWheel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextEdit {
    pub cursor: usize,
    pub anchor: usize,
}

impl TextEdit {
    pub fn reset_to(&mut self, len: usize) {
        self.cursor = len;
        self.anchor = len;
    }

    pub fn clamp_to(&mut self, len: usize) {
        self.cursor = self.cursor.min(len);
        self.anchor = self.anchor.min(len);
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        if self.cursor == self.anchor {
            None
        } else if self.cursor < self.anchor {
            Some((self.cursor, self.anchor))
        } else {
            Some((self.anchor, self.cursor))
        }
    }

    pub fn select_all(&mut self, len: usize) {
        self.anchor = 0;
        self.cursor = len;
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((s, _)) = self.selection() {
                self.cursor = s;
                self.anchor = s;
                return;
            }
        }
        self.cursor = self.cursor.saturating_sub(1);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn move_right(&mut self, len: usize, extend: bool) {
        if !extend {
            if let Some((_, e)) = self.selection() {
                self.cursor = e;
                self.anchor = e;
                return;
            }
        }
        self.cursor = (self.cursor + 1).min(len);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn move_home(&mut self, extend: bool) {
        self.cursor = 0;
        if !extend {
            self.anchor = 0;
        }
    }

    pub fn move_end(&mut self, len: usize, extend: bool) {
        self.cursor = len;
        if !extend {
            self.anchor = len;
        }
    }

    fn char_to_byte(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    }

    pub fn selected_text<'a>(&self, s: &'a str) -> Option<&'a str> {
        let (start, end) = self.selection()?;
        let sb = Self::char_to_byte(s, start);
        let eb = Self::char_to_byte(s, end);
        Some(&s[sb..eb])
    }

    pub fn delete_selection(&mut self, s: &mut String) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        let sb = Self::char_to_byte(s, start);
        let eb = Self::char_to_byte(s, end);
        s.drain(sb..eb);
        self.cursor = start;
        self.anchor = start;
        true
    }

    pub fn insert_str(&mut self, s: &mut String, text: &str, max_chars: usize) -> bool {
        let before = s.clone();
        self.delete_selection(s);
        let cur_chars = s.chars().count();
        let room = max_chars.saturating_sub(cur_chars);
        if room > 0 && !text.is_empty() {
            let chunk: String = text.chars().take(room).collect();
            let inserted = chunk.chars().count();
            let byte_pos = Self::char_to_byte(s, self.cursor);
            s.insert_str(byte_pos, &chunk);
            self.cursor += inserted;
            self.anchor = self.cursor;
        }
        *s != before
    }

    pub fn backspace(&mut self, s: &mut String) -> bool {
        if self.delete_selection(s) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let target = self.cursor - 1;
        let sb = Self::char_to_byte(s, target);
        let eb = Self::char_to_byte(s, self.cursor);
        s.drain(sb..eb);
        self.cursor = target;
        self.anchor = target;
        true
    }

    pub fn delete_forward(&mut self, s: &mut String) -> bool {
        if self.delete_selection(s) {
            return true;
        }
        let len = s.chars().count();
        if self.cursor >= len {
            return false;
        }
        let sb = Self::char_to_byte(s, self.cursor);
        let eb = Self::char_to_byte(s, self.cursor + 1);
        s.drain(sb..eb);
        true
    }

    pub fn delete_selection_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        let s = start.min(buf.len());
        let e = end.min(buf.len());
        buf.drain(s..e);
        self.cursor = s;
        self.anchor = s;
        true
    }

    pub fn insert_u16(&mut self, buf: &mut Vec<u16>, units: &[u16], max_len: usize) -> bool {
        let changed_sel = self.delete_selection_u16(buf);
        let room = max_len.saturating_sub(buf.len());
        let take = units.len().min(room);
        if take > 0 {
            let pos = self.cursor.min(buf.len());
            buf.splice(pos..pos, units[..take].iter().copied());
            self.cursor = pos + take;
            self.anchor = self.cursor;
            return true;
        }
        changed_sel
    }

    pub fn backspace_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        if self.delete_selection_u16(buf) {
            return true;
        }
        if self.cursor == 0 || buf.is_empty() {
            return false;
        }
        let pos = self.cursor.min(buf.len());
        let mut start = pos - 1;
        if (0xDC00..=0xDFFF).contains(&buf[start])
            && start > 0
            && (0xD800..=0xDBFF).contains(&buf[start - 1])
        {
            start -= 1;
        }
        buf.drain(start..pos);
        self.cursor = start;
        self.anchor = start;
        true
    }

    pub fn delete_forward_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        if self.delete_selection_u16(buf) {
            return true;
        }
        let pos = self.cursor.min(buf.len());
        if pos >= buf.len() {
            return false;
        }
        let mut end = pos + 1;
        if (0xD800..=0xDBFF).contains(&buf[pos])
            && end < buf.len()
            && (0xDC00..=0xDFFF).contains(&buf[end])
        {
            end += 1;
        }
        buf.drain(pos..end);
        true
    }
}

pub struct AppState {
    pub config: AppConfig,
    pub expanded: bool,
    pub active_tab: TabId,
    pub last_non_lyrics_tab: TabId,
    pub settings_open: bool,
    pub settings_section: SettingsSection,
    settings_section_pill: StretchyPill,
    pub feedback_kind: FeedbackKind,
    pub feedback_message: Vec<u16>,
    pub feedback_input_active: bool,
    pub feedback_status: crate::sys::feedback::FeedbackStatus,
    pub feedback_cooldown_until: Option<Instant>,
    pub feedback_last_sent_text: String,
    pub feedback_store: crate::sys::feedback::FeedbackStore,
    pub feedback_submit_slot: crate::sys::feedback::SubmitSlot,
    pub feedback_replies_slot: crate::sys::feedback::RepliesSlot,
    pub feedback_scroll_target: f32,
    pub feedback_scroll_anim: f32,
    pub feedback_max_scroll: f32,
    pub behavior_scroll_target: f32,
    pub behavior_scroll_anim: f32,
    pub behavior_max_scroll: f32,
    pub is_christmas_window: bool,
    pub dev_msg_banner_started: Option<Instant>,
    pub dev_msg_banner_until: Option<Instant>,
    settings_choice_pills: [StretchyPill; SettingsChoice::ALL.len()],
    pub update_status: UpdateStatus,
    pub update_confirm_open: bool,
    pub update_prompt_pending: bool,
    pub update_prompt_active: bool,
    pub release_notice_pending: bool,
    pub release_notice_active: bool,
    pub hotkey_error: Option<String>,
    pub adjustment_hotkey_error: Option<&'static str>,
    pub trackpad_registration_error: bool,
    pub adjustment_feedback: Option<AdjustmentFeedback>,
    pub monitors: Vec<MonitorEntry>,
    pub monitor_pill: StretchyPill,
    pub text_edit: TextEdit,
    pub text_edit_field: u8,
    pub toast: Option<UiToast>,
    pub last_notice_id: u64,

    // Live hardware/media state synced from background SystemWorker
    pub live: LiveSnapshot,
    pub controls_view: ControlsSubView,
    pub picker_scroll_target: f32,
    pub picker_scroll_anim: f32,
    pub picker_max_scroll: f32,
    pub audio_out_scroll_target: f32,
    pub audio_out_scroll_anim: f32,
    pub audio_out_max_scroll: f32,
    pub audio_out_list_rect: Option<RectF>,
    pub audio_in_scroll_target: f32,
    pub audio_in_scroll_anim: f32,
    pub audio_in_max_scroll: f32,
    pub audio_in_list_rect: Option<RectF>,
    pub audio_out_pill: StretchyPill,
    pub audio_out_pill_init: bool,
    pub audio_in_pill: StretchyPill,
    pub audio_in_pill_init: bool,
    pub audio_device_active_t: HashMap<String, f32>,
    pub selected_wifi_ssid: Option<String>,
    pub selected_bluetooth_address: Option<u64>,
    pub wifi_password: String,
    pub wifi_password_active: bool,
    pub wifi_password_visible: bool,
    pub spring_picker_detail: Spring,
    pub wave_phase: f32,

    // Fullscreen auto-hide & top-edge peek state
    pub fullscreen_active: bool,
    pub peeking: bool,

    // Smooth spring-driven animation values
    pub anim_w: f32,
    pub anim_h: f32,
    pub hide_progress: f32,
    pub monitor_switching: bool,
    pub expand_progress: f32,
    pub spring_w: Spring,
    pub spring_h: Spring,
    pub spring_hide: Spring,
    pub spring_expand: Spring,
    pub spring_settings: Spring,
    pub spring_media: Spring,
    compact_focus_selected: bool,
    pub spring_tab: Spring,
    lyrics_tab_spring: Spring,
    pub spring_power_confirm: Spring,

    // Sliding tab pill & tab-switch transition state
    pub previous_view: Option<PanelView>,
    pub previous_size: (f32, f32),
    pub compact_origin: (f32, f32),
    pub artwork_mix: f32,
    pub tab_dir: f32,
    pub tab_pill_target: Option<(f32, f32)>,
    pub tab_pill: StretchyPill,
    pub tab_pill_init: bool,

    // Reactive audio bars, dynamic album-art accent & ambient pulse
    pub spectrum: Arc<AudioSpectrum>,
    pub wave_bars: [f32; 5],
    pub beat_kick: f32,
    pub liquid_phase: f32,
    pub liquid_pulse: f32,
    pub pulse_phase: f32,
    pub media_avg_accent: Option<RgbColor>,
    pub wallpaper_accent_seeded: bool,
    pub accent_rgb: [f32; 3],
    pub appearance_oled_anim: f32,
    pub spring_posture: Spring,
    pub posture_anim: f32,

    // Per-control hover, toggle & click-press micro-animations
    pub hover_anim: HashMap<u64, f32>,
    pub toggle_anim: HashMap<u64, f32>,
    pub toggle_knob_anim: HashMap<u64, StretchyPill>,
    pub toggle_targets: HashMap<u64, bool>,
    pub press_anim: Option<(u64, f32)>,
    pub frost_anim: f32,
    pub volume_anim: f32,
    pub brightness_anim: f32,
    pub active_monitor_device: String,
    pub brightness_monitor_override: Option<String>,
    pub mic_volume_anim: f32,
    pub volume_fluid: FluidSliderState,
    pub brightness_fluid: FluidSliderState,
    pub mic_volume_fluid: FluidSliderState,
    pub cpu_anim: f32,
    pub gpu_anim: f32,
    pub ram_anim: f32,
    pub wp_carousel_rect: Option<RectF>,

    pub mouse_pos: Option<(f32, f32)>,
    pub hover_action: Option<HitAction>,
    pub hit_regions: Vec<HitRegion>,

    // Interactive slider drag targets
    pub frost_slider_rect: Option<RectF>,
    pub volume_slider_rect: Option<RectF>,
    pub mic_volume_slider_rect: Option<RectF>,
    pub brightness_slider_rect: Option<RectF>,
    pub active_drag: Option<ActiveDrag>,

    // Section 3: Power safety confirmation
    pub pending_power: Option<PowerAction>,

    // Section 4: Stats sort mode
    pub stats_sort: StatsSort,
    pub stats_sort_pill: StretchyPill,

    // Section 5: Clipboard state
    pub clip_filter: ClipboardFilter,
    pub clip_filter_pill: StretchyPill,
    pub clip_search: String,
    pub clip_search_active: bool,
    pub clip_scroll_target: f32,
    pub clip_scroll_anim: f32,
    pub clip_max_scroll: f32,
    pub clip_copied_flash: Option<(u64, Instant)>,

    // Section 6: Today (Focus Timer & Quick To-Dos)
    pub today_view: TodaySubView,
    pub focus_duration_secs: u32,
    pub focus_remaining_secs: f32,
    pub focus_running: bool,
    pub focus_has_started: bool,
    pub focus_break_count: u32,
    pub focus_break_duration_secs: u32,
    pub focus_phase: FocusPhase,
    pub focus_phase_duration_secs: u32,
    pub focus_phase_remaining_secs: f32,
    pub focus_progress_anim: f32,
    pub focus_active_anim: f32,
    pub focus_glow_anim: f32,
    pub focus_sound_anim: f32,
    pub focus_clock_anim: f32,
    pub focus_clock_sliding: bool,
    pub focus_today_preset_pill: StretchyPill,
    pub focus_today_preset_alpha: f32,
    pub focus_sub_preset_pill: StretchyPill,
    pub focus_sub_preset_alpha: f32,
    pub focus_today_title_cur: String,
    pub focus_today_title_prev: Option<String>,
    pub spring_focus_today_title: Spring,
    pub focus_btn_cur: String,
    pub focus_btn_prev: Option<String>,
    pub spring_focus_btn: Spring,
    pub focus_badge_cur: String,
    pub focus_badge_prev: Option<String>,
    pub spring_focus_badge: Spring,
    pub focus_wheel_pos: f32,
    pub focus_wheel_target: f32,
    pub focus_wheel_drag_start_y: f32,
    pub focus_wheel_drag_start_val: f32,
    pub focus_wheel_rect: Option<RectF>,
    pub focus_hour_wheel_pos: f32,
    pub focus_hour_wheel_target: f32,
    pub focus_hour_wheel_drag_start_y: f32,
    pub focus_hour_wheel_drag_start_val: f32,
    pub focus_hour_wheel_rect: Option<RectF>,
    pub focus_wheel_accum: f32,
    pub focus_wheel_accum_is_hour: bool,
    pub focus_wheel_accum_at: Instant,
    pub spring_focus_breaks_num: Spring,
    pub focus_breaks_prev: Option<String>,
    pub focus_breaks_dir: f32,
    pub spring_focus_break_dur_num: Spring,
    pub focus_break_dur_prev: Option<String>,
    pub focus_break_dur_dir: f32,
    pub focus_last_tick: Instant,
    pub focus_finished_flash: Option<Instant>,
    pub focus_sound_pending: Option<crate::sys::timer_sound::FocusSoundKind>,
    pub focus_banner: Option<FocusBannerKind>,
    pub focus_banner_started: Option<Instant>,
    pub focus_banner_until: Option<Instant>,
    pub focus_banner_phase: f32,
    pub live_events: Vec<LiveEvent>,
    pub live_activities: Vec<LiveActivity>,
    pub recent_live_events: Vec<LiveEvent>,
    pub live_anim_phase: f32,
    pub compact_activity_id: Option<String>,
    pub today_activity_view: bool,
    pub selected_agent_activity: Option<String>,
    pub agent_timeline: bool,
    pub agent_timeline_page: usize,
    pub agent_details_pill: StretchyPill,
    // Curved iOS-quality springs for Today -> Live, Details, Timeline & Settings -> Integrations.
    pub today_live_subview_spring: Spring,
    pub agent_details_spring: Spring,
    pub agent_timeline_spring: Spring,
    pub agent_page_slide: Spring,
    pub agent_timeline_page_slide: Spring,
    pub agent_limit_tip_spring: Spring,
    pub agent_limit_tip_cache: Option<(u8, RectF, Vec<String>)>,
    pub agent_limit_tip_active: bool,
    pub integration_detail_spring: Spring,
    pub integration_blob_spring: Spring,
    pub agent_gauge_anim: HashMap<u64, f32>,
    pub agent_gauge_targets: HashMap<u64, f32>,
    pub live_card_y_spring: HashMap<String, Spring>,
    pub live_card_y_targets: HashMap<String, f32>,
    pub live_card_enter_spring: HashMap<String, Spring>,
    pub live_recent_alpha: HashMap<String, f32>,
    pub agent_session_page: usize,
    pub agent_history: HashMap<String, Vec<AgentHistoryEntry>>,
    pub selected_integration_agent: LiveSource,
    pub integrations_claude_connected: bool,
    pub integrations_codex_connected: bool,
    pub integrations_antigravity_connected: bool,
    pub integrations_cursor_connected: bool,
    pub integrations_gemini_connected: bool,
    pub integrations_copilot_connected: bool,
    pub integrations_windsurf_connected: bool,
    pub last_agent_hook: HashMap<LiveSource, Instant>,
    agent_completion_times: HashMap<String, u64>,
    pub pending_agent_prompts: HashMap<String, LiveActivity>,
    pub running_agent_apps: Vec<LiveSource>,
    pub agent_done_until: [Option<Instant>; 10],
    pub live_card_alpha: HashMap<String, f32>,
    pub live_fp_seeded: bool,
    pub live_prev_output_device: Option<String>,
    pub live_prev_input_device: Option<String>,
    pub live_prev_wifi_on: Option<bool>,
    pub live_prev_wifi_ssid: Option<String>,
    pub live_prev_bt_connected: Vec<(u64, String)>,
    pub live_bt_seeded: bool,
    pub live_prev_download_name: Option<String>,
    pub todo_input_active: bool,
    pub weather_info_open: bool,
    pub weather_spin_angle: f32,
    pub caret_started: Instant,
    pub todo_buffer: String,
    pub todo_scroll_target: f32,
    pub todo_scroll_anim: f32,
    pub todo_max_scroll: f32,

    // Section 7: Apps launcher
    pub apps_search: String,
    pub apps_search_active: bool,
    pub apps_scroll_target: f32,
    pub apps_scroll_anim: f32,
    pub apps_max_scroll: f32,

    // Section 8: Wallpaper carousel (slot units: integer = centered card index)
    pub wp_selected_id: Option<u64>,
    pub wp_scroll_target: f32,
    pub wp_scroll_anim: f32,
    pub wp_scroll_vel: f32,
    pub wp_max_scroll: f32,
    pub wp_snap_at: Option<Instant>,
    pub wp_carousel_init: bool,
    pub wp_glow_t: f32,
    pub wp_add_mode: bool,
    pub wp_add_drag_hover: bool,
    pub wp_add_anim: f32,
    pub wp_delete_mode: bool,
    pub wp_del_mode_anim: f32,
    pub wp_selected_for_delete: HashSet<u64>,
    pub wp_del_border_anim: HashMap<u64, f32>,

    // Section 9: Shelf (Dropshelf)
    pub shelf_drag_hover: bool,
    pub shelf_selected: HashSet<u64>,
    pub shelf_scroll_target: f32,
    pub shelf_scroll_anim: f32,
    pub shelf_max_scroll: f32,

    // Custom hex & manual city input mode inside Settings
    pub hex_input_active: bool,
    pub hex_buffer: String,
    pub hex_error: bool,
    pub city_input_active: bool,
    pub city_buffer: String,
    pub city_search_loading: bool,
    pub city_search_due: Option<Instant>,
    pub city_highlight_idx: usize,
    pub city_search_seq_seen: u64,
    pub city_search_query_sent: String,

    // Synced compact-notch lyrics & live timeline interpolation
    pub lyrics_mode: bool,
    pub lyrics_hold_until: Option<Instant>,
    pub media_pos_anchor: f64,
    pub media_pos_time: Instant,
    pub media_playback_rate: f64,
    pub media_clock_slew: f64,
    pub media_seek_rect: Option<RectF>,
    pub media_seek_preview_ratio: Option<f32>,
    pub media_seek_anim: Spring,
    pub media_seek_anim_init: bool,
    pub media_seek_has_dragged: bool,
    pub pending_seek: Option<(f64, Instant)>,
    pub lyric_manual_scroll: Option<(f32, Instant)>,
    pub active_lyric_idx: Option<usize>,
    pub spring_lyric: Spring,
    pub lyric_scroll_pos: f32,
    pub lyric_scroll_vel: f32,
    pub lyric_returning: bool,
    pub lyric_display_width: f32,
    pub previous_lyric: Option<usize>,
    pub lyric_offset_secs: f64,
    pub lyric_nudge_prev: Option<String>,
    pub lyric_nudge_dir: f32,
    pub spring_lyric_nudge: Spring,
    pub lyric_nudged_for_track: bool,
    pub lyric_offsets: LyricOffsetStore,

    pub last_tick: Instant,
    pub dirty: bool,
    pub peek_grace_until: Option<Instant>,

    // Compact idle clock & battery event banner animations
    pub idle_time_str: String,
    pub battery_banner: Option<BatteryBannerKind>,
    pub battery_banner_started: Option<Instant>,
    pub battery_banner_until: Option<Instant>,
    pub battery_anim_phase: f32,
    prev_power_sample: Option<(bool, bool, u8)>,
    last_low_warn_threshold: Option<u8>,
}

#[derive(Clone, Copy, Debug)]
pub enum PanelView {
    UpdatePrompt,
    ReleaseNotice,
    Settings(SettingsSection),
    Lyrics(LyricsLayout),
    ControlsPicker(ControlsSubView),
    FocusTimer,
    Tab(TabId),
}

impl PanelView {
    pub fn is_prompt(self) -> bool {
        matches!(self, Self::UpdatePrompt | Self::ReleaseNotice)
    }
}

pub const RELEASE_NOTICE_VERSION: &str = "0.4.0";

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        let init_accent = [
            config.accent.r as f32,
            config.accent.g as f32,
            config.accent.b as f32,
        ];
        let init_oled = if config.appearance_mode == AppearanceMode::OledBlack {
            1.0
        } else {
            0.0
        };
        let init_focus_sound = if config.timer_sound_enabled { 1.0 } else { 0.0 };
        let init_posture = if config.posture == Posture::FloatingPill {
            1.0
        } else {
            0.0
        };
        let settings_choice_pills = SettingsChoice::ALL.map(|choice| {
            let p = choice.target(&config, FeedbackKind::default());
            StretchyPill::new(p, p + 1.0)
        });
        let init_frost = config.glass_frost.clamp(0.0, 1.0);
        Self {
            config,
            expanded: false,
            active_tab: TabId::Controls,
            last_non_lyrics_tab: TabId::Controls,
            settings_open: false,
            settings_section: SettingsSection::Appearance,
            settings_section_pill: StretchyPill::new(0.0, 1.0),
            feedback_kind: FeedbackKind::default(),
            feedback_message: Vec::new(),
            feedback_input_active: false,
            feedback_status: Default::default(),
            feedback_cooldown_until: None,
            feedback_last_sent_text: String::new(),
            feedback_store: crate::sys::feedback::FeedbackStore::default(),
            feedback_submit_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            feedback_replies_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            feedback_scroll_target: 0.0,
            feedback_scroll_anim: 0.0,
            feedback_max_scroll: 0.0,
            behavior_scroll_target: 0.0,
            behavior_scroll_anim: 0.0,
            behavior_max_scroll: 0.0,
            is_christmas_window: crate::sys::today::is_christmas_window(),
            dev_msg_banner_started: None,
            dev_msg_banner_until: None,
            settings_choice_pills,
            update_status: UpdateStatus::Idle,
            update_confirm_open: false,
            update_prompt_pending: false,
            update_prompt_active: false,
            release_notice_pending: false,
            release_notice_active: false,
            hotkey_error: None,
            adjustment_hotkey_error: None,
            trackpad_registration_error: false,
            adjustment_feedback: None,
            monitors: Vec::new(),
            monitor_pill: StretchyPill::new(0.0, 1.0),
            text_edit: TextEdit::default(),
            text_edit_field: 0,
            toast: None,
            last_notice_id: 0,
            live: LiveSnapshot::default(),
            controls_view: ControlsSubView::Main,
            picker_scroll_target: 0.0,
            picker_scroll_anim: 0.0,
            picker_max_scroll: 0.0,
            audio_out_scroll_target: 0.0,
            audio_out_scroll_anim: 0.0,
            audio_out_max_scroll: 0.0,
            audio_out_list_rect: None,
            audio_in_scroll_target: 0.0,
            audio_in_scroll_anim: 0.0,
            audio_in_max_scroll: 0.0,
            audio_in_list_rect: None,
            audio_out_pill: StretchyPill::new(0.0, 1.0),
            audio_out_pill_init: false,
            audio_in_pill: StretchyPill::new(0.0, 1.0),
            audio_in_pill_init: false,
            audio_device_active_t: HashMap::new(),
            selected_wifi_ssid: None,
            selected_bluetooth_address: None,
            wifi_password: String::new(),
            wifi_password_active: false,
            wifi_password_visible: false,
            spring_picker_detail: Spring::new(1.0),
            wave_phase: 0.0,
            fullscreen_active: false,
            peeking: false,
            anim_w: metrics::COMPACT_WIDTH,
            anim_h: metrics::COMPACT_HEIGHT,
            hide_progress: 0.0,
            monitor_switching: false,
            expand_progress: 0.0,
            spring_w: Spring::new(metrics::COMPACT_WIDTH),
            spring_h: Spring::new(metrics::COMPACT_HEIGHT),
            spring_hide: Spring::new(0.0),
            spring_expand: Spring::new(0.0),
            spring_settings: Spring::new(0.0),
            spring_media: Spring::new(0.0),
            compact_focus_selected: false,
            spring_tab: Spring::new(1.0),
            lyrics_tab_spring: Spring::new(0.0),
            spring_power_confirm: Spring::new(0.0),
            previous_view: None,
            previous_size: (0.0, 0.0),
            compact_origin: (metrics::COMPACT_WIDTH, metrics::COMPACT_HEIGHT),
            artwork_mix: 1.0,
            tab_dir: 1.0,
            tab_pill_target: None,
            tab_pill: StretchyPill::new(0.0, 0.0),
            tab_pill_init: false,
            spectrum: AudioSpectrum::new_idle(),
            wave_bars: [0.18; 5],
            beat_kick: 0.0,
            liquid_phase: 0.0,
            liquid_pulse: 0.0,
            pulse_phase: 0.0,
            media_avg_accent: None,
            wallpaper_accent_seeded: false,
            accent_rgb: init_accent,
            appearance_oled_anim: init_oled,
            spring_posture: Spring::new(init_posture),
            posture_anim: init_posture,
            hover_anim: HashMap::with_capacity(16),
            toggle_anim: HashMap::with_capacity(16),
            toggle_knob_anim: HashMap::with_capacity(16),
            toggle_targets: HashMap::with_capacity(16),
            press_anim: None,
            frost_anim: init_frost,
            volume_anim: 0.5,
            brightness_anim: 0.5,
            active_monitor_device: String::new(),
            brightness_monitor_override: None,
            mic_volume_anim: 0.8,
            volume_fluid: FluidSliderState::new(0.5),
            brightness_fluid: FluidSliderState::new(0.5),
            mic_volume_fluid: FluidSliderState::new(0.8),
            cpu_anim: 0.0,
            gpu_anim: 0.0,
            ram_anim: 0.0,
            wp_carousel_rect: None,
            mouse_pos: None,
            hover_action: None,
            hit_regions: Vec::with_capacity(64),
            frost_slider_rect: None,
            volume_slider_rect: None,
            mic_volume_slider_rect: None,
            brightness_slider_rect: None,
            active_drag: None,
            pending_power: None,
            stats_sort: StatsSort::Ram,
            stats_sort_pill: StretchyPill::new(1.0, 2.0),
            clip_filter: ClipboardFilter::All,
            clip_filter_pill: StretchyPill::new(0.0, 1.0),
            clip_search: String::new(),
            clip_search_active: false,
            clip_scroll_target: 0.0,
            clip_scroll_anim: 0.0,
            clip_max_scroll: 0.0,
            clip_copied_flash: None,
            today_view: TodaySubView::Main,
            focus_duration_secs: 25 * 60,
            focus_remaining_secs: (25 * 60) as f32,
            focus_running: false,
            focus_has_started: false,
            focus_break_count: 0,
            focus_break_duration_secs: 2 * 60,
            focus_phase: FocusPhase::Focus { segment: 0 },
            focus_phase_duration_secs: 25 * 60,
            focus_phase_remaining_secs: (25 * 60) as f32,
            focus_progress_anim: 0.0,
            focus_active_anim: 0.0,
            focus_glow_anim: 0.0,
            focus_sound_anim: init_focus_sound,
            focus_clock_anim: 1500.0,
            focus_clock_sliding: false,
            focus_today_preset_pill: StretchyPill::new(2.0, 3.0),
            focus_today_preset_alpha: 1.0,
            focus_sub_preset_pill: StretchyPill::new(1.0, 2.0),
            focus_sub_preset_alpha: 1.0,
            focus_today_title_cur: "Focus Timer".to_string(),
            focus_today_title_prev: None,
            spring_focus_today_title: Spring::new(1.0),
            focus_btn_cur: "Start".to_string(),
            focus_btn_prev: None,
            spring_focus_btn: Spring::new(1.0),
            focus_badge_cur: "Ready".to_string(),
            focus_badge_prev: None,
            spring_focus_badge: Spring::new(1.0),
            focus_wheel_pos: 25.0,
            focus_wheel_target: 25.0,
            focus_wheel_drag_start_y: 0.0,
            focus_wheel_drag_start_val: 25.0,
            focus_wheel_rect: None,
            focus_hour_wheel_pos: 0.0,
            focus_hour_wheel_target: 0.0,
            focus_hour_wheel_drag_start_y: 0.0,
            focus_hour_wheel_drag_start_val: 0.0,
            focus_hour_wheel_rect: None,
            focus_wheel_accum: 0.0,
            focus_wheel_accum_is_hour: false,
            focus_wheel_accum_at: Instant::now(),
            spring_focus_breaks_num: Spring::new(1.0),
            focus_breaks_prev: None,
            focus_breaks_dir: 1.0,
            spring_focus_break_dur_num: Spring::new(1.0),
            focus_break_dur_prev: None,
            focus_break_dur_dir: 1.0,
            focus_last_tick: Instant::now(),
            focus_finished_flash: None,
            focus_sound_pending: None,
            focus_banner: None,
            focus_banner_started: None,
            focus_banner_until: None,
            focus_banner_phase: 0.0,
            live_events: Vec::new(),
            live_activities: Vec::new(),
            recent_live_events: Vec::new(),
            live_anim_phase: 0.0,
            compact_activity_id: None,
            today_activity_view: false,
            selected_agent_activity: None,
            agent_timeline: false,
            agent_timeline_page: 0,
            agent_details_pill: StretchyPill::new(0.0, 1.0),
            today_live_subview_spring: Spring::new(0.0),
            agent_details_spring: Spring::new(0.0),
            agent_timeline_spring: Spring::new(0.0),
            agent_page_slide: Spring::new(0.0),
            agent_timeline_page_slide: Spring::new(0.0),
            agent_limit_tip_spring: Spring::new(0.0),
            agent_limit_tip_cache: None,
            agent_limit_tip_active: false,
            integration_detail_spring: Spring::new(1.0),
            integration_blob_spring: Spring::new(1.0),
            agent_gauge_anim: HashMap::new(),
            agent_gauge_targets: HashMap::new(),
            live_card_y_spring: HashMap::new(),
            live_card_y_targets: HashMap::new(),
            live_card_enter_spring: HashMap::new(),
            live_recent_alpha: HashMap::new(),
            agent_session_page: 0,
            agent_history: HashMap::new(),
            selected_integration_agent: LiveSource::Claude,
            integrations_claude_connected: false,
            integrations_codex_connected: false,
            integrations_antigravity_connected: false,
            integrations_cursor_connected: false,
            integrations_gemini_connected: false,
            integrations_copilot_connected: false,
            integrations_windsurf_connected: false,
            last_agent_hook: HashMap::new(),
            agent_completion_times: HashMap::new(),
            pending_agent_prompts: HashMap::new(),
            running_agent_apps: Vec::new(),
            agent_done_until: [None; 10],
            live_card_alpha: HashMap::new(),
            live_fp_seeded: false,
            live_prev_output_device: None,
            live_prev_input_device: None,
            live_prev_wifi_on: None,
            live_prev_wifi_ssid: None,
            live_prev_bt_connected: Vec::new(),
            live_bt_seeded: false,
            live_prev_download_name: None,
            todo_input_active: false,
            weather_info_open: false,
            weather_spin_angle: 0.0,
            caret_started: Instant::now(),
            todo_buffer: String::new(),
            todo_scroll_target: 0.0,
            todo_scroll_anim: 0.0,
            todo_max_scroll: 0.0,
            apps_search: String::new(),
            apps_search_active: false,
            apps_scroll_target: 0.0,
            apps_scroll_anim: 0.0,
            apps_max_scroll: 0.0,
            wp_selected_id: None,
            wp_scroll_target: 0.0,
            wp_scroll_anim: 0.0,
            wp_scroll_vel: 0.0,
            wp_max_scroll: 0.0,
            wp_snap_at: None,
            wp_carousel_init: false,
            wp_glow_t: 0.0,
            wp_add_mode: false,
            wp_add_drag_hover: false,
            wp_add_anim: 0.0,
            wp_delete_mode: false,
            wp_del_mode_anim: 0.0,
            wp_selected_for_delete: HashSet::new(),
            wp_del_border_anim: HashMap::new(),
            shelf_drag_hover: false,
            shelf_selected: HashSet::new(),
            shelf_scroll_target: 0.0,
            shelf_scroll_anim: 0.0,
            shelf_max_scroll: 0.0,
            hex_input_active: false,
            hex_buffer: String::new(),
            hex_error: false,
            city_input_active: false,
            city_buffer: String::new(),
            city_search_loading: false,
            city_search_due: None,
            city_highlight_idx: 0,
            city_search_seq_seen: 0,
            city_search_query_sent: String::new(),
            lyrics_mode: false,
            lyrics_hold_until: None,
            media_pos_anchor: 0.0,
            media_pos_time: Instant::now(),
            media_playback_rate: 1.0,
            media_clock_slew: 0.0,
            media_seek_rect: None,
            media_seek_preview_ratio: None,
            media_seek_anim: Spring::new(0.0),
            media_seek_anim_init: false,
            media_seek_has_dragged: false,
            pending_seek: None,
            lyric_manual_scroll: None,
            active_lyric_idx: None,
            spring_lyric: Spring::new(1.0),
            lyric_scroll_pos: -1.0,
            lyric_scroll_vel: 0.0,
            lyric_returning: false,
            lyric_display_width: 168.0,
            previous_lyric: None,
            lyric_offset_secs: 0.0,
            lyric_nudge_prev: None,
            lyric_nudge_dir: 1.0,
            spring_lyric_nudge: Spring::new(1.0),
            lyric_nudged_for_track: false,
            lyric_offsets: LyricOffsetStore::in_memory(),
            last_tick: Instant::now(),
            dirty: true,
            peek_grace_until: None,
            idle_time_str: read_compact_time(),
            battery_banner: None,
            battery_banner_started: None,
            battery_banner_until: None,
            battery_anim_phase: 0.0,
            prev_power_sample: None,
            last_low_warn_threshold: None,
        }
    }

    pub fn has_synced_lyrics(&self) -> bool {
        self.live.media.active
            && !self.live.lyrics.lines.is_empty()
            && self.live.lyrics.track_key == self.live.media.art_key
    }

    pub fn should_drive_lyrics(&self) -> bool {
        self.has_synced_lyrics()
            && (self.lyrics_mode
                || (self.expanded && !self.settings_open && self.active_tab == TabId::Lyrics))
    }

    pub fn is_lyrics_loading(&self) -> bool {
        self.live.media.active
            && (self.live.lyrics.loading || self.live.lyrics.track_key != self.live.media.art_key)
    }

    pub fn arm_lyrics_hold(&mut self) {
        if self.lyrics_mode && self.live.media.active {
            self.lyrics_hold_until = Some(Instant::now() + LYRICS_HOLD_DURATION);
        }
    }

    pub fn lyrics_hold_active(&self) -> bool {
        self.lyrics_mode
            && self.live.media.active
            && self
                .lyrics_hold_until
                .is_some_and(|until| Instant::now() < until)
    }

    /// Clears an expired or inapplicable lyrics hold window; returns true if state changed.
    pub fn refresh_lyrics_hold(&mut self) -> bool {
        let Some(until) = self.lyrics_hold_until else {
            return false;
        };
        if !self.lyrics_mode || !self.live.media.active || self.has_synced_lyrics() {
            self.lyrics_hold_until = None;
            return false;
        }
        if Instant::now() >= until {
            self.lyrics_hold_until = None;
            return true;
        }
        false
    }

    pub fn is_lyrics_sticky(&self) -> bool {
        self.lyrics_mode
            && self.live.media.active
            && (self.has_synced_lyrics() || self.lyrics_hold_active())
    }

    pub fn lyrics_tab_visible(&self) -> bool {
        self.live.media.active
            || (self.expanded && !self.settings_open && self.active_tab == TabId::Lyrics)
    }

    pub fn lyrics_tab_progress(&self) -> f32 {
        self.lyrics_tab_spring.value.clamp(0.0, 1.0)
    }

    fn lyrics_tab_target(&self) -> f32 {
        if self.lyrics_tab_visible() {
            1.0
        } else {
            0.0
        }
    }

    pub fn is_battery_banner_active(&self) -> bool {
        !self.expanded
            && self.battery_banner.is_some()
            && self
                .battery_banner_until
                .is_some_and(|until| Instant::now() < until)
    }

    pub fn is_dev_msg_banner_active(&self) -> bool {
        !self.expanded
            && self
                .dev_msg_banner_until
                .is_some_and(|until| Instant::now() < until)
    }

    pub fn trigger_dev_msg_banner(&mut self, duration_ms: u64) {
        let now = Instant::now();
        self.dev_msg_banner_started = Some(now);
        self.dev_msg_banner_until = Some(now + Duration::from_millis(duration_ms));
        self.dirty = true;
    }

    pub fn refresh_dev_msg_banner(&mut self) -> bool {
        let Some(until) = self.dev_msg_banner_until else {
            return false;
        };
        if self.expanded || Instant::now() >= until {
            self.dev_msg_banner_started = None;
            self.dev_msg_banner_until = None;
            return true;
        }
        false
    }

    pub fn trigger_battery_banner(&mut self, kind: BatteryBannerKind, duration_ms: u64) {
        let now = Instant::now();
        self.battery_banner = Some(kind);
        self.battery_banner_started = Some(now);
        self.battery_banner_until = Some(now + Duration::from_millis(duration_ms));
        self.battery_anim_phase = 0.0;
        self.dirty = true;
    }

    /// Expires an elapsed battery banner; returns true if visibility/layout should update.
    pub fn refresh_battery_banner(&mut self) -> bool {
        let Some(until) = self.battery_banner_until else {
            return false;
        };
        if self.expanded || Instant::now() >= until {
            self.battery_banner = None;
            self.battery_banner_started = None;
            self.battery_banner_until = None;
            return true;
        }
        false
    }

    pub fn show_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.toast = Some(UiToast {
            message: message.into(),
            is_error,
            until: Instant::now() + Duration::from_secs(4),
        });
        self.dirty = true;
    }

    pub fn refresh_toast(&mut self) -> bool {
        let expired = self
            .toast
            .as_ref()
            .is_some_and(|toast| Instant::now() >= toast.until);
        if expired {
            self.toast = None;
            true
        } else {
            false
        }
    }

    pub fn active_toast(&self) -> Option<&UiToast> {
        self.toast
            .as_ref()
            .filter(|toast| Instant::now() < toast.until)
    }

    /// Updates compact idle clock string; returns true if the displayed minute changed.
    pub fn refresh_idle_clock(&mut self) -> bool {
        let next = read_compact_time();
        if next != self.idle_time_str {
            self.idle_time_str = next;
            true
        } else {
            false
        }
    }

    /// Processes fresh battery telemetry, firing Dynamic Island banners on plug/unplug,
    /// full charge, and descending low-battery thresholds (20%, 15%, 10%, 5%).
    pub fn sync_power_events(&mut self, info: &PowerStatusInfo) -> bool {
        let Some((prev_has, prev_ac, prev_pct)) = self.prev_power_sample else {
            self.prev_power_sample = Some((info.has_battery, info.ac_online, info.percent));
            if info.has_battery && !info.ac_online {
                self.last_low_warn_threshold = [5u8, 10, 15, 20]
                    .into_iter()
                    .find(|&t| info.percent <= t);
            }
            return false;
        };

        self.prev_power_sample = Some((info.has_battery, info.ac_online, info.percent));
        let mut changed =
            prev_has != info.has_battery || prev_ac != info.ac_online || prev_pct != info.percent;

        if !(info.has_battery && prev_has) {
            return changed;
        }

        if !prev_ac && info.ac_online {
            self.last_low_warn_threshold = None;
            self.trigger_battery_banner(
                BatteryBannerKind::PluggedIn { pct: info.percent },
                2800,
            );
            changed = true;
        } else if prev_ac && !info.ac_online {
            self.last_low_warn_threshold = [5u8, 10, 15, 20]
                .into_iter()
                .find(|&t| info.percent <= t);
            self.trigger_battery_banner(
                BatteryBannerKind::Unplugged { pct: info.percent },
                2600,
            );
            changed = true;
        } else if !info.ac_online {
            if info.percent > 22 {
                self.last_low_warn_threshold = None;
            } else if let Some(threshold) = [5u8, 10, 15, 20]
                .into_iter()
                .find(|&t| info.percent <= t)
            {
                let should_warn = self
                    .last_low_warn_threshold
                    .map_or(true, |prev_t| threshold < prev_t);
                if should_warn {
                    self.last_low_warn_threshold = Some(threshold);
                    let dur = if threshold <= 10 { 3800 } else { 3200 };
                    self.trigger_battery_banner(
                        BatteryBannerKind::LowBattery {
                            pct: info.percent,
                            threshold,
                        },
                        dur,
                    );
                    changed = true;
                }
            }
        } else if prev_pct < 100 && info.percent >= 100 {
            self.trigger_battery_banner(BatteryBannerKind::FullyCharged, 2800);
            changed = true;
        }

        changed
    }

    pub fn visible_tabs(&self) -> Vec<TabId> {
        let show_lyrics = self.lyrics_tab_visible();
        TabId::ALL
            .iter()
            .copied()
            .filter(|t| *t != TabId::Lyrics || show_lyrics)
            .collect()
    }

    pub fn active_lyric_target_pos(&self) -> f32 {
        if !self.has_synced_lyrics() {
            return -1.0;
        }
        match self.active_lyric_text().0 {
            Some(idx) if idx < self.live.lyrics.lines.len() => idx as f32,
            _ => -1.0,
        }
    }

    fn lyric_target(&self) -> f32 {
        if let Some((manual_pos, _)) = self.lyric_manual_scroll {
            let max_idx = self.live.lyrics.lines.len().saturating_sub(1) as f32;
            return manual_pos.clamp(-1.0, max_idx);
        }
        self.active_lyric_idx
            .filter(|&i| i < self.live.lyrics.lines.len())
            .map_or(-1.0, |i| i as f32)
    }

    pub fn can_seek_media(&self) -> bool {
        self.live.media.active
            && self.live.media.can_seek
            && self.live.media.duration_secs > 0.5
    }

    pub fn begin_media_seek(&mut self, target_secs: f64) {
        let now = Instant::now();
        let dur = self.live.media.duration_secs;
        let clamped = if dur > 0.5 {
            target_secs.clamp(0.0, dur)
        } else {
            target_secs.max(0.0)
        };
        self.media_pos_anchor = clamped;
        self.media_pos_time = now;
        self.media_clock_slew = 0.0;
        self.media_seek_preview_ratio = None;
        self.pending_seek = Some((clamped, now + Duration::from_millis(2000)));
        self.dirty = true;
    }

    pub fn current_playback_pos(&self) -> f64 {
        self.current_playback_pos_at(Instant::now())
    }

    pub fn cancel_active_drag(&mut self) -> bool {
        let drag = self.active_drag.take();
        if drag == Some(ActiveDrag::MediaSeek) {
            self.media_seek_preview_ratio = None;
            self.media_seek_has_dragged = false;
        }
        drag.is_some()
    }

    pub fn current_playback_pos_at(&self, now: Instant) -> f64 {
        if let Some(ratio) = self.media_seek_preview_ratio {
            if self.live.media.duration_secs > 0.5 {
                return (ratio.clamp(0.0, 1.0) as f64) * self.live.media.duration_secs;
            }
        }
        let mut pos = self.media_pos_anchor;
        if self.live.media.playing {
            let elapsed = now
                .saturating_duration_since(self.media_pos_time)
                .as_secs_f64();
            pos += elapsed * self.media_playback_rate;
        }
        pos += self.media_clock_slew;
        if self.live.media.duration_secs > 0.5 {
            pos = pos.min(self.live.media.duration_secs);
        }
        pos.max(0.0)
    }

    /// Synchronizes the UI playback clock with a newly polled SMTC snapshot.
    /// Snaps immediately on track change, play/pause, or large jumps (>0.40s);
    /// smoothly slews smaller drift (0.08s..=0.40s) without visual jitter.
    pub fn sync_media_clock(&mut self, prev_art_key: &str, prev_media_playing: bool) {
        let now = Instant::now();
        let rate = if self.live.media.playback_rate.is_finite()
            && self.live.media.playback_rate > 0.05
        {
            self.live.media.playback_rate
        } else {
            1.0
        };

        let sample_age = self
            .live
            .media
            .sampled_at
            .map(|t| now.saturating_duration_since(t).as_secs_f64().clamp(0.0, 2.0))
            .unwrap_or(0.0);

        let mut target_pos = self.live.media.position_secs;
        if self.live.media.playing {
            target_pos += sample_age * rate;
        }
        if self.live.media.duration_secs > 0.5 {
            target_pos = target_pos.min(self.live.media.duration_secs);
        }
        target_pos = target_pos.max(0.0);

        let track_changed = self.live.media.art_key != prev_art_key;
        if track_changed {
            self.media_seek_anim_init = false;
        }
        let play_toggled = self.live.media.playing != prev_media_playing;

        if let Some((seek_target, deadline)) = self.pending_seek {
            if track_changed || now >= deadline {
                self.pending_seek = None;
            } else if (target_pos - seek_target).abs() <= 2.5 {
                // Player echoed our seek; release the hold and follow SMTC normally.
                self.pending_seek = None;
            } else {
                // Stale echo or brief buffering flicker before player confirms seek;
                // hold the optimistic position so the bar never snaps back.
                if (self.media_playback_rate - rate).abs() > 0.001 {
                    let cur_pos = self.current_playback_pos_at(now);
                    self.media_pos_anchor = cur_pos;
                    self.media_pos_time = now;
                    self.media_playback_rate = rate;
                }
                return;
            }
        }

        let cur_pos = self.current_playback_pos_at(now);
        let err = target_pos - cur_pos;

        if track_changed || play_toggled || err.abs() > 0.40 {
            self.media_pos_anchor = target_pos;
            self.media_pos_time = now;
            self.media_playback_rate = rate;
            self.media_clock_slew = 0.0;
        } else if err.abs() > 0.08 {
            self.media_pos_anchor = target_pos;
            self.media_pos_time = now;
            self.media_playback_rate = rate;
            self.media_clock_slew = cur_pos - target_pos;
        } else if (self.media_playback_rate - rate).abs() > 0.001 {
            self.media_pos_anchor = cur_pos;
            self.media_pos_time = now;
            self.media_playback_rate = rate;
        }
    }

    pub fn app_default_lyric_offset(&self) -> f64 {
        default_lyric_offset_for_app(&self.live.media.app_id)
    }

    /// Resolves the saved per-track lyric offset relative to `app_default_lyric_offset()`.
    /// Stored JSON values represent the effective total offset (e.g. `1.5` for Apple Music `-0.5s`),
    /// so pre-existing `+2.0` Apple Music saves naturally resolve to `0.0` UI delta without doubling.
    pub fn sync_lyric_offset(&mut self, prev_art_key: &str, prev_dur_bucket: u64) {
        let track_changed = self.live.media.art_key != prev_art_key;
        let cur_dur_bucket = LyricOffsetStore::duration_bucket(self.live.media.duration_secs);
        let app_default = self.app_default_lyric_offset();
        if track_changed {
            self.lyric_nudged_for_track = false;
            self.lyric_offset_secs = if self.live.media.active {
                self.lyric_offsets
                    .get(
                        &self.live.media.title,
                        &self.live.media.artist,
                        self.live.media.duration_secs,
                        &self.live.media.app_id,
                    )
                    .map(|total| ((total - app_default).clamp(-10.0, 10.0) * 2.0).round() / 2.0)
                    .unwrap_or(0.0)
            } else {
                0.0
            };
        } else if !self.lyric_nudged_for_track && prev_dur_bucket == 0 && cur_dur_bucket > 0 {
            if let Some(saved_total) = self.lyric_offsets.get(
                &self.live.media.title,
                &self.live.media.artist,
                self.live.media.duration_secs,
                &self.live.media.app_id,
            ) {
                self.lyric_offset_secs =
                    ((saved_total - app_default).clamp(-10.0, 10.0) * 2.0).round() / 2.0;
            }
        }
    }

    pub fn nudge_lyric_offset(&mut self, dir: i8) {
        let prev_label = if self.lyric_offset_secs.abs() > 0.05 {
            format!("{:+.1}s", self.lyric_offset_secs)
        } else {
            "Sync".to_string()
        };
        let next = ((self.lyric_offset_secs + dir as f64 * 0.5).clamp(-10.0, 10.0) * 2.0).round()
            / 2.0;
        if (next - self.lyric_offset_secs).abs() > 0.001 {
            self.lyric_nudge_prev = Some(prev_label);
            self.lyric_nudge_dir = if dir >= 0 { 1.0 } else { -1.0 };
            self.spring_lyric_nudge.set(0.0);
        }
        self.lyric_offset_secs = next;
        self.lyric_nudged_for_track = true;
        if self.live.media.active {
            let app_default = self.app_default_lyric_offset();
            let total = app_default + next;
            self.lyric_offsets.set(
                &self.live.media.title,
                &self.live.media.artist,
                self.live.media.duration_secs,
                &self.live.media.app_id,
                total,
                app_default,
            );
        }
    }

    pub fn active_lyric_text(&self) -> (Option<usize>, &str) {
        if !self.has_synced_lyrics() {
            return (None, self.live.media.title.as_str());
        }
        let pos = self.current_playback_pos()
            + self.app_default_lyric_offset()
            + self.lyric_offset_secs;
        let lines = &self.live.lyrics.lines;
        let index = lines.partition_point(|line| line.time_secs <= pos);
        match index.checked_sub(1) {
            Some(idx) => (Some(idx), lines[idx].text.as_str()),
            None => (Some(usize::MAX), self.live.media.title.as_str()),
        }
    }

    pub fn displayed_lyric(&self) -> &str {
        self.active_lyric_idx
            .and_then(|idx| self.live.lyrics.lines.get(idx))
            .map_or(self.live.media.title.as_str(), |line| line.text.as_str())
    }

    // Follow the current line immediately. The shell spring animates the resize.
    pub fn fit_lyric_width(&mut self, measured: f32) {
        self.lyric_display_width = measured.clamp(168.0, 448.0);
    }

    pub fn is_compact_hovered(&self) -> bool {
        !self.expanded
            && matches!(
                self.hover_action,
                Some(
                    HitAction::ExpandPill
                        | HitAction::ToggleLyrics
                        | HitAction::MediaPrev
                        | HitAction::MediaPlayPause
                        | HitAction::MediaNext
                )
            )
    }

    pub fn compact_pages(&self) -> Vec<CompactPage> {
        let mut pages = Vec::new();
        if self.live.media.active {
            pages.push(CompactPage::Media);
        }
        if self.focus_running || self.focus_has_started {
            pages.push(CompactPage::Focus);
        }
        for i in self.visible_activity_indices() {
            pages.push(CompactPage::Activity(i));
        }
        pages
    }

    pub fn has_compact_pages(&self) -> bool {
        self.compact_pages().len() > 1
    }

    pub fn compact_page(&self) -> CompactPage {
        let pages = self.compact_pages();
        if pages.is_empty() {
            return CompactPage::Idle;
        }
        if let Some(ref id) = self.compact_activity_id {
            if let Some(idx) = self.visible_activity_indices().into_iter().find(|&idx| self.live_activities[idx].session_id() == id) {
                return CompactPage::Activity(idx);
            }
        }
        if self.compact_focus_selected && pages.contains(&CompactPage::Focus) {
            return CompactPage::Focus;
        }
        pages[0]
    }

    pub fn select_compact_page(&mut self, page: CompactPage) -> bool {
        let pages = self.compact_pages();
        if pages.len() <= 1 || !pages.contains(&page) || self.compact_page() == page {
            return false;
        }
        match page {
            CompactPage::Media | CompactPage::Idle => {
                self.compact_focus_selected = false;
                self.compact_activity_id = None;
            }
            CompactPage::Focus => {
                self.compact_focus_selected = true;
                self.compact_activity_id = None;
            }
            CompactPage::Activity(idx) => {
                self.compact_focus_selected = false;
                self.compact_activity_id = self.live_activities.get(idx).map(|a| a.session_id().to_string());
            }
        }
        self.dirty = true;
        true
    }

    pub fn cycle_compact_page(&mut self, direction: i32) -> bool {
        let pages = self.compact_pages();
        if pages.len() <= 1 {
            return false;
        }
        let cur = self.compact_page();
        let cur_idx = pages.iter().position(|&p| p == cur).unwrap_or(0);
        let len = pages.len() as isize;
        let step = if direction > 0 { 1 } else { -1 };
        let next_idx = ((cur_idx as isize + step).rem_euclid(len)) as usize;
        self.select_compact_page(pages[next_idx])
    }

    pub fn sync_compact_pages(&mut self) {
        if let Some(ref id) = self.compact_activity_id {
            let exists = self
                .live_activities
                .iter()
                .take(MAX_LIVE_ACTIVITIES)
                .any(|a| a.session_id() == id);
            if !exists {
                self.compact_activity_id = None;
            }
        }
        if !self.focus_running && !self.focus_has_started {
            self.compact_focus_selected = false;
        }
        if !self.has_compact_pages() {
            self.compact_focus_selected = false;
            self.compact_activity_id = None;
        }
    }

    pub fn pending_agent_approval(&self) -> Option<&LiveActivity> {
        self.live_activities.iter().filter(|activity| activity.is_unresolved_agent_approval())
            .min_by_key(|activity| activity.started)
    }

    pub fn pending_approval_count(&self, session_id: Option<&str>) -> usize {
        self.live_activities.iter().filter(|activity| {
            activity.is_unresolved_agent_approval()
                && session_id.is_none_or(|id| activity.session_id() == id)
        }).count()
    }

    pub fn resolve_approval_notice(&mut self, id: &str, action: Option<&str>, delivered: bool) {
        let notice = format!("{id}:notice");
        if let Some(event) = self.recent_live_events.iter_mut().find(|event| event.id == notice && event.state == LiveItemState::Waiting) {
            let result = match (action, delivered) {
                (Some("allow"), true) => "Allowed",
                (Some("deny"), true) => "Denied",
                (Some(_), false) => "Delivery failed",
                _ => "Approval expired or cancelled",
            };
            event.detail = Some(match event.detail.take() {
                Some(detail) => format!("{result} · {detail}"),
                None => result.to_string(),
            });
            event.state = if delivered { LiveItemState::Done } else { LiveItemState::Info };
            event.actions.clear();
            self.dirty = true;
        }
    }

    pub fn active_live_event(&self) -> Option<&LiveEvent> {
        let now = Instant::now();
        self.live_events
            .iter()
            .filter(|e| !e.is_expired(now))
            .max_by_key(|e| (e.priority, e.started))
    }

    pub fn is_live_event_banner_active(&self) -> bool {
        self.active_live_event().is_some()
    }

    pub fn push_live_event(&mut self, event: LiveEvent) {
        if event.state == LiveItemState::Done && event.source.is_agent() {
            if let Some(id) = event.id.strip_suffix(":done").filter(|id| id.starts_with("hook:")) {
                self.finish_hook_activity(id, event.source, crate::sys::agents::now_unix_ms());
            }
        }
        if event.id.starts_with("hook:") {
            self.last_agent_hook.insert(event.source, Instant::now());
        }
        if event.state == LiveItemState::Done && event.source != LiveSource::System {
            let key = (event.source as usize).min(self.agent_done_until.len() - 1);
            self.agent_done_until[key] = Some(Instant::now() + Duration::from_secs(60));
        }
        // Only non-system events (agents, IPC, CLI) belong in Today -> Live recent history.
        if event.system_icon.is_none() {
            if let Some(pos) = self.recent_live_events.iter().position(|e| e.id == event.id) {
                self.recent_live_events.remove(pos);
            }
            self.recent_live_events.insert(0, event.clone());
            self.recent_live_events.truncate(MAX_RECENT_LIVE_EVENTS);
        }

        if let Some(pos) = self.live_events.iter().position(|e| e.id == event.id) {
            self.live_events[pos] = event;
        } else {
            self.live_events.push(event);
        }
        self.dirty = true;
    }

    pub fn dismiss_active_live_event(&mut self) -> bool {
        let Some(id) = self.active_live_event().map(|e| e.id.clone()) else {
            return false;
        };
        let prev_len = self.live_events.len();
        self.live_events.retain(|e| e.id != id);
        if self.live_events.len() != prev_len {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn refresh_live_events(&mut self) -> bool {
        let hovered = !self.expanded && self.is_compact_hovered();
        self.set_active_live_event_hovered(hovered);
        let now = Instant::now();
        let prev_len = self.live_events.len();
        self.live_events.retain(|e| !e.is_expired(now));
        if self.live_events.len() != prev_len {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_active_live_event_hovered(&mut self, hovered: bool) {
        let now = Instant::now();
        let Some(active_id) = self.active_live_event().map(|e| e.id.clone()) else {
            return;
        };
        if let Some(ev) = self.live_events.iter_mut().find(|e| e.id == active_id) {
            if ev.sticky {
                return;
            }
            if hovered && ev.paused_remaining.is_none() {
                if let Some(until) = ev.until {
                    ev.paused_remaining = Some(until.saturating_duration_since(now));
                }
            } else if !hovered {
                if let Some(rem) = ev.paused_remaining.take() {
                    ev.until = Some(now + rem);
                    let total = ev
                        .until
                        .unwrap()
                        .saturating_duration_since(ev.started)
                        .max(rem);
                    ev.started = (now + rem)
                        .checked_sub(total)
                        .unwrap_or(now);
                }
            }
        }
    }

    fn finish_hook_activity(&mut self, id: &str, source: LiveSource, completed_ms: u64) -> bool {
        self.agent_completion_times.entry(id.to_string()).and_modify(|old| *old = (*old).max(completed_ms)).or_insert(completed_ms);
        if self.pending_agent_prompts.remove(id).is_some() { return false; }
        let exact = self.live_activities.iter().any(|a| crate::sys::agents::hook_session_id(&a.id) == id && a.source == source);
        if exact {
            return self.remove_live_activity(id);
        }
        // Some integrations omit the session identifier on one lifecycle event.
        // Only reconcile an anonymous identifier when there is exactly one candidate.
        let candidates: std::collections::HashSet<_> = self.live_activities.iter().filter(|a| a.source == source && a.id.starts_with("hook:")).map(|a| crate::sys::agents::hook_session_id(&a.id).to_string()).collect();
        if candidates.len() == 1 {
            if let Some(fallback) = candidates.iter().next().filter(|candidate| id.ends_with(":default") || candidate.ends_with(":default")) {
                self.agent_completion_times.insert(fallback.clone(), completed_ms);
                return self.remove_live_activity(fallback);
            }
        }
        false
    }

    pub fn upsert_live_activity(&mut self, mut activity: LiveActivity) {
        let was_pending = self.live_activities.iter().any(|existing| {
            existing.id == activity.id && existing.is_pending_agent_approval()
        });
        if activity.is_pending_agent_approval() && !was_pending {
            // A new or newly-requested pending approval must be discoverable even if Live was on a later page or details view.
            self.agent_session_page = 0;
            self.selected_agent_activity = None;
            self.compact_activity_id = Some(activity.session_id().to_string());
            self.compact_focus_selected = false;
        }
        if activity.source.is_agent() && activity.id.starts_with("hook:") {
            let parent_id = crate::sys::agents::hook_session_id(&activity.id);
            if parent_id != activity.id {
                self.pending_agent_prompts.remove(parent_id);
            }
            let prompt_only = matches!(activity.telemetry.hook_event.as_deref(), Some("userpromptsubmit" | "userpromptsubmitted"))
                || (activity.telemetry.hook_event.is_none() && activity.telemetry.tool.is_none() && activity.detail.as_deref() == Some("Working…"));
            let known_session = self.live.agents.native_sessions.contains(&activity.id);
            let already_active = self.live_activities.iter().any(|a| a.id == activity.id);
            if prompt_only && activity.state == LiveItemState::Working && !activity.id.ends_with(":default")
                && self.live.agents.native_sources.contains(&activity.source) && !known_session && !already_active
            {
                // Codex can submit short internal prompts that never become a user turn.
                // Wait for a transcript or subsequent tool hook before displaying them.
                if self.pending_agent_prompts.len() >= MAX_LIVE_ACTIVITIES {
                    if let Some(oldest) = self.pending_agent_prompts.values().min_by_key(|a| a.started).map(|a| a.id.clone()) {
                        self.pending_agent_prompts.remove(&oldest);
                    }
                }
                self.pending_agent_prompts.entry(activity.id.clone()).or_insert(activity);
                return;
            }
            if let Some(pending) = self.pending_agent_prompts.remove(&activity.id) {
                activity.started = pending.started;
                activity.started_unix_ms = pending.started_unix_ms;
            }
        }
        if activity.source.is_agent() && activity.id.starts_with("hook:") {
            let post_tool = matches!(activity.telemetry.hook_event.as_deref(), Some("posttooluse" | "posttoolusefailure"));
            if post_tool {
                let existing = self.live_activities.iter().find(|a| a.id == activity.id);
                let from_previous_turn = existing.is_some_and(|current| activity.started_unix_ms < current.started_unix_ms);
                if from_previous_turn || (existing.is_none() && self.agent_completion_times.contains_key(&activity.id)) {
                    return;
                }
            }
        }
        if activity.source != LiveSource::System {
            let previous = self.live_activities.iter().find(|a| a.id == activity.id).or_else(|| self.live_activities.iter().find(|a| a.source == activity.source && a.id.ends_with("-passive"))).map(|a| a.state);
            let notify = match activity.state {
                LiveItemState::Working => matches!(previous, None | Some(LiveItemState::Done | LiveItemState::Info)),
                LiveItemState::Waiting | LiveItemState::Error | LiveItemState::Done => previous != Some(activity.state),
                LiveItemState::Info => false,
            };
            if previous == Some(LiveItemState::Waiting) && activity.state == LiveItemState::Working {
                let notice_id = format!("{}:notice", activity.id);
                self.live_events.retain(|e| e.id != notice_id);
            }
            if notify {
                let now = Instant::now();
                self.push_live_event(LiveEvent {
                    id: format!("{}:notice", activity.id), source: activity.source, state: activity.state,
                    title: activity.source.label().to_string(),
                    detail: Some(match activity.state {
                        LiveItemState::Working => "Started working".into(),
                        _ => activity.detail.clone().unwrap_or_else(|| activity.title.clone()),
                    }), progress: None,
                    priority: if activity.state == LiveItemState::Waiting { 7 } else { 5 },
                    started: now, until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: activity.target_hwnd,
                    target_url: activity.target_url.clone(), system_icon: None,
                });
            }
            let session_id = activity.session_id().to_string();
            if self.agent_history.len() >= 64 && !self.agent_history.contains_key(&session_id) {
                if let Some(oldest) = self.agent_history.iter().min_by_key(|(_, entries)| entries.last().map(|e| e.at)).map(|(id, _)| id.clone()) {
                    self.agent_history.remove(&oldest);
                }
            }
            let entries = self.agent_history.entry(session_id).or_default();
            let detail = activity.detail.clone().unwrap_or_else(|| activity.title.clone());
            if !entries.last().is_some_and(|e| e.state == activity.state && e.detail == detail) {
                entries.push(AgentHistoryEntry { at: activity.updated, state: activity.state, detail });
                if entries.len() > 40 { entries.remove(0); }
            }
        }
        if activity.id.starts_with("hook:") {
            self.last_agent_hook.insert(activity.source, Instant::now());
        }
        if let Some(pos) = self.live_activities.iter().position(|a| a.id == activity.id) {
            let old = &self.live_activities[pos];
            let mut activity = activity;
            let starts_turn = matches!(activity.telemetry.hook_event.as_deref(), Some("userpromptsubmit" | "userpromptsubmitted" | "preinvocation" | "beforesubmitprompt" | "beforeagent" | "pre_user_prompt"));
            if !starts_turn {
                activity.started = old.started;
                activity.started_unix_ms = old.started_unix_ms;
            }
            if activity.telemetry.session.is_some() || activity.id.starts_with("hook:") {
                activity.telemetry.fill_missing(&old.telemetry);
                if activity.progress.is_none() { activity.progress = old.progress; }
            }
            self.live_activities[pos] = activity;
        } else {
            self.live_activities.push(activity);
            // Keep list bounded; drop oldest non-waiting item if over cap
            while self.live_activities.len() > MAX_LIVE_ACTIVITIES {
                if let Some(drop_idx) = self
                    .live_activities
                    .iter()
                    .position(|a| a.state != LiveItemState::Waiting)
                {
                    self.live_activities.remove(drop_idx);
                } else {
                    self.live_activities.remove(0);
                }
            }
        }
        self.sync_compact_pages();
        self.dirty = true;
    }

    pub fn remove_live_activity(&mut self, id: &str) -> bool {
        let mut removed = self.remove_one_live_activity(id);
        if id.starts_with("hook:") && crate::sys::agents::hook_session_id(id) == id {
            let approvals: Vec<_> = self.live_activities.iter().filter(|activity| {
                crate::sys::agents::hook_session_id(&activity.id) == id
            }).map(|activity| activity.id.clone()).collect();
            for approval in approvals {
                removed |= self.remove_one_live_activity(&approval);
            }
        }
        removed
    }

    fn remove_one_live_activity(&mut self, id: &str) -> bool {
        self.pending_agent_prompts.remove(id);
        let removed_src = self
            .live_activities
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.source);
        let prev_len = self.live_activities.len();
        self.live_activities.retain(|a| a.id != id);
        if self.live_activities.len() != prev_len {
            let notice_id = format!("{id}:notice");
            self.live_events.retain(|e| e.id != notice_id);
            if let Some(src) = removed_src {
                if src != LiveSource::System {
                    let key = (src as usize).min(self.agent_done_until.len() - 1);
                    self.agent_done_until[key] = Some(Instant::now() + Duration::from_secs(60));
                }
            }
            let session_id = crate::sys::agents::hook_session_id(id);
            if !self.live_activities.iter().any(|a| a.session_id() == session_id) {
                self.live_card_alpha.remove(session_id);
                self.live_card_y_spring.remove(session_id);
                self.live_card_y_targets.remove(session_id);
                self.live_card_enter_spring.remove(session_id);
                if self.compact_activity_id.as_deref() == Some(session_id) {
                    self.compact_activity_id = None;
                }
            }
            self.sync_compact_pages();
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn has_live_animation(&self) -> bool {
        self.is_live_event_banner_active()
            || (!self.expanded && self.pending_agent_approval().is_some())
            || (!self.expanded && matches!(self.compact_page(), CompactPage::Activity(_)))
            || (self.expanded && self.release_notice_active)
            || (self.expanded && !self.settings_open && self.active_tab == TabId::Today)
            || (self.expanded && self.settings_open && self.settings_section == SettingsSection::Integrations)
    }

    pub fn refresh_integration_status(&mut self) {
        self.integrations_claude_connected = crate::sys::integrations::is_connected(LiveSource::Claude);
        self.integrations_codex_connected = crate::sys::integrations::is_connected(LiveSource::Codex);
        self.integrations_antigravity_connected = crate::sys::integrations::is_connected(LiveSource::Antigravity);
        self.integrations_cursor_connected = crate::sys::integrations::is_connected(LiveSource::Cursor);
        self.integrations_gemini_connected = crate::sys::integrations::is_connected(LiveSource::Gemini);
        self.integrations_copilot_connected = crate::sys::integrations::is_connected(LiveSource::Copilot);
        self.integrations_windsurf_connected = crate::sys::integrations::is_connected(LiveSource::Windsurf);
    }

    pub fn is_integration_connected(&self, source: LiveSource) -> bool {
        match source {
            LiveSource::Claude => self.integrations_claude_connected,
            LiveSource::Codex => self.integrations_codex_connected,
            LiveSource::Antigravity => self.integrations_antigravity_connected,
            LiveSource::Cursor => self.integrations_cursor_connected,
            LiveSource::Gemini => self.integrations_gemini_connected,
            LiveSource::Copilot => self.integrations_copilot_connected,
            LiveSource::Windsurf => self.integrations_windsurf_connected,
            _ => false,
        }
    }

    fn is_real_audio_name(name: &str, placeholder: &str) -> bool {
        !name.is_empty() && !name.eq_ignore_ascii_case(placeholder)
    }

    /// Compares the latest `LiveSnapshot` against previously seen **real** values and emits
    /// icon-only system alert banners (not shown in Today -> Live):
    /// - Audio output / input device switches
    /// - Wi-Fi disconnect / reconnect
    /// - Bluetooth device connect / disconnect
    /// Silently ignores defaults/placeholders and seeds on the first real reading so startup never spams.
    pub fn sync_first_party_live_events(&mut self) -> bool {
        let cur_out = self.live.audio.device_name.trim().to_string();
        let cur_in = self.live.audio.mic_device_name.trim().to_string();
        let cur_wifi_on = self.live.controls.wifi_on;
        let cur_ssid = self
            .live
            .wifi_networks
            .iter()
            .find(|n| n.connected)
            .map(|n| n.ssid.clone());
        let cur_bt: Vec<(u64, String)> = self
            .live
            .bt_devices
            .iter()
            .filter(|d| d.connected)
            .map(|d| (d.address, d.name.clone()))
            .collect();

        let now = Instant::now();
        let mut emitted = false;

        // Audio output: seed on first real device name, notify only on subsequent switches.
        if Self::is_real_audio_name(&cur_out, "Default Audio") {
            if let Some(prev) = self.live_prev_output_device.as_ref() {
                if prev != &cur_out {
                    self.push_live_event(LiveEvent {
                        id: "fp-audio-out".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Info,
                        title: "Audio Output".into(),
                        detail: Some(cur_out.clone()),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(3200)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::AudioOut),
                    });
                    emitted = true;
                }
            }
            self.live_prev_output_device = Some(cur_out);
        }

        // Audio input: seed on first real device name, notify only on subsequent switches.
        if Self::is_real_audio_name(&cur_in, "No Microphone") {
            if let Some(prev) = self.live_prev_input_device.as_ref() {
                if prev != &cur_in {
                    self.push_live_event(LiveEvent {
                        id: "fp-audio-in".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Info,
                        title: "Microphone".into(),
                        detail: Some(cur_in.clone()),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(3200)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::AudioIn),
                    });
                    emitted = true;
                }
            }
            self.live_prev_input_device = Some(cur_in);
        }

        // Wi-Fi state change: seed on first known Some(bool).
        if let Some(on) = cur_wifi_on {
            if let Some(prev_on) = self.live_prev_wifi_on {
                if prev_on != on {
                    let (st, detail) = if on {
                        (
                            LiveItemState::Done,
                            cur_ssid.clone().unwrap_or_else(|| "Connected".into()),
                        )
                    } else {
                        (LiveItemState::Error, "Disconnected".into())
                    };
                    self.push_live_event(LiveEvent {
                        id: "fp-wifi".into(),
                        source: LiveSource::System,
                        state: st,
                        title: "Wi-Fi".into(),
                        detail: Some(detail),
                        progress: None,
                        priority: 5,
                        started: now,
                        until: Some(now + Duration::from_millis(3800)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::Wifi),
                    });
                    emitted = true;
                }
            }
            self.live_prev_wifi_on = Some(on);
        }
        self.live_prev_wifi_ssid = cur_ssid;

        // Bluetooth: seed silently on first non-empty snapshot or after initial poll.
        if !self.live_bt_seeded {
            if !self.live.bt_devices.is_empty() || self.live_fp_seeded {
                self.live_bt_seeded = true;
                self.live_prev_bt_connected = cur_bt;
            }
            self.live_fp_seeded = true;
            return emitted;
        }

        let prev_bt = std::mem::take(&mut self.live_prev_bt_connected);
        for (addr, name) in &cur_bt {
            if !prev_bt.iter().any(|(a, _)| a == addr) {
                self.push_live_event(LiveEvent {
                    id: format!("fp-bt-{addr:x}"),
                    source: LiveSource::System,
                    state: LiveItemState::Done,
                    title: name.clone(),
                    detail: Some("Connected".into()),
                    progress: None,
                    priority: 5,
                    started: now,
                    until: Some(now + Duration::from_millis(4000)),
                    sticky: false,
                    paused_remaining: None,
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                    system_icon: Some(SystemAlertIcon::Bluetooth),
                });
                emitted = true;
            }
        }
        for (addr, name) in &prev_bt {
            if !cur_bt.iter().any(|(a, _)| a == addr) {
                self.push_live_event(LiveEvent {
                    id: format!("fp-bt-{addr:x}"),
                    source: LiveSource::System,
                    state: LiveItemState::Info,
                    title: name.clone(),
                    detail: Some("Disconnected".into()),
                    progress: None,
                    priority: 4,
                    started: now,
                    until: Some(now + Duration::from_millis(3400)),
                    sticky: false,
                    paused_remaining: None,
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                    system_icon: Some(SystemAlertIcon::Bluetooth),
                });
                emitted = true;
            }
        }
        self.live_prev_bt_connected = cur_bt;

        emitted
    }

    /// Updates or clears the active browser download `LiveActivity` and emits a quick
    /// completion banner when a tracked download finishes.
    pub fn sync_discovered_agents(&mut self) -> bool {
        let now = Instant::now();
        let snap = self.live.agents.clone();
        let mut changed = false;
        let mut keep_passive_ids = std::collections::HashSet::new();
        let now_ms = crate::sys::agents::now_unix_ms();
        self.agent_completion_times.retain(|_, ts| now_ms.saturating_sub(*ts) < 30 * 60 * 1000);
        // Reconcile lost Stop messages and native turn-completion records even when a hook card exists.
        let completed: Vec<_> = self.live_activities.iter().filter_map(|activity| {
            if !activity.source.is_agent() || !activity.id.starts_with("hook:") { return None; }
            let session_id = crate::sys::agents::hook_session_id(&activity.id);
            let default_id = crate::sys::agents::hook_activity_id(activity.source, None);
            let completed_ms = snap.completed_sessions.get(session_id).or_else(|| {
                let unique = self.live_activities.iter().filter(|a| a.source == activity.source && a.id.starts_with("hook:")).all(|a| a.session_id() == session_id);
                if unique { snap.completed_sessions.get(&default_id) } else { None }
            }).copied()?;
            let started_ms = activity.started_unix_ms;
            let has_newer_activity = self.live_activities.iter().any(|other| {
                crate::sys::agents::hook_session_id(&other.id) == session_id
                    && other.started_unix_ms > completed_ms
            });
            (completed_ms >= started_ms && !has_newer_activity).then(|| (session_id.to_string(), activity.source, completed_ms))
        }).collect();
        for (id, source, completed_ms) in completed {
            if self.finish_hook_activity(&id, source, completed_ms) {
                self.push_live_event(LiveEvent {
                    id: format!("{id}:recovered"), source, state: LiveItemState::Done,
                    title: source.label().to_string(), detail: Some("Task complete".into()),
                    progress: None, priority: 5, started: now,
                    until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: None,
                    target_url: None, system_icon: None,
                });
                changed = true;
            }
        }
        for (id, completed_ms) in &snap.completed_sessions {
            if now_ms.saturating_sub(*completed_ms) < 30 * 60 * 1000 {
                self.agent_completion_times.entry(id.clone()).and_modify(|old| *old = (*old).max(*completed_ms)).or_insert(*completed_ms);
            }
        }

        let confirmed: Vec<_> = self.pending_agent_prompts.iter().filter_map(|(id, activity)| {
            if snap.native_sessions.contains(id) && !snap.completed_sessions.get(id).is_some_and(|completed| {
                *completed >= activity.started_unix_ms
            }) {
                Some(id.clone())
            } else {
                None
            }
        }).collect();
        for id in confirmed {
            if let Some(activity) = self.pending_agent_prompts.remove(&id) {
                self.upsert_live_activity(activity);
                changed = true;
            }
        }
        self.pending_agent_prompts.retain(|_, activity| now.saturating_duration_since(activity.started) < Duration::from_secs(15));

        for hint in &snap.hints {
            // Only truly active/waiting/errored sessions become working cards; idle apps stay resting.
            if !matches!(
                hint.state,
                LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
            ) {
                continue;
            }
            let default_id = crate::sys::agents::hook_activity_id(hint.source, None);
            if self.agent_completion_times.get(&hint.hook_id).into_iter().chain(self.agent_completion_times.get(&default_id)).any(|completed| *completed >= hint.observed_ms) {
                continue;
            }
            // If an instant hook card is already active for this agent, prefer it and keep passive hidden.
            let has_hook_card = self
                .live_activities
                .iter()
                .any(|a| a.source == hint.source && !a.id.ends_with("-passive"));
            if has_hook_card {
                continue;
            }
            keep_passive_ids.insert(hint.id.clone());
            let detail = if hint.tokens >= 1000 {
                format!("{} · {}k tok", hint.detail, hint.tokens / 1000)
            } else if hint.tokens > 0 {
                format!("{} · {} tok", hint.detail, hint.tokens)
            } else {
                hint.detail.clone()
            };
            let started = self
                .live_activities
                .iter()
                .find(|a| a.id == hint.id)
                .map(|a| a.started)
                .unwrap_or(now);
            let existing = self.live_activities.iter().find(|a| a.id == hint.id);
            let same = existing.is_some_and(|a| {
                a.state == hint.state
                    && a.detail.as_deref() == Some(detail.as_str())
                    && a.target_hwnd == hint.target_hwnd
            });
            if !same {
                self.upsert_live_activity(LiveActivity {
                    id: hint.id.clone(),
                    source: hint.source,
                    state: hint.state,
                    title: hint.title.clone(),
                    detail: Some(detail),
                    progress: None,
                    started,
                    updated: now,
                    started_unix_ms: now_ms,
                    actions: Vec::new(),
                    target_hwnd: hint.target_hwnd,
                    target_url: None,
                    telemetry: AgentTelemetry::default(),
                });
                changed = true;
            }
        }

        let finished: Vec<_> = self.live_activities.iter()
            .filter(|a| a.id.ends_with("-passive") && !keep_passive_ids.contains(&a.id))
            .map(|a| (a.id.clone(), a.source)).collect();
        for (id, source) in finished {
            self.remove_live_activity(&id);
            let still_working = self.live_activities.iter().any(|a| a.source == source && matches!(a.state, LiveItemState::Working | LiveItemState::Waiting));
            if !still_working {
                self.push_live_event(LiveEvent {
                    id: format!("{id}:done"), source, state: LiveItemState::Done,
                    title: source.label().to_string(), detail: Some("Activity ended".into()),
                    progress: None, priority: 5, started: now,
                    until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: None,
                    target_url: None, system_icon: None,
                });
            }
            changed = true;
        }
        changed
    }

    pub fn sync_active_downloads(&mut self, found: Option<crate::sys::downloads::ActiveDownload>) -> bool {
        let now = Instant::now();
        match found {
            Some(dl) => {
                let size = crate::sys::downloads::format_bytes(dl.bytes);
                let detail = if dl.active_count > 1 {
                    format!("{size}  ·  +{} more", dl.active_count - 1)
                } else {
                    size
                };
                let started = self
                    .live_activities
                    .iter()
                    .find(|a| a.id == "downloads-active")
                    .map(|a| a.started)
                    .unwrap_or(now);
                self.live_prev_download_name = Some(dl.display_name.clone());
                self.upsert_live_activity(LiveActivity {
                    telemetry: AgentTelemetry::default(),
                    id: "downloads-active".into(),
                    source: LiveSource::System,
                    state: LiveItemState::Working,
                    title: dl.display_name,
                    detail: Some(detail),
                    progress: None,
                    started,
                    updated: now,
                    started_unix_ms: crate::sys::agents::now_unix_ms(),
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                });
                true
            }
            None => {
                let removed = self.remove_live_activity("downloads-active");
                if let Some(prev_name) = self.live_prev_download_name.take() {
                    self.push_live_event(LiveEvent {
                        id: "fp-download-done".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Done,
                        title: "Download complete".into(),
                        detail: Some(prev_name),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(4000)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::Download),
                    });
                    return true;
                }
                removed
            }
        }
    }

    fn compact_media_width(&self) -> f32 {
        if self.lyrics_mode && self.has_synced_lyrics() {
            (192.0 + self.lyric_display_width).clamp(360.0, 640.0)
        } else if self.has_synced_lyrics() || self.is_lyrics_sticky() {
            372.0
        } else {
            metrics::COMPACT_MEDIA_WIDTH
        }
    }

    fn compact_agent_is_active(&self) -> bool {
        match self.compact_page() {
            CompactPage::Activity(idx) => self.live_activities.get(idx).is_some_and(|activity| {
                activity.source.is_agent() && matches!(activity.state, LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error)
            }),
            _ => false,
        }
    }

    pub fn toggle_agent_notch_pin(&mut self) {
        self.config.agent_notch_pinned = !self.config.agent_notch_pinned;
        if self.config.agent_notch_pinned {
            if let Some(event) = self.active_live_event().filter(|event| event.source.is_agent()) {
                if let Some(idx) = self.visible_activity_indices().into_iter().find(|&idx| {
                    let activity = &self.live_activities[idx];
                    activity.source == event.source && activity.is_working_station_item()
                }) {
                    self.select_compact_page(CompactPage::Activity(idx));
                }
            }
        }
        self.dirty = true;
    }

    pub fn compact_target_size(&self) -> (f32, f32) {
        if self.active_adjustment().is_some() {
            return (metrics::COMPACT_ADJUSTMENT_WIDTH, metrics::COMPACT_ADJUSTMENT_HEIGHT);
        }
        if self.pending_agent_approval().is_some() {
            return (metrics::COMPACT_APPROVAL_WIDTH, metrics::COMPACT_APPROVAL_HEIGHT);
        }
        if self.is_live_event_banner_active() {
            return (
                metrics::COMPACT_EVENT_BANNER_WIDTH,
                metrics::COMPACT_EVENT_BANNER_HEIGHT,
            );
        }
        if self.is_focus_banner_active() {
            return (
                metrics::COMPACT_FOCUS_BANNER_WIDTH,
                metrics::COMPACT_FOCUS_BANNER_HEIGHT,
            );
        }
        if self.is_battery_banner_active() || self.is_dev_msg_banner_active() {
            return (
                metrics::COMPACT_BATTERY_BANNER_WIDTH,
                metrics::COMPACT_BATTERY_BANNER_HEIGHT,
            );
        }
        let indicator_width = if self.has_compact_pages() {
            metrics::COMPACT_PAGE_INDICATOR_WIDTH
        } else {
            0.0
        };
        let (base_w, base_h) = match self.compact_page() {
            CompactPage::Idle => (
                if self.live.power.has_battery { metrics::COMPACT_WIDTH } else { metrics::COMPACT_DESKTOP_WIDTH },
                metrics::COMPACT_HEIGHT,
            ),
            CompactPage::Media => (self.compact_media_width() + indicator_width, metrics::COMPACT_MEDIA_HEIGHT),
            CompactPage::Focus => (metrics::COMPACT_TIMER_WIDTH, metrics::COMPACT_TIMER_HEIGHT),
            CompactPage::Activity(_) => (
                metrics::COMPACT_ACTIVITY_WIDTH + indicator_width + if self.compact_agent_is_active() { 26.0 } else { 0.0 },
                metrics::COMPACT_ACTIVITY_HEIGHT,
            ),
        };
        let scale = if self.is_compact_hovered() { metrics::COMPACT_MEDIA_HOVER_SCALE } else { 1.0 };
        (base_w * scale, base_h * scale)
    }

    pub fn target_size(&self) -> (f32, f32) {
        if !self.expanded {
            self.compact_target_size()
        } else {
            self.panel_size()
        }
    }

    /// Existing profiles receive the current release notice once; a new install has
    /// no previous release to announce. Returns whether config needs saving.
    pub fn initialize_release_notice(&mut self, config_existed: bool, current_version: &str) -> bool {
        if current_version != RELEASE_NOTICE_VERSION
            || self.config.last_release_notice.as_deref() == Some(RELEASE_NOTICE_VERSION)
        {
            return false;
        }
        if config_existed {
            self.release_notice_pending = true;
            false
        } else {
            self.config.last_release_notice = Some(RELEASE_NOTICE_VERSION.into());
            true
        }
    }

    pub fn prompt_active(&self) -> bool {
        self.update_prompt_active || self.release_notice_active
    }

    pub fn dismiss_release_notice(&mut self, feedback: bool) {
        if !self.release_notice_active {
            return;
        }
        self.begin_view_change();
        self.release_notice_active = false;
        if feedback {
            self.select_settings_section(SettingsSection::Feedback);
            self.feedback_scroll_target = 0.0;
            self.feedback_scroll_anim = 0.0;
            self.settings_open = true;
        }
        self.dirty = true;
    }

    pub fn begin_expansion(&mut self, settings: bool) {
        self.reset_anim_clock();
        if !settings
            && !self.expanded
            && !self.shelf_drag_hover
            && (self.release_notice_pending || self.release_notice_active)
        {
            self.release_notice_pending = false;
            self.release_notice_active = true;
            self.config.last_release_notice = Some(RELEASE_NOTICE_VERSION.into());
            self.expanded = true;
            self.settings_open = false;
            self.peeking = false;
            self.battery_banner = None;
            self.battery_banner_started = None;
            self.battery_banner_until = None;
            self.dirty = true;
            return;
        }
        if !settings
            && !self.expanded
            && !self.shelf_drag_hover
            && self.update_prompt_pending
            && matches!(self.update_status, UpdateStatus::Available(_))
        {
            self.update_prompt_pending = false;
            self.update_prompt_active = true;
            self.expanded = true;
            self.settings_open = false;
            self.peeking = false;
            self.battery_banner = None;
            self.battery_banner_started = None;
            self.battery_banner_until = None;
            self.dirty = true;
            return;
        }
        let leaving_release_notice = settings && self.release_notice_active;
        if leaving_release_notice {
            self.begin_view_change();
            self.release_notice_active = false;
        }
        if settings {
            self.update_prompt_active = false;
        }
        let smart_live_activity = !settings
            && !self.expanded
            && !self.shelf_drag_hover
            && (self.pending_agent_approval().is_some()
                || self.is_live_event_banner_active()
                || matches!(self.compact_page(), CompactPage::Activity(_)));
        let smart_focus = !settings
            && !self.expanded
            && !self.shelf_drag_hover
            && !smart_live_activity
            && self.compact_page() == CompactPage::Focus;
        let auto_lyrics = !settings
            && !smart_live_activity
            && !smart_focus
            && !self.shelf_drag_hover
            && self.config.lyrics_enabled
            && self.lyrics_mode
            && self.has_synced_lyrics();
        if settings && !self.settings_open {
            if self.expanded && !leaving_release_notice {
                self.begin_view_change();
            }
            self.select_settings_section(SettingsSection::Appearance);
        }
        self.expanded = true;
        self.settings_open = settings;
        if smart_live_activity {
            self.active_tab = TabId::Today;
            self.today_activity_view = true;
            if self.pending_agent_approval().is_some() {
                self.agent_session_page = 0;
                self.selected_agent_activity = None;
            }
            self.previous_view = None;
            self.spring_tab.set(1.0);
            self.tab_pill_init = false;
        } else if smart_focus {
            self.active_tab = TabId::Today;
            self.today_activity_view = false;
            self.previous_view = None;
            self.spring_tab.set(1.0);
            self.tab_pill_init = false;
        } else if auto_lyrics {
            self.active_tab = TabId::Lyrics;
            self.previous_view = None;
            self.spring_tab.set(1.0);
            self.tab_pill_init = false;
            if self.expand_progress == 0.0 {
                self.lyric_scroll_pos = self.active_lyric_target_pos();
            }
        } else if self.active_tab == TabId::Lyrics && !self.live.media.active {
            self.active_tab = TabId::Controls;
            self.previous_view = None;
            self.spring_tab.set(1.0);
            self.tab_pill_init = false;
        } else if self.active_tab == TabId::Lyrics
            && self.config.lyrics_enabled
            && !self.has_synced_lyrics()
            && !self.is_lyrics_loading()
        {
            self.active_tab = self.last_non_lyrics_tab;
            self.previous_view = None;
            self.spring_tab.set(1.0);
            self.tab_pill_init = false;
        }
        self.peeking = false;
        self.battery_banner = None;
        self.battery_banner_started = None;
        self.battery_banner_until = None;
        self.dirty = true;
    }

    pub fn begin_collapse(&mut self) {
        self.reset_anim_clock();
        self.expanded = false;
        self.dirty = true;
        if self.expand_progress == 0.0 {
            self.finish_collapse();
        }
    }

    // Keep the closing scene intact until its last visible frame.
    fn finish_collapse(&mut self) {
        self.previous_view = None;
        self.spring_tab.set(1.0);
        if self.active_tab == TabId::Lyrics && !self.live.media.active {
            self.active_tab = TabId::Controls;
            self.previous_view = None;
            self.tab_pill_init = false;
        }
        self.settings_open = false;
        self.controls_view = ControlsSubView::Main;
        self.today_view = TodaySubView::Main;
        self.picker_scroll_target = 0.0;
        self.picker_scroll_anim = 0.0;
        self.wp_carousel_rect = None;
        self.weather_info_open = false;
        self.update_confirm_open = false;
        self.update_prompt_active = false;
        self.release_notice_active = false;
    }

    /// Connected monitors verified to support brightness control (WMI/LCD or DDC/CI).
    pub fn brightness_monitors(&self) -> Vec<&MonitorEntry> {
        if self.live.brightness_monitors.is_empty() {
            return Vec::new();
        }
        self.monitors
            .iter()
            .filter(|m| {
                self.live
                    .brightness_monitors
                    .iter()
                    .any(|dev| dev.eq_ignore_ascii_case(&m.device_name))
            })
            .collect()
    }

    /// Returns the 0-based index in `brightness_monitors()` currently targeted by the brightness slider.
    pub fn brightness_monitor_index(&self) -> usize {
        let caps = self.brightness_monitors();
        if caps.is_empty() {
            return 0;
        }
        let target = self
            .brightness_monitor_override
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(self.active_monitor_device.as_str());
        caps.iter()
            .position(|m| m.device_name.eq_ignore_ascii_case(target))
            .or_else(|| caps.iter().position(|m| m.is_primary))
            .unwrap_or(0)
    }

    pub fn preferred_monitor_slot(&self) -> f32 {
        match self.config.monitor_mode {
            MonitorMode::FollowActive => 0.0,
            MonitorMode::Primary => 1.0,
            MonitorMode::Pinned => match self.config.preferred_monitor.as_deref() {
                None => 1.0,
                Some(pref) => resolve_monitor_index(&self.monitors, Some(pref))
                    .filter(|&idx| self.monitors[idx].device_name.eq_ignore_ascii_case(pref))
                    .map(|idx| (idx + 2) as f32)
                    .unwrap_or(1.0),
            },
        }
    }

    pub fn panel_view(&self) -> PanelView {
        if self.release_notice_active {
            PanelView::ReleaseNotice
        } else if self.update_prompt_active {
            PanelView::UpdatePrompt
        } else if self.settings_open {
            PanelView::Settings(self.settings_section)
        } else if self.active_tab == TabId::Lyrics {
            PanelView::Lyrics(self.config.lyrics_layout)
        } else if self.active_tab == TabId::Controls
            && self.controls_view != ControlsSubView::Main
        {
            PanelView::ControlsPicker(self.controls_view)
        } else if self.active_tab == TabId::Today && self.today_view == TodaySubView::FocusTimer {
            PanelView::FocusTimer
        } else {
            PanelView::Tab(self.active_tab)
        }
    }

    pub fn select_settings_section(&mut self, section: SettingsSection) {
        if !self.settings_open {
            let slot = section.slot();
            self.settings_section_pill.set(slot, slot + 1.0);
        }
        if self.settings_section != section {
            for choice in SettingsChoice::ALL
                .into_iter()
                .filter(|choice| choice.section() == section)
            {
                let p = choice.target(&self.config, self.feedback_kind);
                self.settings_choice_pills[choice as usize].set(p, p + 1.0);
            }
            self.hit_regions.clear();
            self.frost_slider_rect = None;
            self.update_hover(None);
        }
        self.settings_section = section;
        self.hex_input_active = false;
        self.hex_error = false;
        self.city_input_active = false;
        self.city_search_due = None;
        self.city_search_loading = false;
        self.feedback_input_active = false;
        self.update_confirm_open = false;
        self.dirty = true;
    }

    pub fn settings_section_span(&self) -> (f32, f32) {
        self.settings_section_pill.span()
    }

    pub fn settings_choice_position(&self, choice: SettingsChoice) -> f32 {
        self.settings_choice_pills[choice as usize].center_slot()
    }

    pub fn settings_choice_span(&self, choice: SettingsChoice) -> (f32, f32) {
        self.settings_choice_pills[choice as usize].span()
    }

    /// Returns a smoothly animated `0.0..=1.0` toggle progress for any boolean control.
    pub fn toggle_t(&mut self, action: HitAction, active: bool) -> f32 {
        let key = action_key(action);
        self.toggle_targets.insert(key, active);
        let init = if active { 1.0 } else { 0.0 };
        *self.toggle_anim.entry(key).or_insert(init)
    }

    /// Returns the animated `(start, end)` normalized edges in `0.0..=1.0` for a stretchy toggle knob.
    /// At rest, `end - start` is `0.0` (a circular knob at `target`); while sliding, the leading edge
    /// moves with a stiffer spring than the trailing edge so the knob elongates in the direction of motion.
    pub fn toggle_knob_stretch(&mut self, action: HitAction, active: bool) -> (f32, f32) {
        let key = action_key(action);
        self.toggle_targets.insert(key, active);
        let init = if active { 1.0 } else { 0.0 };
        let pill = self
            .toggle_knob_anim
            .entry(key)
            .or_insert_with(|| StretchyPill::new(init, init));
        (pill.start.value, pill.end.value)
    }

    pub fn has_text_focus(&self) -> bool {
        self.todo_input_active
            || self.clip_search_active
            || self.apps_search_active
            || self.hex_input_active
            || self.city_input_active
            || self.feedback_input_active
            || self.wifi_password_active
    }

    pub fn active_text_field_id(&self) -> (u8, usize) {
        if self.feedback_input_active {
            (1, self.feedback_message.len())
        } else if self.hex_input_active {
            (2, self.hex_buffer.chars().count())
        } else if self.wifi_password_active {
            (3, self.wifi_password.chars().count())
        } else if self.city_input_active {
            (4, self.city_buffer.chars().count())
        } else if self.clip_search_active {
            (5, self.clip_search.chars().count())
        } else if self.todo_input_active {
            (6, self.todo_buffer.chars().count())
        } else if self.apps_search_active {
            (7, self.apps_search.chars().count())
        } else {
            (0, 0)
        }
    }

    /// Keeps `text_edit` aligned with whichever textbox currently has focus.
    /// Snaps cursor to end whenever focus switches to a different field.
    pub fn sync_text_edit(&mut self) -> (u8, usize) {
        let (id, len) = self.active_text_field_id();
        if id != self.text_edit_field {
            self.text_edit_field = id;
            self.text_edit.reset_to(len);
        } else {
            self.text_edit.clamp_to(len);
        }
        (id, len)
    }

    pub fn reset_caret_blink(&mut self) {
        self.caret_started = Instant::now();
    }

    pub fn caret_visible(&self) -> bool {
        self.has_text_focus() && ((self.caret_started.elapsed().as_millis() / 530) % 2) == 0
    }

    pub fn blur_text_inputs(&mut self) -> bool {
        let had = self.has_text_focus();
        self.todo_input_active = false;
        self.clip_search_active = false;
        self.apps_search_active = false;
        self.hex_input_active = false;
        self.hex_error = false;
        self.city_input_active = false;
        self.city_search_due = None;
        self.city_search_loading = false;
        self.feedback_input_active = false;
        self.wifi_password_active = false;
        had
    }

    fn settings_choice_visible(&self, choice: SettingsChoice) -> bool {
        let section = choice.section();
        (self.settings_open && self.settings_section == section)
            || matches!(self.previous_view, Some(PanelView::Settings(previous)) if previous == section)
    }

    pub fn begin_view_change(&mut self) {
        if self.expanded {
            self.reset_anim_clock();
            self.previous_size = self.panel_size();
            self.previous_view = Some(self.panel_view());
            self.spring_tab.set(0.0);
        }
    }

    /// Keep each permission request addressable while presenting a single card per session.
    pub fn visible_activity_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = Vec::new();
        for (idx, activity) in self.live_activities.iter().enumerate() {
            if activity.id.ends_with("-passive") && self.live_activities.iter().any(|other| other.source == activity.source && !other.id.ends_with("-passive")) {
                continue;
            }
            if let Some(slot) = indices.iter_mut().find(|slot| self.live_activities[**slot].session_id() == activity.session_id()) {
                let previous = &self.live_activities[*slot];
                let rank = |a: &LiveActivity| (!a.is_unresolved_agent_approval(), a.started);
                if rank(activity) < rank(previous) {
                    *slot = idx;
                }
            } else {
                indices.push(idx);
            }
        }
        indices
    }

    pub fn session_activity(&self, idx: usize) -> LiveActivity {
        let mut activity = self.live_activities[idx].clone();
        if activity.is_approval_request() {
            if let Some(parent) = self.live_activities.iter().find(|a| a.id == activity.session_id()) {
                activity.telemetry.fill_missing(&parent.telemetry);
                activity.progress = activity.progress.or(parent.progress);
                activity.target_hwnd = activity.target_hwnd.or(parent.target_hwnd);
                activity.target_url = activity.target_url.or_else(|| parent.target_url.clone());
            }
        }
        activity
    }

    pub fn selected_agent_index(&self) -> Option<usize> {
        let id = self.selected_agent_activity.as_deref()?;
        self.visible_activity_indices().into_iter().find(|&idx| self.live_activities[idx].session_id() == id)
    }

    pub fn live_event_is_visible_in_recent(&self, event: &LiveEvent) -> bool {
        self.expanded && !self.settings_open && self.active_tab == TabId::Today
            && self.today_activity_view && self.selected_agent_activity.is_none()
            && event.system_icon.is_none()
            && self.recent_live_events.iter().take(3).any(|recent| recent.id == event.id)
    }

    /// Indices of active sessions ordered for Today -> Live Working Station.
    /// Pending approvals always lead so they appear on Page 1.
    pub fn sorted_working_station_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = self.visible_activity_indices()
            .into_iter()
            .filter(|&idx| self.live_activities[idx].is_working_station_item())
            .collect();
        indices.sort_by_key(|&idx| self.live_activities[idx].station_priority());
        indices
    }

    pub fn activity_has_limits(&self, activity: &LiveActivity) -> bool {
        let usage = self
            .live
            .agents
            .usage
            .iter()
            .find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == activity.source);
        let primary = usage
            .and_then(|u| u.primary_limit.as_ref())
            .map(|p| p.used_percent)
            .or(activity.telemetry.limit_percent)
            .is_some_and(|p| p.is_finite());
        let secondary = usage
            .and_then(|u| u.secondary_limit.as_ref())
            .map(|p| p.used_percent)
            .or(activity.telemetry.secondary_limit_percent)
            .is_some_and(|p| p.is_finite());
        primary || secondary
    }

    pub fn agent_details_height(&self, activity: &LiveActivity) -> f32 {
        if self.agent_timeline {
            return 436.0;
        }
        let has_context = activity.has_context_telemetry();
        let has_metrics_row = activity.has_token_telemetry() || self.activity_has_limits(activity);
        let has_project = activity
            .telemetry
            .project
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_session = activity
            .telemetry
            .session
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_model = activity
            .telemetry
            .model
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_identity = has_project || has_session || has_model;

        // Shell chrome (70) + Details header & gap (42) = 112.
        let row1_h = if has_context { 104.0 } else { 96.0 };
        let mut h: f32 = 112.0 + row1_h;
        if has_metrics_row {
            h += 12.0 + 114.0;
        }
        if has_identity {
            let row3_h = if has_project || has_session { 86.0 } else { 58.0 };
            h += 12.0 + row3_h;
        }
        h.clamp(208.0, metrics::SETTINGS_SIZE.1)
    }

    pub fn panel_size(&self) -> (f32, f32) {
        if self.release_notice_active {
            (560.0, 356.0)
        } else if self.update_prompt_active {
            (460.0, 152.0)
        } else if self.settings_open {
            metrics::SETTINGS_SIZE
        } else if self.active_tab == TabId::Controls {
            match self.controls_view {
                ControlsSubView::Main => TabId::Controls.expanded_size(),
                ControlsSubView::WifiPicker | ControlsSubView::BluetoothPicker => (720.0, 428.0),
                ControlsSubView::AudioPicker => (720.0, 452.0),
            }
        } else if self.active_tab == TabId::Today {
            if self.today_activity_view {
                let (base_w, _) = TabId::Today.expanded_size();
                if self.selected_agent_activity.is_some() {
                    if let Some(idx) = self.selected_agent_index() {
                        return (base_w, self.agent_details_height(&self.session_activity(idx)));
                    }
                    return (base_w, 332.0);
                }
                let active = self.sorted_working_station_indices();
                let per_page = 2usize;
                let total_pages = active.len().saturating_sub(1) / per_page + 1;
                let page = self.agent_session_page.min(total_pages - 1);
                let shown: Vec<usize> = active.into_iter().skip(page * per_page).take(per_page).collect();
                // Shell chrome (48 nav + 22 margins) + Live header (38) + Working Station header (22) = 130.
                let mut body_h = if shown.is_empty() {
                    124.0
                } else {
                    let cards_h: f32 = shown
                        .iter()
                        .map(|&idx| {
                            let a = self.session_activity(idx);
                            a.working_card_height(self.activity_has_limits(&a))
                        })
                        .sum();
                    cards_h + shown.len().saturating_sub(1) as f32 * 6.0 + 8.0
                };
                if !self.recent_live_events.is_empty() {
                    let rc = self.recent_live_events.len().min(3);
                    body_h += 18.0 + rc as f32 * 23.0 + rc.saturating_sub(1) as f32 * 4.0;
                }
                (base_w, (130.0 + body_h).clamp(400.0, metrics::SETTINGS_SIZE.1))
            } else {
                match self.today_view {
                    TodaySubView::Main => TabId::Today.expanded_size(),
                    TodaySubView::FocusTimer => metrics::FOCUS_SUBVIEW_SIZE,
                }
            }
        } else if self.active_tab == TabId::Lyrics {
            match self.config.lyrics_layout {
                LyricsLayout::Stacked => TabId::Lyrics.expanded_size(),
                LyricsLayout::Split => metrics::SPLIT_SIZE,
            }
        } else {
            self.active_tab.expanded_size()
        }
    }

    pub fn should_hide(&self) -> bool {
        if self.monitor_switching {
            return true;
        }
        if self.expanded
            || self.pending_agent_approval().is_some()
            || (self.config.agent_notch_pinned && self.compact_agent_is_active())
            || self.is_live_event_banner_active()
            || self.is_lyrics_sticky()
            || self.is_battery_banner_active()
            || self.is_dev_msg_banner_active()
            || self.is_focus_banner_active()
            || self.active_adjustment().is_some()
        {
            return false;
        }
        match self.config.visibility_mode {
            VisibilityMode::AlwaysVisible => false,
            VisibilityMode::SmartFullscreenHide => self.fullscreen_active && !self.peeking,
            VisibilityMode::AutoHideTopHover => !self.peeking,
        }
    }

    pub fn select_tab(&mut self, tab: TabId) {
        if self.active_tab != tab || self.settings_open || self.release_notice_active {
            self.tab_dir = if tab.index() >= self.active_tab.index() {
                1.0
            } else {
                -1.0
            };
            self.begin_view_change();
            self.release_notice_active = false;
            self.active_tab = tab;
        }
        if tab != TabId::Lyrics {
            self.last_non_lyrics_tab = tab;
        }
        self.settings_open = false;
        self.controls_view = ControlsSubView::Main;
        if tab != TabId::Today {
            self.today_view = TodaySubView::Main;
        }
        self.picker_scroll_target = 0.0;
        self.picker_scroll_anim = 0.0;
        self.pending_power = None;
        self.clip_search_active = false;
        self.todo_input_active = false;
        self.apps_search_active = false;
        self.hex_input_active = false;
        self.city_input_active = false;
        self.city_search_due = None;
        self.city_search_loading = false;
        self.feedback_input_active = false;
        self.update_confirm_open = false;
        self.dirty = true;
    }

    /// Reads a smoothly eased percentage/value gauge (`0..=100` or arbitrary) keyed by `key`.
    /// Registers `target` so the spring tick loop advances it smoothly and stops once settled.
    pub fn smooth_agent_gauge(&mut self, key: u64, target: f32) -> f32 {
        let tgt = if target.is_finite() { target } else { 0.0 };
        self.agent_gauge_targets.insert(key, tgt);
        *self.agent_gauge_anim.entry(key).or_insert(tgt)
    }

    pub fn smooth_agent_gauge_from_zero(&mut self, key: u64, target: f32) -> f32 {
        let tgt = if target.is_finite() { target } else { 0.0 };
        self.agent_gauge_targets.insert(key, tgt);
        *self.agent_gauge_anim.entry(key).or_insert(0.0)
    }

    pub fn trigger_integration_switch(&mut self) {
        self.integration_detail_spring.set(0.0);
        self.integration_blob_spring.set(0.0);
    }

    pub fn trigger_agent_details_enter(&mut self) {
        self.agent_details_spring.set(0.0);
        self.agent_timeline_spring.set(0.0);
        self.agent_gauge_anim.clear();
        self.agent_gauge_targets.clear();
    }

    pub fn hover_t(&self, action: HitAction) -> f32 {
        let key = action_key(action);
        self.hover_anim.get(&key).copied().unwrap_or(0.0)
    }

    pub fn press_t(&self, action: HitAction) -> f32 {
        let key = action_key(action);
        match self.press_anim {
            Some((k, v)) if k == key => v,
            _ => 0.0,
        }
    }

    pub fn trigger_press(&mut self, action: HitAction) {
        self.press_anim = Some((action_key(action), 1.0));
        self.dirty = true;
    }

    pub fn reset_anim_clock(&mut self) {
        self.last_tick = Instant::now();
    }

    /// True when the Wallpaper 3D wheel loops endlessly (`5` or more wallpapers).
    pub fn wallpaper_is_endless(&self) -> bool {
        self.live.wallpapers.len() >= 5
    }

    /// Keeps wallpaper carousel bounds consistent when the list length changes.
    pub fn sync_wallpaper_bounds(&mut self) {
        let len = self.live.wallpapers.len();
        if len <= 1 {
            self.wp_max_scroll = 0.0;
            self.wp_scroll_target = 0.0;
            self.wp_scroll_anim = 0.0;
            self.wp_scroll_vel = 0.0;
            self.wp_snap_at = None;
            return;
        }
        let max = (len - 1) as f32;
        self.wp_max_scroll = max;
        if len < 5 {
            self.wp_scroll_target = self.wp_scroll_target.clamp(0.0, max);
            self.wp_scroll_anim = self.wp_scroll_anim.clamp(0.0, max);
            self.wp_snap_at = None;
        }
    }

    /// Scrolls the wallpaper wheel by `delta_slots`. When `snap_later` is true
    /// (smooth trackpad/continuous scroll), the wheel gently settles onto the
    /// nearest card after scrolling stops.
    pub fn scroll_wallpaper_by(&mut self, delta_slots: f32, discrete_step: bool) {
        let len = self.live.wallpapers.len();
        if len <= 1 {
            return;
        }
        let endless = len >= 5;
        let max = (len - 1) as f32;
        let mut next = if discrete_step {
            self.wp_scroll_target.round() + delta_slots
        } else {
            self.wp_scroll_target + delta_slots
        };
        if !endless {
            next = next.clamp(0.0, max);
        }
        self.wp_scroll_target = next;
        self.wp_snap_at = if discrete_step {
            None
        } else {
            Some(Instant::now() + Duration::from_millis(140))
        };
        self.dirty = true;
    }

    /// Centers the wallpaper matching `id` using the shortest arc on endless wheels.
    pub fn center_wallpaper_id(&mut self, id: u64) {
        let len = self.live.wallpapers.len();
        let Some(idx) = self.live.wallpapers.iter().position(|w| w.id == id) else {
            return;
        };
        let target = if len >= 5 {
            let n = len as f32;
            let cur_mod = self.wp_scroll_anim.rem_euclid(n);
            let mut delta = idx as f32 - cur_mod;
            if delta > n * 0.5 {
                delta -= n;
            } else if delta < -n * 0.5 {
                delta += n;
            }
            self.wp_scroll_anim + delta
        } else {
            (idx as f32).clamp(0.0, (len.saturating_sub(1)) as f32)
        };
        self.wp_scroll_target = target;
        self.wp_snap_at = None;
        self.dirty = true;
    }

    /// Snaps `wp_scroll_target` to the nearest integer slot (bounded when `< 5`).
    pub fn snap_wallpaper_target(&mut self) {
        let len = self.live.wallpapers.len();
        if len <= 1 {
            self.wp_scroll_target = 0.0;
            return;
        }
        let mut snapped = self.wp_scroll_target.round();
        if len < 5 {
            snapped = snapped.clamp(0.0, (len - 1) as f32);
        }
        self.wp_scroll_target = snapped;
    }

    /// Wraps endless scroll coordinates back toward `[0, len)` once settled so
    /// floating-point precision stays crisp after many spins.
    fn normalize_wallpaper_scroll(&mut self) {
        let len = self.live.wallpapers.len();
        if len >= 5 {
            let n = len as f32;
            let wrapped = self.wp_scroll_target.rem_euclid(n);
            self.wp_scroll_target = wrapped;
            self.wp_scroll_anim = wrapped;
        }
    }

    /// Returns true when the centered wallpaper card's behind-card glow is animating.
    fn wp_glow_is_moving(&self) -> bool {
        if !self.expanded || self.settings_open || self.active_tab != TabId::Wallpaper {
            return false;
        }
        let add_target = if self.wp_add_mode { 1.0 } else { 0.0 };
        let del_target = if self.wp_delete_mode { 1.0 } else { 0.0 };
        let border_moving = self.wp_del_border_anim.iter().any(|(id, &v)| {
            let t = if self.wp_delete_mode && self.wp_selected_for_delete.contains(id) {
                1.0
            } else {
                0.0
            };
            (v - t).abs() > 0.004
        });
        let glow_moving = !self.wp_add_mode
            && !self.live.wallpapers.is_empty()
            && (self.wp_glow_t - self.wp_glow_target()).abs() > 0.004;
        glow_moving
            || (self.wp_add_anim - add_target).abs() > 0.004
            || (self.wp_del_mode_anim - del_target).abs() > 0.004
            || border_moving
    }

    fn wp_glow_target(&self) -> f32 {
        let scrolling = (self.wp_scroll_anim - self.wp_scroll_target).abs() > 0.015
            || self.wp_scroll_vel.abs() > 0.02
            || self.wp_snap_at.is_some();
        if scrolling || self.wp_add_mode || self.live.wallpapers.is_empty() {
            0.0
        } else {
            1.0
        }
    }

    /// Returns the index of the wallpaper currently closest to center.
    pub fn wp_centered_index(&self) -> Option<usize> {
        let len = self.live.wallpapers.len();
        if len == 0 {
            return None;
        }
        if len >= 5 {
            let idx = (self.wp_scroll_anim.round() as i64).rem_euclid(len as i64) as usize;
            Some(idx)
        } else {
            let idx = self.wp_scroll_anim.round().clamp(0.0, (len - 1) as f32) as usize;
            Some(idx)
        }
    }

    /// Default accent when no song is loaded in the player: active wallpaper color (when enabled)
    /// or the user's manual Settings color as fallback.
    pub fn default_accent_rgb(&self) -> RgbColor {
        if self.config.accent_from_wallpaper {
            if let Some(wp_avg) = self.live.active_wallpaper_accent {
                return wp_avg;
            }
        }
        self.config.accent
    }

    pub fn target_accent_rgb(&self) -> RgbColor {
        if self.live.media.active {
            if let Some(avg) = self.media_avg_accent {
                return avg;
            }
        }
        self.default_accent_rgb()
    }

    pub fn current_accent(&self) -> RgbColor {
        RgbColor::new(
            self.accent_rgb[0].round().clamp(0.0, 255.0) as u8,
            self.accent_rgb[1].round().clamp(0.0, 255.0) as u8,
            self.accent_rgb[2].round().clamp(0.0, 255.0) as u8,
        )
    }

    pub fn is_animating(&self) -> bool {
        let (tw, th) = self.target_size();
        let target_hide = if self.should_hide() { 1.0 } else { 0.0 };
        let target_exp = if self.expanded { 1.0 } else { 0.0 };
        let target_settings = if self.settings_open { 1.0 } else { 0.0 };
        let target_media = if self.compact_page() == CompactPage::Media { 1.0 } else { 0.0 };
        let target_power = if self.pending_power.is_some() { 1.0 } else { 0.0 };

        let hover_key = self.hover_action.map(action_key);
        let hover_moving = self.hover_anim.iter().any(|(&k, &v)| {
            let target = if hover_key == Some(k) { 1.0 } else { 0.0 };
            (v - target).abs() > 0.005
        });

        let pill_moving = self.tab_pill_init
            && self.tab_pill_target.map_or(false, |(tx, tw)| {
                self.tab_pill.is_moving(tx, tx + tw, 0.25)
            });
        let settings_choice_moving = SettingsChoice::ALL.into_iter().any(|choice| {
            let target = choice.target(&self.config, self.feedback_kind);
            self.settings_choice_visible(choice)
                && self.settings_choice_pills[choice as usize]
                    .is_moving(target, target + 1.0, SETTINGS_SELECTION_EPSILON)
        });
        let section_slot = self.settings_section.slot();
        let settings_section_moving = self.settings_section_pill.is_moving(
            section_slot,
            section_slot + 1.0,
            SETTINGS_SELECTION_EPSILON,
        );
        let monitor_slot = self.preferred_monitor_slot();
        let monitor_pill_moving = self.settings_open
            && self.settings_section == SettingsSection::Behavior
            && self.monitor_pill.is_moving(
                monitor_slot,
                monitor_slot + 1.0,
                SETTINGS_SELECTION_EPSILON,
            );
        let toggle_moving = self.toggle_anim.iter().any(|(&k, &v)| {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            (v - target).abs() > 0.004
        }) || self.toggle_knob_anim.iter().any(|(&k, pill)| {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            pill.is_moving(target, target, 0.002)
        });
        let frost_moving = (self.frost_anim - self.config.glass_frost.clamp(0.0, 1.0)).abs() > 0.002;
        let controls_visible =
            self.expanded && !self.settings_open && self.active_tab == TabId::Controls;
        let vol_target = if self.live.audio.muted {
            0.0
        } else {
            self.live.audio.volume.clamp(0.0, 1.0)
        };
        let bri_target = self
            .live
            .controls
            .brightness
            .map(|b| b as f32 / 100.0)
            .unwrap_or(0.0);
        let mic_target = if !self.live.audio.mic_available || self.live.audio.mic_muted {
            0.0
        } else {
            self.live.audio.mic_volume.clamp(0.0, 1.0)
        };
        let sliders_moving = controls_visible
            && (self.volume_fluid.is_moving(vol_target)
                || self.brightness_fluid.is_moving(bri_target)
                || self.mic_volume_fluid.is_moving(mic_target));
        let clip_visible =
            self.expanded && !self.settings_open && self.active_tab == TabId::Clipboard;
        let clip_target = ClipboardFilter::ALL
            .iter()
            .position(|&f| f == self.clip_filter)
            .unwrap_or(0) as f32;
        let clip_moving = clip_visible
            && self
                .clip_filter_pill
                .is_moving(clip_target, clip_target + 1.0, SETTINGS_SELECTION_EPSILON);
        let details_visible = self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Today
            && self.today_activity_view
            && self.selected_agent_activity.is_some();
        let details_target = if self.agent_timeline { 1.0 } else { 0.0 };
        let details_moving = details_visible
            && (self.agent_details_pill.is_moving(
                details_target,
                details_target + 1.0,
                SETTINGS_SELECTION_EPSILON,
            ) || self.agent_timeline_spring.is_moving(details_target, 0.004)
                || self.agent_timeline_page_slide.is_moving(0.0, 0.005));
        let agent_motion_moving = (self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Today
            && (self.today_live_subview_spring.is_moving(if self.today_activity_view { 1.0 } else { 0.0 }, 0.004)
                || self.agent_details_spring.is_moving(if self.selected_agent_activity.is_some() { 1.0 } else { 0.0 }, 0.004)
                || self.agent_page_slide.is_moving(0.0, 0.005)
                || self.agent_limit_tip_spring.is_moving(if self.agent_limit_tip_active { 1.0 } else { 0.0 }, 0.005)
                || self.live_card_enter_spring.values().any(|s| s.is_moving(1.0, 0.005))
                || self.live_card_y_targets.iter().any(|(id, &tgt)| {
                    self.live_card_y_spring.get(id).is_some_and(|s| s.is_moving(tgt, 0.25))
                })
                || self.live_recent_alpha.values().any(|&v| v < 0.995)
                || self.agent_gauge_targets.iter().any(|(k, &t)| {
                    self.agent_gauge_anim.get(k).is_some_and(|&v| (v - t).abs() > 0.15)
                })))
            || (self.expanded
                && self.settings_open
                && self.settings_section == SettingsSection::Integrations
                && (self.integration_detail_spring.is_moving(1.0, 0.004)
                    || self.integration_blob_spring.is_moving(1.0, 0.004)));
        let stats_visible =
            self.expanded && !self.settings_open && self.active_tab == TabId::Stats;
        let sort_target = if self.stats_sort == StatsSort::Cpu {
            0.0
        } else {
            1.0
        };
        let stats_moving = (stats_visible
            && (self.stats_sort_pill.is_moving(sort_target, sort_target + 1.0, SETTINGS_SELECTION_EPSILON)
                || (self.cpu_anim - self.live.stats.cpu_pct).abs() > 0.15
                || (self.gpu_anim - self.live.stats.gpu_pct.unwrap_or(0.0)).abs() > 0.15
                || (self.ram_anim - self.live.stats.ram_pct).abs() > 0.15))
            || details_moving
            || agent_motion_moving;

        let target_acc = self.target_accent_rgb();
        let accent_moving = (self.accent_rgb[0] - target_acc.r as f32).abs() > 0.5
            || (self.accent_rgb[1] - target_acc.g as f32).abs() > 0.5
            || (self.accent_rgb[2] - target_acc.b as f32).abs() > 0.5;
        let target_oled = if self.config.appearance_mode == AppearanceMode::OledBlack {
            1.0
        } else {
            0.0
        };
        let oled_moving = (self.appearance_oled_anim - target_oled).abs() > 0.001;
        let target_posture = if self.config.posture == Posture::FloatingPill {
            1.0
        } else {
            0.0
        };
        let posture_moving = self.spring_posture.is_moving(target_posture, 0.002);

        let lyric_scrolling = self.should_drive_lyrics()
            && ((self.lyric_scroll_pos - self.lyric_target()).abs() > 0.004
                || self.lyric_scroll_vel.abs() > 0.01
                || self.lyric_returning);

        let weather_loading = self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Today
            && self.live.today.weather.loading;
        let picker_scanning = self.is_picker_scanning_visible();

        let focus_today_presets = [300u32, 900, 1500, 2700];
        let focus_sub_presets = [900u32, 1500, 2700, 3600, 5400];
        let today_preset_idx = focus_today_presets
            .iter()
            .position(|&s| s == self.focus_duration_secs);
        let sub_cur_mins = (self.focus_duration_secs as f32 / 60.0).round() as u32;
        let sub_preset_idx = focus_sub_presets
            .iter()
            .position(|&s| s / 60 == sub_cur_mins);
        let target_today_preset_a = if today_preset_idx.is_some() { 1.0 } else { 0.0 };
        let target_sub_preset_a = if sub_preset_idx.is_some() { 1.0 } else { 0.0 };
        let focus_glow_target = if self.focus_running
            || self
                .focus_finished_flash
                .map(|t| t.elapsed().as_secs_f32() < 4.5)
                .unwrap_or(false)
        {
            1.0
        } else {
            0.0
        };
        let focus_sound_target = if self.config.timer_sound_enabled { 1.0 } else { 0.0 };
        let focus_fp_target = if self.focus_has_started || self.focus_running {
            self.focus_phase_progress()
        } else if self.focus_finished_flash.is_some() {
            1.0
        } else {
            0.0
        };
        let focus_active_target = if self.focus_has_started || self.focus_running {
            1.0
        } else {
            0.0
        };
        let focus_anim_moving = (self.focus_glow_anim - focus_glow_target).abs() > 0.003
            || (self.focus_active_anim - focus_active_target).abs() > 0.003
            || (self.focus_sound_anim - focus_sound_target).abs() > 0.003
            || (self.focus_progress_anim - focus_fp_target).abs() > 0.001
            || self.focus_clock_sliding
            || (self.focus_today_preset_alpha - target_today_preset_a).abs() > 0.005
            || (self.focus_sub_preset_alpha - target_sub_preset_a).abs() > 0.005
            || today_preset_idx.is_some_and(|i| {
                let p = i as f32;
                self.focus_today_preset_pill
                    .is_moving(p, p + 1.0, SETTINGS_SELECTION_EPSILON)
            })
            || sub_preset_idx.is_some_and(|i| {
                let p = i as f32;
                self.focus_sub_preset_pill
                    .is_moving(p, p + 1.0, SETTINGS_SELECTION_EPSILON)
            })
            || self.spring_focus_today_title.is_moving(1.0, 0.004)
            || self.spring_focus_btn.is_moving(1.0, 0.004)
            || self.spring_focus_badge.is_moving(1.0, 0.004);

        self.spring_w.is_moving(tw, 0.35)
            || self.spring_h.is_moving(th, 0.35)
            || self.spring_hide.is_moving(target_hide, 0.004)
            || self.spring_expand.is_moving(target_exp, 0.0005)
            || (self.focus_wheel_pos - self.focus_wheel_target).abs() > 0.004
            || (self.focus_hour_wheel_pos - self.focus_hour_wheel_target).abs() > 0.004
            || self.spring_focus_breaks_num.is_moving(1.0, 0.004)
            || self.spring_focus_break_dur_num.is_moving(1.0, 0.004)
            || focus_anim_moving
            || self.is_focus_banner_active()
            || (self.adjustment_overlay_visible() && self.active_adjustment().is_some_and(|feedback| feedback.animating(Instant::now())))
            || (self.focus_running
                && self.expanded
                && !self.settings_open
                && self.active_tab == TabId::Today
                && (self.today_view == TodaySubView::FocusTimer || self.focus_is_on_break()))
            || self.spring_settings.is_moving(target_settings, 0.004)
            || self.spring_media.is_moving(target_media, 0.004)
            || self.spring_tab.is_moving(1.0, 0.004)
            || ((self.expanded || self.expand_progress > 0.0)
                && self
                    .lyrics_tab_spring
                    .is_moving(self.lyrics_tab_target(), 0.004))
            || self.spring_lyric.is_moving(1.0, 0.004)
            || self.spring_lyric_nudge.is_moving(1.0, 0.004)
            || self.spring_picker_detail.is_moving(1.0, 0.004)
            || self.media_clock_slew.abs() > 0.004
            || self.artwork_mix < 1.0
            || lyric_scrolling
            || self.spring_power_confirm.is_moving(target_power, 0.004)
            || pill_moving
            || settings_section_moving
            || monitor_pill_moving
            || settings_choice_moving
            || toggle_moving
            || frost_moving
            || sliders_moving
            || clip_moving
            || stats_moving
            || hover_moving
            || self.press_anim.is_some()
            || accent_moving
            || oled_moving
            || posture_moving
            || self.is_battery_banner_active()
            || self.is_dev_msg_banner_active()
            || self.shelf_drag_hover
            || self.clip_copied_flash.is_some()
            || self.focus_finished_flash.is_some()
            || (self.picker_scroll_anim - self.picker_scroll_target).abs() > 0.25
            || (self.audio_out_scroll_anim - self.audio_out_scroll_target).abs() > 0.25
            || (self.audio_in_scroll_anim - self.audio_in_scroll_target).abs() > 0.25
            || self.audio_picker_is_animating()
            || self.media_seek_is_animating()
            || (self.clip_scroll_anim - self.clip_scroll_target).abs() > 0.25
            || (self.feedback_scroll_anim - self.feedback_scroll_target).abs() > 0.25
            || (self.behavior_scroll_anim - self.behavior_scroll_target).abs() > 0.25
            || (self.todo_scroll_anim - self.todo_scroll_target).abs() > 0.25
            || (self.apps_scroll_anim - self.apps_scroll_target).abs() > 0.25
            || (self.wp_scroll_anim - self.wp_scroll_target).abs() > 0.001
            || self.wp_scroll_vel.abs() > 0.002
            || self.wp_snap_at.is_some()
            || self.wp_glow_is_moving()
            || (self.shelf_scroll_anim - self.shelf_scroll_target).abs() > 0.25
            || weather_loading
            || picker_scanning
    }

    pub fn visual_media_seek_ratio(&self, target_ratio: f32) -> f32 {
        let clamped = target_ratio.clamp(0.0, 1.0);
        if !self.media_seek_anim_init
            || (self.active_drag == Some(ActiveDrag::MediaSeek) && self.media_seek_has_dragged)
        {
            clamped
        } else {
            self.media_seek_anim.value.clamp(0.0, 1.0)
        }
    }

    pub fn media_seek_is_animating(&self) -> bool {
        if !self.media_seek_anim_init || self.live.media.duration_secs <= 0.5 {
            return false;
        }
        let target = (self.current_playback_pos() / self.live.media.duration_secs).clamp(0.0, 1.0) as f32;
        self.media_seek_anim.is_moving(target, 0.0008)
    }

    pub fn audio_picker_is_animating(&self) -> bool {
        let out_moving = self
            .audio_out_pill_init
            && self
                .live
                .audio
                .outputs
                .iter()
                .position(|d| d.is_default)
                .map(|idx| self.audio_out_pill.is_moving(idx as f32, idx as f32 + 1.0, 0.002))
                .unwrap_or(false);
        let in_moving = self
            .audio_in_pill_init
            && self
                .live
                .audio
                .inputs
                .iter()
                .position(|d| d.is_default)
                .map(|idx| self.audio_in_pill.is_moving(idx as f32, idx as f32 + 1.0, 0.002))
                .unwrap_or(false);
        let dev_moving = self
            .live
            .audio
            .outputs
            .iter()
            .chain(self.live.audio.inputs.iter())
            .any(|dev| {
                let target = if dev.is_default { 1.0 } else { 0.0 };
                self.audio_device_active_t
                    .get(&dev.id)
                    .map(|&v| (v - target).abs() > 0.002)
                    .unwrap_or(false)
            });
        out_moving || in_moving || dev_moving
    }

    pub fn is_picker_scanning_visible(&self) -> bool {
        self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Controls
            && self.controls_view != ControlsSubView::Main
            && self.live.picker_scanning
    }

    pub fn is_focus_banner_active(&self) -> bool {
        self.focus_banner.is_some()
            && self
                .focus_banner_until
                .map(|u| Instant::now() < u)
                .unwrap_or(false)
    }

    pub fn active_adjustment(&self) -> Option<AdjustmentFeedback> {
        self.adjustment_feedback.filter(|feedback| Instant::now() < feedback.until)
    }

    pub fn show_adjustment(&mut self, kind: AdjustmentKind, percent: Option<u8>) {
        let now = Instant::now();
        let started = self.active_adjustment().filter(|feedback| feedback.kind == kind)
            .map_or(now, |feedback| feedback.started);
        self.adjustment_feedback = Some(AdjustmentFeedback {
            kind, percent, started, until: now + Duration::from_millis(1250),
        });
        self.dirty = true;
    }

    pub fn adjustment_overlay_visible(&self) -> bool {
        let Some(feedback) = self.active_adjustment() else { return false; };
        if !self.expanded || self.settings_open || self.active_tab != TabId::Controls || self.prompt_active() {
            return true;
        }
        match self.controls_view {
            ControlsSubView::Main => false,
            ControlsSubView::AudioPicker => feedback.kind != AdjustmentKind::Volume,
            _ => true,
        }
    }

    pub fn refresh_adjustment(&mut self) -> bool {
        if self.adjustment_feedback.is_some() && self.active_adjustment().is_none() {
            self.adjustment_feedback = None;
            self.dirty = true;
            true
        } else { false }
    }

    pub fn trigger_focus_banner(&mut self, kind: FocusBannerKind, duration_ms: u64) {
        let now = Instant::now();
        self.focus_banner = Some(kind);
        self.focus_banner_started = Some(now);
        self.focus_banner_until = Some(now + Duration::from_millis(duration_ms));
        self.focus_banner_phase = 0.0;
        self.dirty = true;
    }

    pub fn refresh_focus_banner(&mut self) -> bool {
        if self.focus_banner.is_some() && !self.is_focus_banner_active() {
            self.focus_banner = None;
            self.focus_banner_started = None;
            self.focus_banner_until = None;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn focus_segment_secs(focus_total_secs: u32, break_count: u32, idx: u32) -> u32 {
        let parts = break_count.saturating_add(1).max(1);
        let base = focus_total_secs / parts;
        let rem = focus_total_secs % parts;
        if idx + 1 == parts {
            base + rem
        } else {
            base
        }
    }

    pub fn focus_is_on_break(&self) -> bool {
        matches!(self.focus_phase, FocusPhase::Break { .. })
    }

    pub fn focus_current_part_info(&self) -> (u32, u32) {
        let total_parts = self.focus_break_count + 1;
        match self.focus_phase {
            FocusPhase::Focus { segment } => ((segment + 1).min(total_parts), total_parts),
            FocusPhase::Break { index } => ((index + 1).min(self.focus_break_count.max(1)), self.focus_break_count.max(1)),
        }
    }

    pub fn focus_total_session_secs(&self) -> u32 {
        self.focus_duration_secs
            .saturating_add(self.focus_break_count.saturating_mul(self.focus_break_duration_secs))
    }

    pub fn focus_phase_progress(&self) -> f32 {
        let dur = (self.focus_phase_duration_secs as f32).max(1.0);
        (1.0 - self.focus_phase_remaining_secs / dur).clamp(0.0, 1.0)
    }

    pub fn focus_display_remaining_secs(&self) -> f32 {
        if self.focus_has_started || self.focus_running {
            self.focus_phase_remaining_secs.max(0.0)
        } else {
            self.focus_duration_secs as f32
        }
    }

    pub fn sync_focus_remaining_total(&mut self) {
        match self.focus_phase {
            FocusPhase::Focus { segment } => {
                let mut rem = self.focus_phase_remaining_secs.max(0.0);
                for idx in (segment + 1)..=self.focus_break_count {
                    rem += Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        idx,
                    ) as f32;
                }
                self.focus_remaining_secs = rem.clamp(0.0, self.focus_duration_secs as f32);
            }
            FocusPhase::Break { index } => {
                let mut rem = 0.0;
                for idx in (index + 1)..=self.focus_break_count {
                    rem += Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        idx,
                    ) as f32;
                }
                self.focus_remaining_secs = rem.clamp(0.0, self.focus_duration_secs as f32);
            }
        }
    }

    pub fn set_focus_duration_secs(&mut self, secs: u32) {
        let prev_rem = self.focus_animated_display_secs();
        let clamped = secs.clamp(60, 6 * 3600 + 59 * 60);
        self.focus_duration_secs = clamped;
        let total_mins = (clamped as f32 / 60.0).round() as u32;
        self.focus_hour_wheel_target = (total_mins / 60).clamp(0, 6) as f32;
        self.focus_wheel_target = (total_mins % 60) as f32;
        self.reset_focus_timer();
        // Smoothly roll the displayed countdown clock from the previous preset duration.
        self.focus_clock_anim = prev_rem;
        self.focus_clock_sliding = (prev_rem - clamped as f32).abs() > 0.5;
    }

    pub fn sync_focus_wheels_instant(&mut self) {
        let total_mins = (self.focus_duration_secs as f32 / 60.0).round() as u32;
        let h = (total_mins / 60).clamp(0, 6) as f32;
        let m = (total_mins % 60) as f32;
        self.focus_hour_wheel_pos = h;
        self.focus_hour_wheel_target = h;
        self.focus_wheel_pos = m;
        self.focus_wheel_target = m;
    }

    pub fn set_focus_hours_mins(&mut self, hours: u32, mins: u32) {
        let h = hours.clamp(0, 6);
        let m = mins.clamp(0, 59);
        let total_mins = (h * 60 + m).max(1);
        self.set_focus_duration_secs(total_mins * 60);
    }

    pub fn set_focus_break_count(&mut self, count: u32) {
        let clamped = count.clamp(0, 6);
        if self.focus_break_count != clamped {
            self.focus_breaks_prev = Some(self.focus_break_count.to_string());
            self.focus_breaks_dir = if clamped > self.focus_break_count { 1.0 } else { -1.0 };
            self.spring_focus_breaks_num.set(0.0);
            self.focus_break_count = clamped;
            if !self.focus_running && !self.focus_has_started {
                let seg0 = Self::focus_segment_secs(self.focus_duration_secs, clamped, 0);
                self.focus_phase = FocusPhase::Focus { segment: 0 };
                self.focus_phase_duration_secs = seg0;
                self.focus_phase_remaining_secs = seg0 as f32;
            }
            self.save_focus_timer_state();
            self.dirty = true;
        }
    }

    pub fn set_focus_break_mins(&mut self, mins: u32) {
        let clamped = mins.clamp(1, 30);
        let secs = clamped * 60;
        if self.focus_break_duration_secs != secs {
            let old_mins = (self.focus_break_duration_secs / 60).max(1);
            self.focus_break_dur_prev = Some(format!("{old_mins}m"));
            self.focus_break_dur_dir = if clamped > old_mins { 1.0 } else { -1.0 };
            self.spring_focus_break_dur_num.set(0.0);
            self.focus_break_duration_secs = secs;
            self.save_focus_timer_state();
            self.dirty = true;
        }
    }

    pub fn reset_focus_timer(&mut self) {
        let prev_rem = self.focus_display_remaining_secs();
        let seg0 = Self::focus_segment_secs(self.focus_duration_secs, self.focus_break_count, 0);
        self.focus_running = false;
        self.sync_compact_pages();
        self.focus_has_started = false;
        self.focus_phase = FocusPhase::Focus { segment: 0 };
        self.focus_phase_duration_secs = seg0;
        self.focus_phase_remaining_secs = seg0 as f32;
        self.focus_remaining_secs = self.focus_duration_secs as f32;
        // Keep focus_progress_anim & start focus_clock_anim from previous remaining time so reset animates smoothly.
        self.focus_clock_anim = prev_rem;
        self.focus_clock_sliding = (prev_rem - self.focus_duration_secs as f32).abs() > 0.5;
        self.focus_finished_flash = None;
        self.focus_sound_pending = None;
        self.save_focus_timer_state();
        self.dirty = true;
    }

    pub fn focus_animated_display_secs(&self) -> f32 {
        if self.focus_clock_sliding {
            self.focus_clock_anim.max(0.0)
        } else {
            self.focus_display_remaining_secs()
        }
    }

    pub fn set_focus_today_title(&mut self, next: &str) {
        if self.focus_today_title_cur != next {
            self.focus_today_title_prev = Some(std::mem::replace(
                &mut self.focus_today_title_cur,
                next.to_string(),
            ));
            self.spring_focus_today_title.set(0.0);
        }
    }

    pub fn set_focus_btn_label(&mut self, next: &str) {
        if self.focus_btn_cur != next {
            self.focus_btn_prev = Some(std::mem::replace(
                &mut self.focus_btn_cur,
                next.to_string(),
            ));
            self.spring_focus_btn.set(0.0);
        }
    }

    pub fn set_focus_badge_label(&mut self, next: &str) {
        if self.focus_badge_cur != next {
            self.focus_badge_prev = Some(std::mem::replace(
                &mut self.focus_badge_cur,
                next.to_string(),
            ));
            self.spring_focus_badge.set(0.0);
        }
    }

    pub fn toggle_focus_timer(&mut self) {
        if self.focus_running {
            self.focus_running = false;
            self.sync_compact_pages();
            self.save_focus_timer_state();
        } else {
            if !self.focus_has_started && self.focus_remaining_secs <= 0.0 {
                self.reset_focus_timer();
            }
            if !self.focus_has_started {
                let seg0 = Self::focus_segment_secs(
                    self.focus_duration_secs,
                    self.focus_break_count,
                    0,
                );
                self.focus_phase = FocusPhase::Focus { segment: 0 };
                self.focus_phase_duration_secs = seg0;
                self.focus_phase_remaining_secs = seg0 as f32;
                self.focus_remaining_secs = self.focus_duration_secs as f32;
                self.focus_progress_anim = 0.0;
                self.focus_has_started = true;
            }
            self.focus_running = true;
            self.focus_last_tick = Instant::now();
            self.focus_finished_flash = None;
        }
        self.dirty = true;
    }

    pub fn skip_focus_phase(&mut self) {
        if !self.focus_has_started && !self.focus_running {
            return;
        }
        let now = Instant::now();
        self.advance_focus_phase(now, false);
        self.save_focus_timer_state();
        self.dirty = true;
    }

    fn advance_focus_phase(&mut self, now: Instant, play_alerts: bool) {
        use crate::sys::timer_sound::FocusSoundKind;
        match self.focus_phase {
            FocusPhase::Focus { segment } => {
                if segment < self.focus_break_count {
                    let break_secs = self.focus_break_duration_secs.max(60);
                    let elapsed_mins = (Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        segment,
                    ) as f32
                        / 60.0)
                        .round()
                        .max(1.0) as u32;
                    let break_mins = (break_secs / 60).max(1);
                    self.focus_phase = FocusPhase::Break { index: segment };
                    self.focus_phase_duration_secs = break_secs;
                    self.focus_phase_remaining_secs = break_secs as f32;
                    self.focus_progress_anim = 0.0;
                    self.sync_focus_remaining_total();
                    if play_alerts {
                        self.focus_sound_pending = Some(FocusSoundKind::BreakStart);
                        self.trigger_focus_banner(
                            FocusBannerKind::BreakStarted {
                                elapsed_mins,
                                break_mins,
                                break_num: segment + 1,
                                total_breaks: self.focus_break_count,
                            },
                            5200,
                        );
                    }
                } else {
                    self.focus_phase = FocusPhase::Focus { segment };
                    self.focus_phase_remaining_secs = 0.0;
                    self.focus_remaining_secs = 0.0;
                    self.focus_progress_anim = 1.0;
                    self.focus_running = false;
                    self.sync_compact_pages();
                    self.focus_has_started = false;
                    self.focus_finished_flash = Some(now);
                    if play_alerts {
                        self.focus_sound_pending = Some(FocusSoundKind::SessionComplete);
                        self.trigger_focus_banner(
                            FocusBannerKind::SessionComplete {
                                focus_mins: (self.focus_duration_secs / 60).max(1),
                                breaks_taken: self.focus_break_count,
                            },
                            5800,
                        );
                    }
                }
            }
            FocusPhase::Break { index } => {
                let next_seg = index + 1;
                let seg_secs = Self::focus_segment_secs(
                    self.focus_duration_secs,
                    self.focus_break_count,
                    next_seg,
                );
                let seg_mins = (seg_secs as f32 / 60.0).round().max(1.0) as u32;
                self.focus_phase = FocusPhase::Focus { segment: next_seg };
                self.focus_phase_duration_secs = seg_secs;
                self.focus_phase_remaining_secs = seg_secs as f32;
                self.focus_progress_anim = 0.0;
                self.sync_focus_remaining_total();
                if play_alerts {
                    self.focus_sound_pending = Some(FocusSoundKind::BreakEnd);
                    self.trigger_focus_banner(
                        FocusBannerKind::BreakEnded {
                            next_part: next_seg + 1,
                            total_parts: self.focus_break_count + 1,
                            segment_mins: seg_mins,
                        },
                        4600,
                    );
                }
            }
        }
    }

    pub fn load_focus_timer_state(&mut self) {
        let Some(path) = crate::config::app_data_dir().map(|d| d.join("timer.json")) else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        self.restore_focus_timer_snapshot(&raw);
    }

    fn restore_focus_timer_snapshot(&mut self, raw: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let Some((duration, remaining, break_count, break_secs)) = parse_timer_snapshot(&value) else {
            return;
        };

        self.focus_duration_secs = duration;
        self.focus_break_count = break_count;
        self.focus_break_duration_secs = break_secs;
        self.sync_focus_wheels_instant();

        let saved_phase = serde_json::from_value::<FocusPhase>(value["phase"].clone())
            .ok()
            .zip(value["phase_remaining_secs"].as_f64())
            .and_then(|(phase, seconds)| {
                let phase_duration = match phase {
                    FocusPhase::Focus { segment } if segment <= break_count => {
                        Self::focus_segment_secs(duration, break_count, segment)
                    }
                    FocusPhase::Break { index } if index < break_count => break_secs,
                    _ => return None,
                };
                Some((phase, phase_duration, seconds.clamp(0.0, f64::from(phase_duration)) as f32))
            });

        let (phase, phase_duration, phase_remaining) = saved_phase.unwrap_or_else(|| {
            // Legacy snapshots only stored total focus time. At a boundary, resume
            // the next focus segment because the elapsed break time is unknown.
            let mut elapsed = duration as f32 - remaining;
            for segment in 0..break_count {
                let secs = Self::focus_segment_secs(duration, break_count, segment);
                if elapsed < secs as f32 {
                    return (FocusPhase::Focus { segment }, secs, secs as f32 - elapsed);
                }
                elapsed -= secs as f32;
            }
            let secs = Self::focus_segment_secs(duration, break_count, break_count);
            (FocusPhase::Focus { segment: break_count }, secs, (secs as f32 - elapsed).max(0.0))
        });

        self.focus_phase = phase;
        self.focus_phase_duration_secs = phase_duration;
        self.focus_phase_remaining_secs = phase_remaining;
        self.focus_has_started = saved_phase
            .and_then(|_| value["has_started"].as_bool())
            .unwrap_or(remaining > 0.0 && remaining < duration as f32);
        self.focus_running = false;
        self.focus_finished_flash = None;
        self.sync_focus_remaining_total();
    }

    pub fn save_focus_timer_state(&self) {
        let Some(path) = crate::config::app_data_dir().map(|d| d.join("timer.json")) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.focus_timer_snapshot().to_string());
    }

    fn focus_timer_snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "duration_secs": self.focus_duration_secs,
            "remaining_secs": self.focus_remaining_secs.max(0.0),
            "break_count": self.focus_break_count,
            "break_duration_secs": self.focus_break_duration_secs,
            "phase": self.focus_phase,
            "phase_remaining_secs": self.focus_phase_remaining_secs,
            "has_started": self.focus_has_started,
        })
    }

    /// Advances the Focus Timer using wall-clock `Instant` without requiring a 100Hz timer.
    /// Returns true if the displayed second changed, phase transitioned, or session completed.
    pub fn step_focus_timer(&mut self) -> bool {
        if !self.focus_running {
            return false;
        }
        let now = Instant::now();
        let dt = (now - self.focus_last_tick).as_secs_f32().max(0.0);
        self.focus_last_tick = now;

        let prev_sec = self.focus_phase_remaining_secs.ceil() as u32;
        self.focus_phase_remaining_secs = (self.focus_phase_remaining_secs - dt).max(0.0);
        let next_sec = self.focus_phase_remaining_secs.ceil() as u32;
        self.sync_focus_remaining_total();

        if self.focus_phase_remaining_secs <= 0.0 {
            self.advance_focus_phase(now, true);
            self.dirty = true;
            return true;
        }
        if next_sec != prev_sec || (self.expanded && self.active_tab == TabId::Today) {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn step_animations(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;

        let hold_expired = self.refresh_lyrics_hold();
        let banner_expired = self.refresh_battery_banner();
        let focus_banner_expired = self.refresh_focus_banner();
        let dev_banner_expired = self.refresh_dev_msg_banner();
        let adjustment_expired = self.refresh_adjustment();
        let live_event_expired = self.refresh_live_events();
        let mut any_moved = hold_expired
            || banner_expired
            || focus_banner_expired
            || dev_banner_expired
            || adjustment_expired
            || live_event_expired;
        if self.is_battery_banner_active() {
            self.battery_anim_phase = (self.battery_anim_phase + dt * 4.2) % std::f32::consts::TAU;
            any_moved = true;
        }
        if self.is_focus_banner_active() || (self.focus_is_on_break() && self.focus_running) {
            self.focus_banner_phase = (self.focus_banner_phase + dt * 4.0) % std::f32::consts::TAU;
            any_moved = true;
        }
        if self.has_live_animation() {
            // Keep monotonic (no 4.19s wrap jump on non-integer sine frequencies)
            self.live_anim_phase += dt * 3.0;
            if self.live_anim_phase > 100_000.0 {
                self.live_anim_phase = 0.0;
            }
            any_moved = true;
        }

        let (tw, th) = self.target_size();
        let target_hide = if self.should_hide() { 1.0 } else { 0.0 };
        let target_exp = if self.expanded { 1.0 } else { 0.0 };
        let target_settings = if self.settings_open { 1.0 } else { 0.0 };
        let target_media = if self.compact_page() == CompactPage::Media { 1.0 } else { 0.0 };
        let target_power = if self.pending_power.is_some() { 1.0 } else { 0.0 };
        let target_oled = if self.config.appearance_mode == AppearanceMode::OledBlack {
            1.0
        } else {
            0.0
        };

        let oled_diff = target_oled - self.appearance_oled_anim;
        if oled_diff.abs() > 0.001 {
            let step = dt / 0.60;
            if oled_diff.abs() <= step {
                self.appearance_oled_anim = target_oled;
            } else {
                self.appearance_oled_anim += oled_diff.signum() * step;
            }
            any_moved = true;
        } else {
            self.appearance_oled_anim = target_oled;
        }
        let target_posture = if self.config.posture == Posture::FloatingPill {
            1.0
        } else {
            0.0
        };
        if self.spring_posture.step(target_posture, dt, 240.0, 22.0, 0.002) {
            any_moved = true;
        }
        self.posture_anim = self.spring_posture.value.clamp(-0.15, 1.15);

        // Snappy organic spring physics for shell geometry & transitions
        if self.expanded && self.expand_progress == 0.0 {
            self.compact_origin = (self.anim_w, self.anim_h);
        } else if !self.expanded && self.expand_progress >= 0.999 {
            self.compact_origin = (tw, th);
        }
        let (k, damping) = if self.expanded { (320.0, 32.0) } else { (420.0, 37.0) };
        any_moved |= self.spring_w.step(tw, dt, k, damping, 0.35);
        any_moved |= self.spring_h.step(th, dt, k, damping, 0.35);
        if self.artwork_mix < 1.0 {
            self.artwork_mix = (self.artwork_mix + dt / 0.28).min(1.0);
            any_moved = true;
        }
        if self.live.today.weather.loading {
            self.weather_spin_angle = (self.weather_spin_angle + dt * 360.0) % 360.0;
            if self.expanded && !self.settings_open && self.active_tab == TabId::Today {
                any_moved = true;
            }
        } else if self.weather_spin_angle != 0.0 {
            self.weather_spin_angle = 0.0;
            any_moved = true;
        }
        any_moved |= self.spring_hide.step(target_hide, dt, 320.0, 34.0, 0.004);
        any_moved |= self.spring_expand.step(target_exp, dt, k, damping, 0.0005);
        if self.active_drag != Some(ActiveDrag::FocusWheel) {
            let diff = self.focus_wheel_target - self.focus_wheel_pos;
            if diff.abs() > 0.002 {
                self.focus_wheel_pos += diff * (1.0 - (-18.0 * dt).exp());
                if (self.focus_wheel_target - self.focus_wheel_pos).abs() <= 0.004 {
                    self.focus_wheel_pos = self.focus_wheel_target;
                } else {
                    any_moved = true;
                }
            } else {
                self.focus_wheel_pos = self.focus_wheel_target;
            }
        }
        if self.active_drag != Some(ActiveDrag::FocusHourWheel) {
            let diff = self.focus_hour_wheel_target - self.focus_hour_wheel_pos;
            if diff.abs() > 0.002 {
                self.focus_hour_wheel_pos += diff * (1.0 - (-18.0 * dt).exp());
                if (self.focus_hour_wheel_target - self.focus_hour_wheel_pos).abs() <= 0.004 {
                    self.focus_hour_wheel_pos = self.focus_hour_wheel_target;
                } else {
                    any_moved = true;
                }
            } else {
                self.focus_hour_wheel_pos = self.focus_hour_wheel_target;
            }
        }
        if self.spring_focus_breaks_num.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_breaks_prev = None;
        }
        if self.spring_focus_break_dur_num.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_break_dur_prev = None;
        }
        let target_fp = if self.focus_has_started || self.focus_running {
            self.focus_phase_progress()
        } else if self.focus_finished_flash.is_some() {
            1.0
        } else {
            0.0
        };
        let fp_diff = target_fp - self.focus_progress_anim;
        if fp_diff.abs() > 0.0005 {
            self.focus_progress_anim += fp_diff * (1.0 - (-10.0 * dt).exp());
            if (target_fp - self.focus_progress_anim).abs() <= 0.0005 {
                self.focus_progress_anim = target_fp;
            } else {
                any_moved = true;
            }
        } else {
            self.focus_progress_anim = target_fp;
        }

        // Smooth crossfade between scroll wheels (0.0) and active countdown clock (1.0) in Focus sub-page.
        let focus_active_target = if self.focus_has_started || self.focus_running {
            1.0
        } else {
            0.0
        };
        let fa_diff = focus_active_target - self.focus_active_anim;
        if fa_diff.abs() > 0.003 {
            self.focus_active_anim += fa_diff * (1.0 - (-11.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_active_anim = focus_active_target;
        }

        // Smooth ambient glow fade for start/pause/reset/complete.
        let focus_glow_target = if self.focus_running
            || self
                .focus_finished_flash
                .map(|t| t.elapsed().as_secs_f32() < 4.5)
                .unwrap_or(false)
        {
            1.0
        } else {
            0.0
        };
        let fg_diff = focus_glow_target - self.focus_glow_anim;
        if fg_diff.abs() > 0.003 {
            self.focus_glow_anim += fg_diff * (1.0 - (-9.5 * dt).exp());
            any_moved = true;
        } else {
            self.focus_glow_anim = focus_glow_target;
        }

        // Smooth sound toggle transition in Focus sub-page.
        let focus_sound_target = if self.config.timer_sound_enabled { 1.0 } else { 0.0 };
        let fs_diff = focus_sound_target - self.focus_sound_anim;
        if fs_diff.abs() > 0.003 {
            self.focus_sound_anim += fs_diff * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_sound_anim = focus_sound_target;
        }

        // Smooth countdown roll back to full duration when reset is clicked.
        if self.focus_clock_sliding {
            let target_rem = self.focus_display_remaining_secs();
            let rem_diff = target_rem - self.focus_clock_anim;
            if rem_diff.abs() <= 0.4 {
                self.focus_clock_anim = target_rem;
                self.focus_clock_sliding = false;
            } else {
                self.focus_clock_anim += rem_diff * (1.0 - (-11.0 * dt).exp());
                any_moved = true;
            }
        } else {
            self.focus_clock_anim = self.focus_display_remaining_secs();
        }

        // Stretchy preset pills on Today's Focus card & Focus sub-page.
        let today_presets = [300u32, 900, 1500, 2700];
        let sub_presets = [900u32, 1500, 2700, 3600, 5400];
        let today_idx = today_presets.iter().position(|&s| s == self.focus_duration_secs);
        let sub_mins = (self.focus_duration_secs as f32 / 60.0).round() as u32;
        let sub_idx = sub_presets.iter().position(|&s| s / 60 == sub_mins);
        let target_today_a = if today_idx.is_some() { 1.0 } else { 0.0 };
        let target_sub_a = if sub_idx.is_some() { 1.0 } else { 0.0 };
        if (self.focus_today_preset_alpha - target_today_a).abs() > 0.005 {
            self.focus_today_preset_alpha +=
                (target_today_a - self.focus_today_preset_alpha) * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_today_preset_alpha = target_today_a;
        }
        if (self.focus_sub_preset_alpha - target_sub_a).abs() > 0.005 {
            self.focus_sub_preset_alpha +=
                (target_sub_a - self.focus_sub_preset_alpha) * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_sub_preset_alpha = target_sub_a;
        }
        if let Some(i) = today_idx {
            let p = i as f32;
            any_moved |= self
                .focus_today_preset_pill
                .step(p, p + 1.0, dt, SETTINGS_SELECTION_EPSILON);
        }
        if let Some(i) = sub_idx {
            let p = i as f32;
            any_moved |= self
                .focus_sub_preset_pill
                .step(p, p + 1.0, dt, SETTINGS_SELECTION_EPSILON);
        }

        // Crossfade/slide springs for Focus status/title/button text.
        if self.spring_focus_today_title.step(1.0, dt, 420.0, 36.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_today_title_prev = None;
        }
        if self.spring_focus_btn.step(1.0, dt, 460.0, 38.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_btn_prev = None;
        }
        if self.spring_focus_badge.step(1.0, dt, 420.0, 36.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_badge_prev = None;
        }
        any_moved |= self
            .spring_settings
            .step(target_settings, dt, 380.0, 38.0, 0.004);
        any_moved |= self
            .spring_media
            .step(target_media, dt, 300.0, 33.0, 0.004);
        any_moved |= self.spring_tab.step(1.0, dt, 560.0, 46.0, 0.004);
        let lyrics_tab_target = self.lyrics_tab_target();
        if self.expanded || self.expand_progress > 0.0 {
            any_moved |= self
                .lyrics_tab_spring
                .step(lyrics_tab_target, dt, 340.0, 37.0, 0.004);
        } else {
            self.lyrics_tab_spring.set(lyrics_tab_target);
        }
        any_moved |= self.spring_lyric.step(1.0, dt, 500.0, 42.0, 0.004);
        if self.spring_lyric_nudge.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.lyric_nudge_prev = None;
        }
        any_moved |= self
            .spring_picker_detail
            .step(1.0, dt, 520.0, 44.0, 0.004);
        any_moved |= self.spring_power_confirm.step(target_power, dt, 380.0, 36.0, 0.004);

        if self.media_clock_slew.abs() > 0.004 {
            self.media_clock_slew *= (-6.5 * dt as f64).exp();
            if self.media_clock_slew.abs() <= 0.004 {
                self.media_clock_slew = 0.0;
            } else {
                any_moved = true;
            }
        } else {
            self.media_clock_slew = 0.0;
        }

        if self.should_drive_lyrics() {
            if let Some((_, until)) = self.lyric_manual_scroll {
                if now >= until {
                    self.lyric_manual_scroll = None;
                    self.lyric_returning = true;
                    any_moved = true;
                }
            }
            let (next_idx, _) = self.active_lyric_text();
            if next_idx != self.active_lyric_idx {
                self.previous_lyric = self.active_lyric_idx;
                self.active_lyric_idx = next_idx;
                self.spring_lyric.set(0.0);
                any_moved = true;
            }
            let target_scroll = self.lyric_target();
            let diff = target_scroll - self.lyric_scroll_pos;
            if self.lyric_manual_scroll.is_none() && !self.lyric_returning && diff.abs() > 4.5 {
                self.lyric_scroll_pos = target_scroll;
                self.lyric_scroll_vel = 0.0;
            } else {
                // Smooth damped spring so manual scrolls and auto-returns feel organic (Apple Music style).
                let stiffness = if self.lyric_manual_scroll.is_some() {
                    240.0
                } else {
                    165.0
                };
                let damping = if self.lyric_manual_scroll.is_some() {
                    30.0
                } else {
                    25.0
                };
                let accel = diff * stiffness - self.lyric_scroll_vel * damping;
                self.lyric_scroll_vel += accel * dt;
                self.lyric_scroll_pos += self.lyric_scroll_vel * dt;
                if (target_scroll - self.lyric_scroll_pos).abs() <= 0.004
                    && self.lyric_scroll_vel.abs() <= 0.01
                {
                    self.lyric_scroll_pos = target_scroll;
                    self.lyric_scroll_vel = 0.0;
                    self.lyric_returning = false;
                } else {
                    any_moved = true;
                }
            }
        } else {
            if self.active_lyric_idx.is_some() {
                self.lyric_scroll_vel = 0.0;
                self.lyric_returning = false;
                self.active_lyric_idx = None;
            }
            self.previous_lyric = None;
            self.lyric_scroll_pos = -1.0;
        }
        if self.tab_pill_init {
            if let Some((px, pw)) = self.tab_pill_target {
                any_moved |= self.tab_pill.step(px, px + pw, dt, 0.25);
            }
        }
        let section_slot = self.settings_section.slot();
        any_moved |= self.settings_section_pill.step(
            section_slot,
            section_slot + 1.0,
            dt,
            SETTINGS_SELECTION_EPSILON,
        );
        for choice in SettingsChoice::ALL {
            let target = choice.target(&self.config, self.feedback_kind);
            let visible = self.settings_choice_visible(choice);
            let pill = &mut self.settings_choice_pills[choice as usize];
            if visible && pill.is_moving(target, target + 1.0, SETTINGS_SELECTION_EPSILON) {
                any_moved |= pill.step(target, target + 1.0, dt, SETTINGS_SELECTION_EPSILON);
            } else {
                pill.set(target, target + 1.0);
            }
        }
        let monitor_slot = self.preferred_monitor_slot();
        if self.settings_open
            && self.settings_section == SettingsSection::Behavior
            && self.monitor_pill.is_moving(
                monitor_slot,
                monitor_slot + 1.0,
                SETTINGS_SELECTION_EPSILON,
            )
        {
            any_moved |= self.monitor_pill.step(
                monitor_slot,
                monitor_slot + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
        } else {
            self.monitor_pill.set(monitor_slot, monitor_slot + 1.0);
        }
        let k_toggle = 1.0 - (-16.0 * dt).exp();
        for (&k, v) in self.toggle_anim.iter_mut() {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            let diff = target - *v;
            if diff.abs() <= 0.004 {
                *v = target;
            } else {
                *v += diff * k_toggle;
                any_moved = true;
            }
        }
        for (&k, pill) in self.toggle_knob_anim.iter_mut() {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            if pill.is_moving(target, target, 0.002) {
                any_moved |= pill.step(target, target, dt, 0.002);
            } else {
                pill.set(target, target);
            }
        }
        let target_frost = self.config.glass_frost.clamp(0.0, 1.0);
        let frost_diff = target_frost - self.frost_anim;
        if frost_diff.abs() <= 0.002 {
            self.frost_anim = target_frost;
        } else {
            self.frost_anim += frost_diff * (1.0 - (-18.0 * dt).exp());
            any_moved = true;
        }
        let vol_dragging = self.active_drag == Some(ActiveDrag::Volume);
        let bri_dragging = self.active_drag == Some(ActiveDrag::Brightness);
        let mic_dragging = self.active_drag == Some(ActiveDrag::MicVolume);
        let oled_t = self.appearance_oled_anim;
        let vol_target = if self.live.audio.muted {
            0.0
        } else {
            self.live.audio.volume.clamp(0.0, 1.0)
        };
        let bri_target = self
            .live
            .controls
            .brightness
            .map(|b| b as f32 / 100.0)
            .unwrap_or(0.0);
        let mic_target = if !self.live.audio.mic_available || self.live.audio.mic_muted {
            0.0
        } else {
            self.live.audio.mic_volume.clamp(0.0, 1.0)
        };
        any_moved |= self.volume_fluid.step(vol_target, dt, vol_dragging, oled_t);
        any_moved |= self.brightness_fluid.step(bri_target, dt, bri_dragging, oled_t);
        any_moved |= self.mic_volume_fluid.step(mic_target, dt, mic_dragging, oled_t);
        self.volume_anim = self.volume_fluid.level.value.clamp(0.0, 1.0);
        self.brightness_anim = self.brightness_fluid.level.value.clamp(0.0, 1.0);
        self.mic_volume_anim = self.mic_volume_fluid.level.value.clamp(0.0, 1.0);
        // Smooth damped spring for music progress bar click-to-seek (1:1 when actively dragging).
        let dur = self.live.media.duration_secs;
        if dur <= 0.5 {
            self.media_seek_anim_init = false;
        } else {
            let seek_target = (self.current_playback_pos() / dur).clamp(0.0, 1.0) as f32;
            if !self.media_seek_anim_init {
                self.media_seek_anim.set(seek_target);
                self.media_seek_anim_init = true;
            } else if self.active_drag == Some(ActiveDrag::MediaSeek)
                && self.media_seek_has_dragged
            {
                self.media_seek_anim.set(seek_target);
            } else if (seek_target - self.media_seek_anim.value).abs() <= 0.015
                && self.media_seek_anim.velocity.abs() <= 0.05
            {
                // Track normal playback 1:1 without unnecessary spring lag.
                self.media_seek_anim.set(seek_target);
            } else {
                any_moved |= self
                    .media_seek_anim
                    .step(seek_target, dt, 280.0, 30.0, 0.0008);
            }
        }
        let sort_target = if self.stats_sort == StatsSort::Cpu {
            0.0
        } else {
            1.0
        };
        let clip_visible =
            self.expanded && !self.settings_open && self.active_tab == TabId::Clipboard;
        let clip_target = ClipboardFilter::ALL
            .iter()
            .position(|&f| f == self.clip_filter)
            .unwrap_or(0) as f32;
        if clip_visible {
            any_moved |= self.clip_filter_pill.step(
                clip_target,
                clip_target + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
        } else {
            self.clip_filter_pill.set(clip_target, clip_target + 1.0);
        }
        let details_target = if self.agent_timeline { 1.0 } else { 0.0 };
        let today_live_target = if self.today_activity_view { 1.0 } else { 0.0 };
        let details_open_target = if self.selected_agent_activity.is_some() { 1.0 } else { 0.0 };
        if self.expanded && !self.settings_open && self.active_tab == TabId::Today {
            any_moved |= self.today_live_subview_spring.step(today_live_target, dt, 260.0, 28.0, 0.004);
            any_moved |= self.agent_details_spring.step(details_open_target, dt, 270.0, 28.0, 0.004);
            any_moved |= self.agent_page_slide.step(0.0, dt, 260.0, 27.0, 0.005);
            let tip_target = if self.agent_limit_tip_active { 1.0 } else { 0.0 };
            any_moved |= self.agent_limit_tip_spring.step(tip_target, dt, 320.0, 24.0, 0.005);
            if !self.agent_limit_tip_active && self.agent_limit_tip_spring.value <= 0.01 {
                self.agent_limit_tip_cache = None;
            }
            for s in self.live_card_enter_spring.values_mut() {
                any_moved |= s.step(1.0, dt, 250.0, 25.0, 0.005);
            }
            for (id, &tgt) in self.live_card_y_targets.iter() {
                let s = self.live_card_y_spring.entry(id.clone()).or_insert_with(|| Spring::new(tgt));
                any_moved |= s.step(tgt, dt, 260.0, 27.0, 0.25);
            }
            let k_recent = 1.0 - (-9.5 * dt).exp();
            for v in self.live_recent_alpha.values_mut() {
                if *v < 0.995 {
                    *v += (1.0 - *v) * k_recent;
                    if *v >= 0.995 { *v = 1.0; } else { any_moved = true; }
                }
            }
            let k_gauge_agent = 1.0 - (-10.0 * dt).exp();
            for (k, &tgt) in self.agent_gauge_targets.iter() {
                let entry = self.agent_gauge_anim.entry(*k).or_insert(tgt);
                let diff = tgt - *entry;
                if diff.abs() <= 0.12 {
                    *entry = tgt;
                } else {
                    *entry += diff * k_gauge_agent;
                    any_moved = true;
                }
            }
        } else {
            self.today_live_subview_spring.set(today_live_target);
            self.agent_details_spring.set(details_open_target);
            self.agent_page_slide.set(0.0);
            self.agent_limit_tip_spring.set(0.0);
            self.agent_limit_tip_active = false;
            self.agent_limit_tip_cache = None;
            for (id, &tgt) in self.live_card_y_targets.iter() {
                self.live_card_y_spring.entry(id.clone()).or_insert_with(|| Spring::new(tgt)).set(tgt);
            }
        }
        if self.expanded
            && self.settings_open
            && self.settings_section == SettingsSection::Integrations
        {
            any_moved |= self.integration_detail_spring.step(1.0, dt, 280.0, 27.0, 0.004);
            any_moved |= self.integration_blob_spring.step(1.0, dt, 340.0, 20.0, 0.004);
        } else {
            self.integration_detail_spring.set(1.0);
            self.integration_blob_spring.set(1.0);
        }
        if self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Today
            && self.today_activity_view
            && self.selected_agent_activity.is_some()
        {
            any_moved |= self.agent_details_pill.step(
                details_target,
                details_target + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
            any_moved |= self.agent_timeline_spring.step(details_target, dt, 260.0, 28.0, 0.004);
            any_moved |= self.agent_timeline_page_slide.step(0.0, dt, 260.0, 27.0, 0.005);
        } else {
            self.agent_details_pill.set(details_target, details_target + 1.0);
            self.agent_timeline_spring.set(details_target);
            self.agent_timeline_page_slide.set(0.0);
        }
        if self.expanded && !self.settings_open && self.active_tab == TabId::Stats {
            any_moved |= self
                .stats_sort_pill
                .step(sort_target, sort_target + 1.0, dt, SETTINGS_SELECTION_EPSILON);
            let k_gauge = 1.0 - (-8.0 * dt).exp();
            for (anim, target) in [
                (&mut self.cpu_anim, self.live.stats.cpu_pct.clamp(0.0, 100.0)),
                (
                    &mut self.gpu_anim,
                    self.live.stats.gpu_pct.unwrap_or(0.0).clamp(0.0, 100.0),
                ),
                (&mut self.ram_anim, self.live.stats.ram_pct.clamp(0.0, 100.0)),
            ] {
                let diff = target - *anim;
                if diff.abs() <= 0.15 {
                    *anim = target;
                } else {
                    *anim += diff * k_gauge;
                    any_moved = true;
                }
            }
        } else {
            self.stats_sort_pill.set(sort_target, sort_target + 1.0);
        }

        if !self.spring_tab.is_moving(1.0, 0.004) {
            self.previous_view = None;
        }

        self.anim_w = self.spring_w.value.max(24.0);
        self.anim_h = self.spring_h.value.max(8.0);
        self.hide_progress = self.spring_hide.value.clamp(0.0, 1.0);
        let was_open = self.expand_progress > 0.0;
        self.expand_progress = self.spring_expand.value.clamp(0.0, 1.0);
        if was_open && !self.expanded && self.expand_progress == 0.0 {
            self.finish_collapse();
        }

        // Smooth momentum scrolling
        let k_scroll = 1.0 - (-22.0 * dt).exp();
        let scroll_step = |anim: &mut f32, target: f32| -> bool {
            let prev = *anim;
            *anim += (target - *anim) * k_scroll;
            if (*anim - target).abs() <= 0.25 {
                *anim = target;
            }
            (*anim - prev).abs() > 0.01
        };
        any_moved |= scroll_step(&mut self.picker_scroll_anim, self.picker_scroll_target);
        any_moved |= scroll_step(&mut self.audio_out_scroll_anim, self.audio_out_scroll_target);
        any_moved |= scroll_step(&mut self.audio_in_scroll_anim, self.audio_in_scroll_target);

        // Animate Audio & Devices sliding active highlights and per-device tint/checkmarks.
        if self.controls_view == ControlsSubView::AudioPicker || self.audio_picker_is_animating() {
            if let Some(out_idx) = self.live.audio.outputs.iter().position(|d| d.is_default) {
                let ts = out_idx as f32;
                let te = ts + 1.0;
                if !self.audio_out_pill_init {
                    self.audio_out_pill.set(ts, te);
                    self.audio_out_pill_init = true;
                } else {
                    any_moved |= self.audio_out_pill.step(ts, te, dt, 0.002);
                }
            }
            if let Some(in_idx) = self.live.audio.inputs.iter().position(|d| d.is_default) {
                let ts = in_idx as f32;
                let te = ts + 1.0;
                if !self.audio_in_pill_init {
                    self.audio_in_pill.set(ts, te);
                    self.audio_in_pill_init = true;
                } else {
                    any_moved |= self.audio_in_pill.step(ts, te, dt, 0.002);
                }
            }
            let k_dev = 1.0 - (-18.0 * dt).exp();
            for dev in self
                .live
                .audio
                .outputs
                .iter()
                .chain(self.live.audio.inputs.iter())
            {
                let target = if dev.is_default { 1.0 } else { 0.0 };
                let entry = self
                    .audio_device_active_t
                    .entry(dev.id.clone())
                    .or_insert(target);
                if (*entry - target).abs() > 0.002 {
                    *entry += (target - *entry) * k_dev;
                    if (*entry - target).abs() <= 0.002 {
                        *entry = target;
                    }
                    any_moved = true;
                }
            }
            if self.audio_device_active_t.len()
                > self.live.audio.outputs.len() + self.live.audio.inputs.len()
            {
                self.audio_device_active_t.retain(|id, _| {
                    self.live.audio.outputs.iter().any(|d| &d.id == id)
                        || self.live.audio.inputs.iter().any(|d| &d.id == id)
                });
            }
        }
        any_moved |= scroll_step(&mut self.clip_scroll_anim, self.clip_scroll_target);
        any_moved |= scroll_step(&mut self.feedback_scroll_anim, self.feedback_scroll_target);
        any_moved |= scroll_step(&mut self.behavior_scroll_anim, self.behavior_scroll_target);
        any_moved |= scroll_step(&mut self.todo_scroll_anim, self.todo_scroll_target);
        any_moved |= scroll_step(&mut self.apps_scroll_anim, self.apps_scroll_target);
        any_moved |= scroll_step(&mut self.shelf_scroll_anim, self.shelf_scroll_target);

        // Smooth damped spring for the 3D wallpaper wheel (in slot units)
        if let Some(snap_at) = self.wp_snap_at {
            if Instant::now() >= snap_at {
                self.wp_snap_at = None;
                self.snap_wallpaper_target();
                any_moved = true;
            }
        }
        let wp_disp = self.wp_scroll_anim - self.wp_scroll_target;
        if wp_disp.abs() > 0.001 || self.wp_scroll_vel.abs() > 0.002 {
            // Substep for rock-solid stability across varying frame intervals
            let stiffness = 175.0_f32;
            let damping = 26.5_f32;
            let sub_steps = 2;
            let sdt = dt / sub_steps as f32;
            for _ in 0..sub_steps {
                let d = self.wp_scroll_anim - self.wp_scroll_target;
                let accel = -stiffness * d - damping * self.wp_scroll_vel;
                self.wp_scroll_vel += accel * sdt;
                self.wp_scroll_anim += self.wp_scroll_vel * sdt;
            }
            if (self.wp_scroll_anim - self.wp_scroll_target).abs() <= 0.001
                && self.wp_scroll_vel.abs() <= 0.004
            {
                self.wp_scroll_anim = self.wp_scroll_target;
                self.wp_scroll_vel = 0.0;
                self.normalize_wallpaper_scroll();
            }
            any_moved = true;
        }

        // Dynamic behind-card glow: fades out fast when moving, blooms in slowly when settled.
        if self.expanded && !self.settings_open && self.active_tab == TabId::Wallpaper {
            let glow_target = self.wp_glow_target();
            let glow_diff = glow_target - self.wp_glow_t;
            if glow_diff.abs() > 0.004 {
                let rate = if glow_target > self.wp_glow_t { 2.8 } else { 16.0 };
                let k_glow = 1.0 - (-rate * dt).exp();
                self.wp_glow_t += glow_diff * k_glow;
                if (glow_target - self.wp_glow_t).abs() <= 0.004 {
                    self.wp_glow_t = glow_target;
                }
                any_moved = true;
            }

            // Smooth fade-in / fade-out for the Add Wallpaper dropzone page.
            let add_target = if self.wp_add_mode { 1.0 } else { 0.0 };
            let add_diff = add_target - self.wp_add_anim;
            if add_diff.abs() > 0.004 {
                let rate = if add_target > self.wp_add_anim { 12.0 } else { 14.0 };
                self.wp_add_anim += add_diff * (1.0 - (-rate * dt).exp());
                if (add_target - self.wp_add_anim).abs() <= 0.004 {
                    self.wp_add_anim = add_target;
                }
                any_moved = true;
            }

            // Staggered center-out checkmark reveal timeline for Select-to-delete mode.
            let del_target = if self.wp_delete_mode { 1.0 } else { 0.0 };
            if (self.wp_del_mode_anim - del_target).abs() > 0.004 {
                let step = if del_target > self.wp_del_mode_anim {
                    dt / 0.42
                } else {
                    -(dt / 0.16)
                };
                self.wp_del_mode_anim = (self.wp_del_mode_anim + step).clamp(0.0, 1.0);
                any_moved = true;
            }

            // Clockwise border trace animation for cards selected to delete.
            if self.wp_delete_mode {
                for &id in &self.wp_selected_for_delete {
                    self.wp_del_border_anim.entry(id).or_insert(0.0);
                }
            }
            let mut border_done = Vec::new();
            for (&id, val) in self.wp_del_border_anim.iter_mut() {
                let target = if self.wp_delete_mode && self.wp_selected_for_delete.contains(&id) {
                    1.0
                } else {
                    0.0
                };
                if (*val - target).abs() > 0.004 {
                    let step = if target > *val {
                        dt / 0.44
                    } else {
                        -(dt / 0.22)
                    };
                    *val = (*val + step).clamp(0.0, 1.0);
                    any_moved = true;
                }
                if target == 0.0 && *val <= 0.004 {
                    border_done.push(id);
                }
            }
            for id in border_done {
                self.wp_del_border_anim.remove(&id);
            }
        } else {
            if self.wp_glow_t > 0.0 {
                self.wp_glow_t = 0.0;
            }
            self.wp_add_anim = if self.wp_add_mode { 1.0 } else { 0.0 };
            self.wp_del_mode_anim = if self.wp_delete_mode { 1.0 } else { 0.0 };
            self.wp_del_border_anim.clear();
        }

        // Smooth per-control hover glow
        let active_hover_key = self.hover_action.map(action_key);
        if let Some(hk) = active_hover_key {
            self.hover_anim.entry(hk).or_insert(0.0);
        }
        let mut to_remove = Vec::new();
        for (&k, v) in self.hover_anim.iter_mut() {
            let target = if active_hover_key == Some(k) { 1.0 } else { 0.0 };
            let rate = if target > *v { 18.0 } else { 11.0 };
            let prev = *v;
            *v += (target - *v) * (1.0 - (-rate * dt).exp());
            if (*v - target).abs() <= 0.005 {
                *v = target;
            }
            if (*v - prev).abs() > 0.001 {
                any_moved = true;
            }
            if *v <= 0.005 && target == 0.0 {
                to_remove.push(k);
            }
        }
        for k in to_remove {
            self.hover_anim.remove(&k);
        }

        // Tactile click press decay
        if let Some((k, mut p)) = self.press_anim {
            p -= dt * 7.5;
            if p <= 0.0 {
                self.press_anim = None;
            } else {
                self.press_anim = Some((k, p));
            }
            any_moved = true;
        }

        if let Some((_, t)) = self.clip_copied_flash {
            if t.elapsed().as_secs_f32() > 1.25 {
                self.clip_copied_flash = None;
                self.dirty = true;
            } else {
                any_moved = true;
            }
        }
        if let Some(t) = self.focus_finished_flash {
            if t.elapsed().as_secs_f32() > 4.0 {
                self.focus_finished_flash = None;
                self.dirty = true;
            } else {
                any_moved = true;
            }
        }

        let _ = self.step_focus_timer();

        // Match the views that consume the spectrum, including a closing pill.
        let media_visible = (self.expand_progress < 1.0 && (target_media > 0.0 || self.spring_media.value > 0.01))
            || (self.expand_progress > 0.0
                && !self.settings_open
                && matches!(self.active_tab, TabId::Controls | TabId::Lyrics));
        if self.live.media.playing && media_visible {
            self.wave_phase = (self.wave_phase + dt * 5.6) % std::f32::consts::TAU;
            let spec = self.spectrum.snapshot();
            if spec.active {
                let k_kick_up = 1.0 - (-48.0 * dt).exp();
                let k_kick_dn = 1.0 - (-14.0 * dt).exp();
                let k_k = if spec.kick > self.beat_kick {
                    k_kick_up
                } else {
                    k_kick_dn
                };
                self.beat_kick += (spec.kick - self.beat_kick) * k_k;

                let k_up = 1.0 - (-42.0 * dt).exp();
                let k_dn = 1.0 - (-15.0 * dt).exp();
                for i in 0..5 {
                    let punch = if i <= 1 {
                        spec.kick * 0.24
                    } else {
                        spec.kick * 0.06
                    };
                    let target = (0.10 + spec.bands[i] * 0.85 + punch).clamp(0.10, 1.0);
                    let k = if target > self.wave_bars[i] { k_up } else { k_dn };
                    self.wave_bars[i] += (target - self.wave_bars[i]) * k;
                }
            } else {
                let peak = self.live.audio.peak;
                self.beat_kick += (0.0 - self.beat_kick) * (1.0 - (-12.0 * dt).exp());
                let k_bar = 1.0 - (-18.0 * dt).exp();
                for i in 0..5 {
                    let offset = i as f32 * 1.15;
                    let center_bias = 1.0 - ((i as f32 - 2.0).abs() * 0.18);
                    let wave = (self.wave_phase + offset).sin() * 0.5 + 0.5;
                    let sub = (self.wave_phase * 2.0 - offset * 0.8).cos() * 0.5 + 0.5;
                    let target = (0.20
                        + (wave * 0.48 + sub * 0.30) * (0.42 + peak * 0.75) * center_bias)
                        .clamp(0.14, 1.0);
                    self.wave_bars[i] += (target - self.wave_bars[i]) * k_bar;
                }
            }
            let bass = (self.wave_bars[0] * 0.55 + self.wave_bars[1] * 0.45).clamp(0.0, 1.0);
            let pulse_target = (bass * 0.48 + self.beat_kick * 0.52).clamp(0.0, 1.0);
            let k_lp = if pulse_target > self.liquid_pulse {
                1.0 - (-14.0 * dt).exp()
            } else {
                1.0 - (-4.8 * dt).exp()
            };
            self.liquid_pulse += (pulse_target - self.liquid_pulse) * k_lp;
            // Calm drift with no bass (0.24 rad/s), surging smoothly on beats/drops (up to 1.04 rad/s).
            let drift_speed = 0.24 + self.liquid_pulse.clamp(0.0, 1.0) * 0.80;
            self.liquid_phase = (self.liquid_phase + dt * drift_speed) % std::f32::consts::TAU;
            any_moved = true;
        } else {
            self.beat_kick += (0.0 - self.beat_kick) * (1.0 - (-12.0 * dt).exp());
            self.liquid_pulse += (0.0 - self.liquid_pulse) * (1.0 - (-3.5 * dt).exp());
            let k_bar = 1.0 - (-12.0 * dt).exp();
            for b in &mut self.wave_bars {
                let prev = *b;
                *b += (0.16 - *b) * k_bar;
                if (*b - prev).abs() > 0.002 {
                    any_moved = true;
                }
            }
        }

        if self.shelf_drag_hover
            || self.focus_finished_flash.is_some()
            || self.is_picker_scanning_visible()
            || (self.focus_running && self.expanded && !self.settings_open && self.active_tab == TabId::Today)
        {
            self.pulse_phase = (self.pulse_phase + dt * 4.5) % std::f32::consts::TAU;
            any_moved = true;
        }

        // Smooth accent color transition between selected accent & playing thumbnail average color
        let target_acc = self.target_accent_rgb();
        let target_arr = [target_acc.r as f32, target_acc.g as f32, target_acc.b as f32];
        let k_acc = 1.0 - (-8.0 * dt).exp();
        for i in 0..3 {
            let diff = target_arr[i] - self.accent_rgb[i];
            if diff.abs() > 0.35 {
                self.accent_rgb[i] += diff * k_acc;
                any_moved = true;
            } else {
                self.accent_rgb[i] = target_arr[i];
            }
        }

        any_moved || self.dirty
    }

    pub fn update_hover(&mut self, pos: Option<(f32, f32)>) -> bool {
        let pointer_moved = self.mouse_pos != pos;
        self.mouse_pos = pos;
        let next = pos.and_then(|(x, y)| {
            self.hit_regions
                .iter()
                .rev()
                .find(|r| r.rect.contains(x, y))
                .map(|r| r.action)
        });
        if next != self.hover_action {
            self.hover_action = next;
            if let Some(action) = next {
                self.hover_anim.entry(action_key(action)).or_insert(0.0);
            }
            self.dirty = true;
            true
        } else if pointer_moved && self.expanded && !self.settings_open && self.active_tab == TabId::Today
            && self.today_activity_view && matches!(next, Some(HitAction::FocusAgentSource(_))) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn slider_ratio(rect: Option<RectF>, dip_x: f32) -> Option<f32> {
        rect.map(|r| ((dip_x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0))
    }

    pub fn vertical_slider_ratio(rect: Option<RectF>, dip_y: f32) -> Option<f32> {
        rect.map(|r| (1.0 - (dip_y - r.y) / r.h.max(1.0)).clamp(0.0, 1.0))
    }
}

/// Default per-player lyric offset: Apple Music for Windows reports SMTC `Position` ~2.0s behind
/// audible playback on most tracks; other sources track SMTC directly (`0.0`).
pub fn default_lyric_offset_for_app(app_id: &str) -> f64 {
    if app_id.eq_ignore_ascii_case("Apple Music")
        || app_id.to_ascii_lowercase().contains("applemusic")
    {
        2.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::{default_lyric_offset_for_app, AppState, CompactPage, TabId};
    use crate::config::AppConfig;
    use crate::sys::lyrics::{LyricLine, TrackLyrics};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn release_notice_is_once_per_updated_profile_and_only_on_expansion() {
        use super::{PanelView, RELEASE_NOTICE_VERSION};

        let config: AppConfig = serde_json::from_str("{}").unwrap();
        let mut state = AppState::new(config);
        assert!(!state.initialize_release_notice(true, RELEASE_NOTICE_VERSION));
        assert!(state.release_notice_pending);
        assert!(!state.expanded);
        assert!(!state.release_notice_active);

        state.begin_expansion(false);
        assert!(matches!(state.panel_view(), PanelView::ReleaseNotice));
        assert!(!state.release_notice_pending);
        assert_eq!(state.config.last_release_notice.as_deref(), Some(RELEASE_NOTICE_VERSION));

        let persisted = serde_json::to_string(&state.config).unwrap();
        state.dismiss_release_notice(false);
        assert!(matches!(state.panel_view(), PanelView::Tab(TabId::Controls)));
        state.begin_collapse();
        state.begin_expansion(false);
        assert!(!state.release_notice_active);

        let mut restarted = AppState::new(serde_json::from_str(&persisted).unwrap());
        assert!(!restarted.initialize_release_notice(true, RELEASE_NOTICE_VERSION));
        restarted.begin_expansion(false);
        assert!(!restarted.release_notice_active);
    }

    #[test]
    fn release_notice_can_open_feedback_and_does_not_interrupt_new_installs() {
        use super::{PanelView, SettingsSection, RELEASE_NOTICE_VERSION};

        let mut fresh = AppState::new(AppConfig::default());
        assert!(fresh.initialize_release_notice(false, RELEASE_NOTICE_VERSION));
        fresh.begin_expansion(false);
        assert!(!fresh.release_notice_active);
        assert_eq!(fresh.config.last_release_notice.as_deref(), Some(RELEASE_NOTICE_VERSION));

        let mut future = AppState::new(AppConfig::default());
        assert!(!future.initialize_release_notice(true, "0.3.4"));
        assert!(!future.release_notice_pending);

        let mut updated = AppState::new(AppConfig::default());
        updated.initialize_release_notice(true, RELEASE_NOTICE_VERSION);
        updated.begin_expansion(true);
        assert!(!updated.release_notice_active);
        assert!(updated.release_notice_pending);
        updated.begin_collapse();
        updated.begin_expansion(false);
        updated.dismiss_release_notice(true);
        assert!(matches!(updated.previous_view, Some(PanelView::ReleaseNotice)));
        assert!(matches!(updated.panel_view(), PanelView::Settings(SettingsSection::Feedback)));
    }

    fn with_captions() -> AppState {
        let mut state = AppState::new(AppConfig {
            lyrics_layout: crate::config::LyricsLayout::Split,
            ..Default::default()
        });
        state.live.media.active = true;
        state.live.media.art_key = "preview".into();
        state.live.lyrics.track_key = state.live.media.art_key.clone();
        state.live.lyrics.lines = Arc::new((0..16).map(|i| LyricLine {
            time_secs: i as f64,
            text: format!("Caption {i}"),
        }).collect());
        state.lyrics_mode = true;
        let (w, h) = state.compact_target_size();
        state.spring_w.set(w);
        state.spring_h.set(h);
        state.anim_w = w;
        state.anim_h = h;
        state
    }

    fn advance(state: &mut AppState, hz: u32) {
        state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / hz as f32);
        state.step_animations();
    }

    #[test]
    fn split_open_and_reversal_share_shell_progress() {
        for hz in [60, 120, 144] {
            let mut state = with_captions();
            let (w, h) = state.compact_target_size();
            state.begin_expansion(false);
            assert_eq!(state.active_tab, TabId::Lyrics);
            for _ in 0..hz / 10 {
                advance(&mut state, hz);
                let t = state.expand_progress;
                assert!(t > 0.0 && t < 1.0);
                assert!((state.anim_w - (w + (840.0 - w) * t)).abs() < 0.5);
                assert!((state.anim_h - (h + (496.0 - h) * t)).abs() < 0.5);
            }
            let midway = state.expand_progress;
            state.begin_collapse();
            assert_eq!(state.expand_progress, midway);
            for _ in 0..hz / 12 { advance(&mut state, hz); }
            assert!(state.expand_progress > 0.0 && state.expand_progress < midway);
            state.begin_expansion(false);
            for _ in 0..hz { advance(&mut state, hz); }
            assert_eq!(state.expand_progress, 1.0);
            assert_eq!((state.anim_w, state.anim_h), (840.0, 496.0));
        }
    }

    #[test]
    fn compact_width_tracks_each_line_immediately_even_when_hovered() {
        let mut state = with_captions();
        for (measured, width) in [(500.0, 640.0), (412.0, 604.0), (40.0, 360.0), (300.0, 492.0)] {
            state.fit_lyric_width(measured);
            assert_eq!(state.compact_target_size().0, width);
        }
        state.hover_action = Some(super::HitAction::MediaNext);
        state.fit_lyric_width(180.0);
        assert_eq!(state.lyric_display_width, 180.0);
    }

    #[test]
    fn compact_focus_pages_default_to_media_and_reset_when_either_page_goes_away() {
        let mut state = AppState::new(AppConfig::default());
        assert_eq!(state.compact_page(), CompactPage::Idle);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        let timer_size = state.compact_target_size();
        assert!(!state.has_compact_pages());
        assert!(!state.select_compact_page(CompactPage::Media));

        state.live.media.active = true;
        assert!(state.has_compact_pages());
        assert_eq!(state.compact_page(), CompactPage::Media, "a paused session keeps its media page");
        let paired_size = state.compact_target_size();
        assert!(state.select_compact_page(CompactPage::Focus));
        assert_eq!(state.compact_page(), CompactPage::Focus);
        assert_eq!(state.compact_target_size(), timer_size);
        assert!(timer_size.0 < paired_size.0);
        assert!(state.select_compact_page(CompactPage::Media));
        assert_eq!(state.compact_target_size(), paired_size);
        assert!(state.select_compact_page(CompactPage::Focus));

        state.live.media.playing = true;
        state.live.media.art_key = "next song".into();
        state.sync_compact_pages();
        state.live.media.playing = false;
        state.sync_compact_pages();
        assert_eq!(state.compact_page(), CompactPage::Focus);

        state.live.media.active = false;
        state.sync_compact_pages();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        assert!(!state.has_compact_pages());
        assert_eq!(state.compact_target_size(), timer_size);

        state.live.media.active = true;
        assert_eq!(state.compact_page(), CompactPage::Media);
        assert!(state.select_compact_page(CompactPage::Focus));
        state.focus_phase_remaining_secs = 0.0;
        assert!(state.step_focus_timer());
        assert!(!state.has_compact_pages());
        assert_eq!(state.compact_page(), CompactPage::Media);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Media);
    }

    #[test]
    fn paused_focus_timer_stays_in_compact_notch_until_reset() {
        let mut state = AppState::new(AppConfig::default());
        assert_eq!(state.compact_page(), CompactPage::Idle);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        // Pausing keeps the timer visible on the compact notch.
        state.toggle_focus_timer();
        assert!(!state.focus_running);
        assert!(state.focus_has_started);
        assert_eq!(state.compact_page(), CompactPage::Focus);
        // Only resetting (or finishing) removes it.
        state.reset_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Idle);
    }

    #[test]
    fn compact_timer_stays_narrow_and_returning_to_lyrics_uses_the_current_line_width() {
        let mut state = with_captions();
        state.toggle_focus_timer();
        state.fit_lyric_width(448.0);
        assert_eq!(state.compact_target_size().0, 640.0 + super::metrics::COMPACT_PAGE_INDICATOR_WIDTH);

        assert!(state.select_compact_page(CompactPage::Focus));
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
        state.fit_lyric_width(200.0);
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.anim_w, super::metrics::COMPACT_TIMER_WIDTH);

        assert!(state.select_compact_page(CompactPage::Media));
        let paired_media_width = 392.0 + super::metrics::COMPACT_PAGE_INDICATOR_WIDTH;
        assert_eq!(state.compact_target_size().0, paired_media_width);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.anim_w, paired_media_width);
    }

    #[test]
    fn adjustment_feedback_reveals_hidden_notch_and_restores_selected_page() {
        use crate::config::VisibilityMode;
        use crate::sys::adjustment::AdjustmentKind;
        let mut state = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, ..Default::default() });
        state.toggle_focus_timer();
        state.live.media.active = true;
        assert!(state.select_compact_page(CompactPage::Focus));
        assert!(state.should_hide());
        state.show_adjustment(AdjustmentKind::Brightness, Some(65));
        assert!(!state.should_hide());
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_ADJUSTMENT_WIDTH);
        assert_eq!(state.compact_page(), CompactPage::Focus);
        state.expanded = true;
        state.active_tab = TabId::Controls;
        assert!(!state.adjustment_overlay_visible());
        state.active_tab = TabId::Today;
        assert!(state.adjustment_overlay_visible());
        state.expanded = false;
        state.adjustment_feedback.as_mut().unwrap().until = Instant::now() - Duration::from_millis(1);
        assert!(state.refresh_adjustment());
        assert!(state.should_hide());
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
    }

    #[test]
    fn line_changes_preserve_outgoing_text_and_seeks_skip_distant_lines() {
        let mut state = with_captions();
        state.media_pos_anchor = 2.2;
        advance(&mut state, 60);
        state.lyric_scroll_pos = 2.0;
        state.media_pos_anchor = 3.2;
        advance(&mut state, 60);
        assert_eq!(state.previous_lyric, Some(2));
        assert_eq!(state.displayed_lyric(), "Caption 3");
        assert!(state.lyric_scroll_pos > 2.0 && state.lyric_scroll_pos < 3.0);
        state.media_pos_anchor = 13.2;
        advance(&mut state, 60);
        assert_eq!(state.lyric_scroll_pos, 13.0);
        state.live.media.art_key = "other".into();
        advance(&mut state, 60);
        assert_eq!(state.previous_lyric, None);
        assert_eq!(state.lyric_scroll_pos, -1.0);
    }

    #[test]
    fn settings_remain_visible_until_collapse_finishes() {
        use super::{PanelView, SettingsSection};

        let mut state = with_captions();
        state.begin_expansion(false);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        state.begin_expansion(true);
        assert_eq!(state.previous_size, (840.0, 496.0));
        state.select_settings_section(SettingsSection::Privacy);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        state.begin_collapse();
        advance(&mut state, 60);
        assert!(matches!(
            state.panel_view(),
            PanelView::Settings(SettingsSection::Privacy)
        ));
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert!(!state.settings_open);
        assert!(state.previous_view.is_none());
        state.begin_expansion(true);
        assert!(matches!(
            state.panel_view(),
            PanelView::Settings(SettingsSection::Appearance)
        ));
    }

    #[test]
    fn switching_settings_sections_clears_old_hit_targets_and_text_focus() {
        use super::{HitAction, HitRegion, RectF, SettingsSection};

        let mut state = AppState::new(AppConfig::default());
        state.begin_expansion(true);
        state.hex_input_active = true;
        state.hex_error = true;
        let track = RectF::new(50.0, 20.0, 200.0, 6.0);
        state.frost_slider_rect = Some(track);
        state.hit_regions.push(HitRegion {
            rect: track,
            action: HitAction::FrostSlider,
        });
        state.update_hover(Some((60.0, 23.0)));

        state.select_settings_section(SettingsSection::Privacy);
        assert!(!state.hex_input_active && !state.hex_error);
        assert!(state.frost_slider_rect.is_none());
        assert!(state.hit_regions.is_empty());
        assert!(state.hover_action.is_none());

        state.city_input_active = true;
        state.select_settings_section(SettingsSection::Updates);
        assert!(!state.city_input_active);
    }

    #[test]
    fn stretchy_pill_leads_with_the_moving_edge_and_settles() {
        let mut pill = super::StretchyPill::new(0.0, 1.0);
        let dt = 1.0 / 60.0;
        // Move right: end (leading edge) travels faster than start (trailing edge), stretching width > 1.0.
        for _ in 0..4 {
            pill.step(2.0, 3.0, dt, 0.001);
        }
        let (s, e) = pill.span();
        assert!(e - s > 1.05, "expected forward stretch, got width {}", e - s);
        for _ in 0..80 {
            pill.step(2.0, 3.0, dt, 0.001);
        }
        assert_eq!(pill.span(), (2.0, 3.0));

        // Move left: start (leading edge) now outpaces end, stretching width > 1.0 again.
        for _ in 0..4 {
            pill.step(0.0, 1.0, dt, 0.001);
        }
        let (s2, e2) = pill.span();
        assert!(e2 - s2 > 1.05, "expected backward stretch, got width {}", e2 - s2);
    }

    #[test]
    fn settings_highlights_glide_and_follow_the_latest_selection() {
        use super::{AppearanceMode, Posture, SettingsChoice, SettingsSection, VisibilityMode};

        let mut state = AppState::new(AppConfig {
            posture: Posture::FloatingPill,
            appearance_mode: AppearanceMode::OledBlack,
            visibility_mode: VisibilityMode::AlwaysVisible,
            ..AppConfig::default()
        });
        state.begin_expansion(true);
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Theme), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 1.0);

        state.config.posture = Posture::Notch;
        state.config.appearance_mode = AppearanceMode::LiquidGlass;
        state.config.visibility_mode = VisibilityMode::SmartFullscreenHide;
        advance(&mut state, 60);
        let posture = state.settings_choice_position(SettingsChoice::Posture);
        let theme = state.settings_choice_position(SettingsChoice::Theme);
        assert!(posture > 0.0 && posture < 1.0);
        assert!(theme > 0.0 && theme < 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 0.0);
        state.config.posture = Posture::FloatingPill;
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), posture);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Theme), 0.0);

        state.select_settings_section(SettingsSection::Behavior);
        state.config.visibility_mode = VisibilityMode::AutoHideTopHover;
        assert!(state.is_animating());
        advance(&mut state, 60);
        let visibility = state.settings_choice_position(SettingsChoice::Visibility);
        assert!(visibility > 0.0 && visibility < 2.0);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 2.0);
        assert!(!state.is_animating());
    }

    #[test]
    fn resolves_per_app_lyric_defaults() {
        assert_eq!(default_lyric_offset_for_app("Apple Music"), 2.0);
        assert_eq!(default_lyric_offset_for_app("Opera"), 0.0);
        assert_eq!(default_lyric_offset_for_app("Chrome"), 0.0);
        assert_eq!(default_lyric_offset_for_app("YouTube Music"), 0.0);
        assert_eq!(default_lyric_offset_for_app("Spotify"), 0.0);
    }

    #[test]
    fn sync_media_clock_slews_small_drift_and_snaps_large_jumps() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.playing = true;
        st.live.media.art_key = "track-1".into();
        st.live.media.duration_secs = 200.0;
        st.live.media.playback_rate = 1.5;

        // Initial track sync snaps immediately
        st.live.media.position_secs = 10.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("", true);
        assert!((st.current_playback_pos() - 10.0).abs() < 0.05);
        assert_eq!(st.media_playback_rate, 1.5);
        assert_eq!(st.media_clock_slew, 0.0);

        // Small discrepancy (0.20s <= 0.35s) activates smooth slew without sudden jump
        st.live.media.position_secs = st.current_playback_pos() + 0.20;
        st.live.media.sampled_at = Some(Instant::now());
        let before = st.current_playback_pos();
        st.sync_media_clock("track-1", true);
        assert!((st.current_playback_pos() - before).abs() < 0.03);
        assert!(st.media_clock_slew < -0.15);

        // Large seek (> 0.35s) snaps immediately and clears slew
        st.live.media.position_secs = 55.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!((st.current_playback_pos() - 55.0).abs() < 0.05);
        assert_eq!(st.media_clock_slew, 0.0);
    }

    #[test]
    fn optimistic_seek_hold_ignores_stale_echo_and_clears_on_confirm() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.playing = true;
        st.live.media.can_seek = true;
        st.live.media.art_key = "track-1".into();
        st.live.media.duration_secs = 200.0;
        st.live.media.playback_rate = 1.0;

        // While dragging, preview ratio overrides displayed position
        st.media_seek_preview_ratio = Some(0.5);
        assert!((st.current_playback_pos() - 100.0).abs() < 0.05);

        // Releasing starts optimistic hold at 100.0s
        st.begin_media_seek(100.0);
        assert!(st.pending_seek.is_some());
        assert!(st.media_seek_preview_ratio.is_none());

        // Stale SMTC echo from before the seek (12.0s) is ignored
        st.live.media.position_secs = 12.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!(st.pending_seek.is_some());
        assert!((st.current_playback_pos() - 100.0).abs() < 0.5);

        // Matching echo (100.4s) clears hold and follows SMTC normally
        st.live.media.position_secs = 100.4;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!(st.pending_seek.is_none());
        assert!((st.current_playback_pos() - 100.4).abs() < 0.5);
    }

    #[test]
    fn lyrics_tab_visibility_tracks_active_media_and_preserves_preference() {
        let mut st = AppState::new(AppConfig::default());
        assert!(!st.lyrics_tab_visible());
        assert!(!st.visible_tabs().contains(&TabId::Lyrics));

        // Media becomes active (even without compact lyrics_mode or synced lyrics):
        // Lyrics tab appears immediately in the expanded tab bar.
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        assert!(st.lyrics_tab_visible());
        let tabs = st.visible_tabs();
        assert_eq!(tabs[0], TabId::Controls);
        assert_eq!(tabs[1], TabId::Lyrics);

        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![
                LyricLine {
                    time_secs: 5.0,
                    text: "Line one".into(),
                },
                LyricLine {
                    time_secs: 10.0,
                    text: "Line two".into(),
                },
            ]),
        };
        assert!(st.lyrics_tab_visible());

        st.media_pos_anchor = 1.0;
        assert_eq!(st.active_lyric_target_pos(), -1.0);

        st.media_pos_anchor = 6.0;
        assert_eq!(st.active_lyric_target_pos(), 0.0);

        st.media_pos_anchor = 11.0;
        assert_eq!(st.active_lyric_target_pos(), 1.0);

        // User turns on compact lyrics mode -> opening expands directly to Lyrics.
        st.lyrics_mode = true;
        st.expanded = true;
        st.active_tab = TabId::Lyrics;

        // Track changes to a song whose lyrics are still loading: stays on Lyrics tab.
        st.live.media.art_key = "track-2".into();
        st.live.lyrics.loading = true;
        assert!(st.is_lyrics_loading());
        assert!(st.lyrics_tab_visible());
        st.step_animations();
        assert_eq!(st.active_tab, TabId::Lyrics);

        // New track finishes loading with no synced lyrics: Lyrics tab remains visible
        // and user's lyrics_mode preference stays true for the next song with lyrics.
        st.live.lyrics = TrackLyrics {
            track_key: "track-2".into(),
            loading: false,
            lines: Arc::new(Vec::new()),
        };
        assert!(!st.is_lyrics_loading());
        assert!(!st.has_synced_lyrics());
        assert!(st.lyrics_tab_visible());
        assert!(st.lyrics_mode);

        // Switching to Controls keeps Lyrics tab visible while media is active.
        st.select_tab(TabId::Controls);
        assert!(st.lyrics_tab_visible());
        assert!(st.visible_tabs().contains(&TabId::Lyrics));

        // Media stops while user is on expanded Lyrics tab -> stays visible until leaving or collapsing.
        st.select_tab(TabId::Lyrics);
        st.expanded = true;
        st.live.media.active = false;
        assert!(st.lyrics_tab_visible());
        assert!(st.visible_tabs().contains(&TabId::Lyrics));

        // Leaving Lyrics tab hides it immediately.
        st.select_tab(TabId::Controls);
        assert!(!st.lyrics_tab_visible());
        assert!(!st.visible_tabs().contains(&TabId::Lyrics));

        // Collapsing from Lyrics tab while no media is active also hides it.
        st.active_tab = TabId::Lyrics;
        st.expanded = false;
        assert!(!st.lyrics_tab_visible());
    }

    #[test]
    fn expanded_lyrics_tab_scrolls_even_when_compact_lyrics_mode_is_off() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![
                LyricLine {
                    time_secs: 1.0,
                    text: "First".into(),
                },
                LyricLine {
                    time_secs: 5.0,
                    text: "Second".into(),
                },
            ]),
        };
        st.lyrics_mode = false;
        st.expanded = true;
        st.select_tab(TabId::Lyrics);
        st.media_pos_anchor = 6.0;

        assert!(st.should_drive_lyrics());
        st.step_animations();
        assert_eq!(st.active_lyric_idx, Some(1));
    }

    #[test]
    fn expand_falls_back_to_last_opened_tab_when_no_lyrics_after_load() {
        let mut st = AppState::new(AppConfig::default());
        st.select_tab(TabId::Today);
        assert_eq!(st.last_non_lyrics_tab, TabId::Today);

        st.live.media.active = true;
        st.live.media.art_key = "track-with-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-with-lyrics".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 2.0,
                text: "Hello".into(),
            }]),
        };
        st.lyrics_mode = true;

        // With synced lyrics available and lyrics_mode ON -> opens Lyrics directly.
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Lyrics);

        // Next song finishes loading with no synced lyrics -> expanding opens Today.
        st.live.media.art_key = "track-no-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-no-lyrics".into(),
            loading: false,
            lines: Arc::new(Vec::new()),
        };
        st.expanded = false;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);

        // When lyrics are disabled in Settings -> does not auto-open Lyrics on expand.
        st.config.lyrics_enabled = false;
        st.live.media.art_key = "track-with-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-with-lyrics".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 2.0,
                text: "Hello".into(),
            }]),
        };
        st.expanded = false;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
    }

    #[test]
    fn lyrics_hold_keeps_notch_sticky_across_track_skip_then_auto_hides() {
        let mut st = AppState::new(AppConfig::default());
        st.fullscreen_active = true;
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 1.0,
                text: "Hello".into(),
            }]),
        };
        st.lyrics_mode = true;
        assert!(!st.should_hide());

        // User skips to next track while lyrics are still loading
        st.arm_lyrics_hold();
        st.live.media.art_key = "track-2".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-2".into(),
            loading: true,
            lines: Arc::new(Vec::new()),
        };
        assert!(!st.has_synced_lyrics());
        assert!(st.is_lyrics_sticky());
        assert!(!st.should_hide());

        // Lyrics still fail to arrive and hold window expires -> auto-hides
        st.live.lyrics.loading = false;
        st.lyrics_hold_until = Some(Instant::now() - Duration::from_millis(50));
        assert!(st.refresh_lyrics_hold());
        assert!(!st.is_lyrics_sticky());
        assert!(st.should_hide());
    }

    #[test]
    fn sync_lyric_offset_applies_saved_nudge_even_when_duration_arrives_late() {
        let mut st = AppState::new(AppConfig::default());
        // Saved total 1.5s for Apple Music (hardcoded +2.0s baseline => -0.5s UI delta)
        st.lyric_offsets
            .set("Starboy", "The Weeknd", 230.0, "Apple Music", 1.5, 2.0);

        // Track starts before SMTC reports duration_secs
        st.live.media.active = true;
        st.live.media.title = "Starboy".into();
        st.live.media.artist = "The Weeknd".into();
        st.live.media.app_id = "Apple Music".into();
        st.live.media.art_key = "Starboy|The Weeknd|Apple Music".into();
        st.live.media.duration_secs = 0.0;
        st.sync_lyric_offset("", 0);
        assert_eq!(st.lyric_offset_secs, 0.0);

        // Duration arrives a poll later -> saved total 1.5s resolves to -0.5s relative UI offset
        st.live.media.duration_secs = 230.4;
        st.sync_lyric_offset("Starboy|The Weeknd|Apple Music", 0);
        assert_eq!(st.lyric_offset_secs, -0.5);
        assert_eq!(
            st.app_default_lyric_offset() + st.lyric_offset_secs,
            1.5
        );

        // Pre-existing saved +2.0s for Apple Music resolves to 0.0s UI delta (no doubling!)
        st.lyric_offsets
            .set("Old Song", "Artist", 200.0, "Apple Music", 2.0, 0.0);
        st.live.media.title = "Old Song".into();
        st.live.media.artist = "Artist".into();
        st.live.media.art_key = "Old Song|Artist|Apple Music".into();
        st.live.media.duration_secs = 200.0;
        st.sync_lyric_offset("Starboy|The Weeknd|Apple Music", 230);
        assert_eq!(st.lyric_offset_secs, 0.0);
        assert_eq!(
            st.app_default_lyric_offset() + st.lyric_offset_secs,
            2.0
        );

        // Nudging -1 step (-0.5s) from 0.0 saves total 1.5s in store
        st.nudge_lyric_offset(-1);
        assert_eq!(st.lyric_offset_secs, -0.5);
        assert_eq!(
            st.lyric_offsets.get("Old Song", "Artist", 200.0, "Apple Music"),
            Some(1.5)
        );
    }

    #[test]
    fn lyrics_layout_controls_expanded_lyrics_tab_size() {
        use crate::config::LyricsLayout;
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.lyrics_layout, LyricsLayout::Stacked);

        let mut st = AppState::new(cfg.clone());
        st.expanded = true;
        st.active_tab = TabId::Lyrics;
        assert_eq!(st.target_size(), (730.0, 392.0));

        st.config.lyrics_layout = LyricsLayout::Split;
        assert_eq!(st.target_size(), (840.0, 496.0));

        // Legacy configs without `lyrics_layout` deserialize cleanly to Stacked
        let parsed: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.lyrics_layout, LyricsLayout::Stacked);

        // Round-trip Split selection
        cfg.lyrics_layout = LyricsLayout::Split;
        let json = serde_json::to_string(&cfg).unwrap();
        let round_trip: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(round_trip.lyrics_layout, LyricsLayout::Split);
    }

    #[test]
    fn accent_keeps_song_when_paused_and_uses_wallpaper_default_when_idle() {
        use crate::config::RgbColor;

        let manual = RgbColor::new(0x11, 0x22, 0x33);
        let wallpaper = RgbColor::new(0x44, 0x88, 0xCC);
        let song = RgbColor::new(0xEE, 0x55, 0x22);

        // Legacy configs without `accent_from_wallpaper` default to true
        let parsed: AppConfig = serde_json::from_str(r#"{"accent":{"r":17,"g":34,"b":51}}"#).unwrap();
        assert!(parsed.accent_from_wallpaper);
        assert_eq!(parsed.accent, manual);

        let mut st = AppState::new(parsed);
        // No wallpaper decoded yet -> falls back to config.accent
        assert_eq!(st.target_accent_rgb(), manual);

        // Wallpaper accent decoded -> becomes default when nothing is in the player
        st.live.active_wallpaper_accent = Some(wallpaper);
        assert_eq!(st.target_accent_rgb(), wallpaper);

        // Song playing -> uses song thumbnail accent
        st.live.media.active = true;
        st.live.media.playing = true;
        st.media_avg_accent = Some(song);
        assert_eq!(st.target_accent_rgb(), song);

        // Song paused -> keeps song thumbnail accent instead of reverting
        st.live.media.playing = false;
        assert_eq!(st.target_accent_rgb(), song);

        // Song cleared from player -> reverts to wallpaper default
        st.live.media.active = false;
        st.media_avg_accent = None;
        assert_eq!(st.target_accent_rgb(), wallpaper);

        // Manual Settings selection overrides wallpaper when idle, but song still wins while active
        st.config.accent_from_wallpaper = false;
        assert_eq!(st.target_accent_rgb(), manual);

        st.live.media.active = true;
        st.live.media.playing = false;
        st.media_avg_accent = Some(song);
        assert_eq!(st.target_accent_rgb(), song);
    }

    #[test]
    fn visibility_matrix_handles_fullscreen_autohide_and_peek() {
        use crate::config::VisibilityMode;
        use crate::state::BatteryBannerKind;
        // Smart mode: visible on desktop, hides on fullscreen unless peeking/expanded/sticky.
        let mut st = AppState::new(AppConfig {
            visibility_mode: VisibilityMode::SmartFullscreenHide,
            ..Default::default()
        });
        assert!(!st.should_hide());
        st.fullscreen_active = true;
        assert!(st.should_hide());
        st.peeking = true;
        assert!(!st.should_hide());
        st.peeking = false;
        st.expanded = true;
        assert!(!st.should_hide());
        st.expanded = false;
        st.trigger_battery_banner(BatteryBannerKind::PluggedIn { pct: 80 }, 2000);
        assert!(!st.should_hide());

        // AlwaysVisible: never hides even over fullscreen.
        st.battery_banner = None;
        st.battery_banner_until = None;
        st.config.visibility_mode = VisibilityMode::AlwaysVisible;
        assert!(!st.should_hide());

        // AutoHideTopHover: hides even on desktop until peeking/expanded.
        st.fullscreen_active = false;
        st.config.visibility_mode = VisibilityMode::AutoHideTopHover;
        assert!(st.should_hide());
        st.peeking = true;
        assert!(!st.should_hide());
    }

    #[test]
    fn toast_expires_cleanly() {
        let mut st = AppState::new(AppConfig::default());
        st.show_toast("Could not toggle Wi-Fi.", true);
        assert!(st.active_toast().is_some());
        assert!(!st.refresh_toast());

        st.toast.as_mut().unwrap().until = Instant::now() - Duration::from_millis(10);
        assert!(st.active_toast().is_none());
        assert!(st.refresh_toast());
        assert!(st.toast.is_none());
    }

    #[test]
    fn posture_spring_animates_smoothly_and_reverses_mid_flight() {
        use crate::config::Posture;

        let mut st = AppState::new(AppConfig {
            posture: Posture::Notch,
            ..Default::default()
        });
        assert_eq!(st.posture_anim, 0.0);

        st.config.posture = Posture::FloatingPill;
        assert!(st.is_animating());

        let mut saw_mid = false;
        let mut max_p = 0.0f32;
        for _ in 0..10 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
            if st.posture_anim > 0.1 && st.posture_anim < 0.9 {
                saw_mid = true;
            }
            max_p = max_p.max(st.posture_anim);
        }
        assert!(saw_mid, "posture should travel smoothly through mid-values");

        // Reverse mid-flight back to Notch.
        st.config.posture = Posture::Notch;
        for _ in 0..80 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
            assert!(
                st.posture_anim >= -0.15 && st.posture_anim <= 1.15,
                "posture_anim out of safe range: {}",
                st.posture_anim
            );
        }
        assert!((st.posture_anim - 0.0).abs() < 0.005, "posture should settle back at Notch");

        // Switch to FloatingPill and verify it settles cleanly at 1.0.
        st.config.posture = Posture::FloatingPill;
        for _ in 0..80 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
        }
        assert!((st.posture_anim - 1.0).abs() < 0.005, "posture should settle at FloatingPill");
    }

    #[test]
    fn timer_snapshot_clamps_invalid_values_and_falls_back_safely() {
        let parse = |raw: &str| {
            let value = serde_json::from_str(raw).ok()?;
            super::parse_timer_snapshot(&value)
        };
        assert_eq!(
            parse(r#"{"duration_secs":1500,"remaining_secs":842.5}"#),
            Some((1500, 842.5, 0, 120))
        );
        assert_eq!(
            parse(
                r#"{"duration_secs":1800,"remaining_secs":1800.0,"break_count":2,"break_duration_secs":120}"#
            ),
            Some((1800, 1800.0, 2, 120))
        );
        assert_eq!(
            parse(r#"{"duration_secs":99999,"remaining_secs":999999.0,"break_count":99,"break_duration_secs":9999}"#),
            Some((25140, 25140.0, 6, 1800))
        );
        assert_eq!(
            parse(r#"{"duration_secs":10,"remaining_secs":-5.0,"break_duration_secs":5}"#),
            Some((60, 0.0, 0, 60))
        );
        assert_eq!(parse("{bad json"), None);
    }

    #[test]
    fn focus_timer_restores_a_paused_break_and_legacy_focus_progress() {
        let mut state = super::AppState::new(Default::default());
        state.focus_duration_secs = 1800;
        state.focus_break_count = 2;
        state.toggle_focus_timer();
        state.advance_focus_phase(Instant::now(), false);
        state.focus_phase_remaining_secs = 75.0;

        let mut restored = super::AppState::new(Default::default());
        restored.restore_focus_timer_snapshot(&state.focus_timer_snapshot().to_string());
        assert_eq!(restored.focus_phase, super::FocusPhase::Break { index: 0 });
        assert_eq!(restored.focus_remaining_secs, 1200.0);
        assert_eq!(restored.focus_display_remaining_secs(), 75.0);
        assert!(!restored.focus_running);
        restored.toggle_focus_timer();
        restored.focus_last_tick = Instant::now() - Duration::from_secs(1);
        restored.step_focus_timer();
        assert!((restored.focus_display_remaining_secs() - 74.0).abs() < 0.1);

        restored.restore_focus_timer_snapshot(
            r#"{"duration_secs":1800,"remaining_secs":1100,"break_count":2}"#,
        );
        assert_eq!(restored.focus_phase, super::FocusPhase::Focus { segment: 1 });
        assert_eq!(restored.focus_remaining_secs, 1100.0);
        assert_eq!(restored.focus_display_remaining_secs(), 500.0);
    }

    #[test]
    fn canceling_a_seek_drag_restores_the_playback_position() {
        let mut state = super::AppState::new(Default::default());
        state.live.media.duration_secs = 120.0;
        state.media_pos_anchor = 10.0;
        state.active_drag = Some(super::ActiveDrag::MediaSeek);
        state.media_seek_preview_ratio = Some(0.5);
        state.media_seek_has_dragged = true;

        assert_eq!(state.current_playback_pos(), 60.0);
        assert!(state.cancel_active_drag());
        assert_eq!(state.current_playback_pos(), 10.0);
        assert!(!state.media_seek_has_dragged);
        assert!(state.pending_seek.is_none());
    }

    #[test]
    fn focus_timer_segments_and_breaks_advance_cleanly() {
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 0), 600);
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 1), 600);
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 2), 600);
        assert_eq!(
            super::AppState::focus_segment_secs(1000, 2, 0)
                + super::AppState::focus_segment_secs(1000, 2, 1)
                + super::AppState::focus_segment_secs(1000, 2, 2),
            1000
        );

        let mut st = super::AppState::new(Default::default());
        st.focus_duration_secs = 30 * 60;
        st.focus_break_count = 2;
        st.focus_break_duration_secs = 2 * 60;
        assert_eq!(st.focus_total_session_secs(), 34 * 60);

        st.toggle_focus_timer();
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 0 });
        st.advance_focus_phase(std::time::Instant::now(), true);
        assert_eq!(st.focus_phase, super::FocusPhase::Break { index: 0 });
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::BreakStart)
        );
        assert!(st.is_focus_banner_active());

        st.advance_focus_phase(std::time::Instant::now(), true);
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 1 });
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::BreakEnd)
        );

        st.advance_focus_phase(std::time::Instant::now(), false);
        assert_eq!(st.focus_phase, super::FocusPhase::Break { index: 1 });
        st.advance_focus_phase(std::time::Instant::now(), false);
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 2 });
        st.advance_focus_phase(std::time::Instant::now(), true);
        assert!(!st.focus_running);
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::SessionComplete)
        );
    }

    #[test]
    fn text_edit_handles_cursor_selection_unicode_and_u16() {
        let mut ed = super::TextEdit::default();
        let mut s = String::from("héllo");
        ed.reset_to(s.chars().count());
        assert_eq!(ed.cursor, 5);
        ed.move_left(false);
        ed.move_left(true);
        assert_eq!(ed.selected_text(&s), Some("l"));
        assert!(ed.insert_str(&mut s, "L", 64));
        assert_eq!(s, "hélLo");
        ed.select_all(s.chars().count());
        assert_eq!(ed.selected_text(&s), Some("hélLo"));
        assert!(ed.backspace(&mut s));
        assert_eq!(s, "");
        assert!(ed.insert_str(&mut s, "abc", 2));
        assert_eq!(s, "ab");
        ed.move_home(false);
        assert!(ed.delete_forward(&mut s));
        assert_eq!(s, "b");

        let mut u16_buf: Vec<u16> = "a😀b".encode_utf16().collect();
        ed.reset_to(u16_buf.len());
        ed.move_left(false);
        assert!(ed.backspace_u16(&mut u16_buf));
        assert_eq!(String::from_utf16_lossy(&u16_buf), "ab");
    }

    #[test]
    fn wallpaper_wheel_bounded_below_five_and_endless_from_five() {
        let make_items = |n: u64| -> Vec<crate::sys::wallpaper::WallpaperItem> {
            (1..=n)
                .map(|id| crate::sys::wallpaper::WallpaperItem {
                    id,
                    name: format!("WP {id}"),
                    path: format!("C:\\wp_{id}.png"),
                    is_active: id == 1,
                    thumb_tried: false,
                    thumb: None,
                    orig_w: 1920,
                    orig_h: 1080,
                })
                .collect()
        };

        let mut st = AppState::new(AppConfig::default());
        st.live.wallpapers = make_items(4).into();
        assert!(!st.wallpaper_is_endless());
        st.wp_selected_id = Some(1);
        st.scroll_wallpaper_by(-1.0, true);
        assert_eq!(st.wp_scroll_target, 0.0);
        st.scroll_wallpaper_by(10.0, true);
        assert_eq!(st.wp_scroll_target, 3.0);
        assert_eq!(st.wp_selected_id, Some(1)); // scrolling never auto-selects

        st.live.wallpapers = make_items(5).into();
        assert!(st.wallpaper_is_endless());
        st.wp_scroll_anim = 0.0;
        st.wp_scroll_target = 0.0;
        st.center_wallpaper_id(5); // shortest arc from index 0 to index 4 is -1
        assert!((st.wp_scroll_target - (-1.0)).abs() < 1e-4);
        st.scroll_wallpaper_by(-2.0, true);
        assert!((st.wp_scroll_target - (-3.0)).abs() < 1e-4);
        assert_eq!(st.wp_selected_id, Some(1));
    }

    fn make_activity(
        id: &str,
        source: super::LiveSource,
        state: super::LiveItemState,
        title: &str,
    ) -> super::LiveActivity {
        let now = Instant::now();
        super::LiveActivity {
            telemetry: super::AgentTelemetry::default(),
            id: id.into(),
            source,
            state,
            title: title.into(),
            detail: Some("Running".into()),
            progress: Some(0.5),
            started: now,
            updated: now,
            started_unix_ms: crate::sys::agents::now_unix_ms(),
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
        }
    }

    #[test]
    fn compact_pages_cycle_across_media_focus_and_multiple_activities() {
        use super::{LiveItemState, LiveSource};
        let mut st = AppState::new(AppConfig::default());
        assert_eq!(st.compact_page(), CompactPage::Idle);
        assert!(!st.has_compact_pages());

        st.live.media.active = true;
        st.focus_running = true;
        st.upsert_live_activity(make_activity("claude-1", LiveSource::Claude, LiveItemState::Working, "Claude"));
        st.upsert_live_activity(make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Waiting, "Antigravity"));

        assert_eq!(
            st.compact_pages(),
            vec![
                CompactPage::Media,
                CompactPage::Focus,
                CompactPage::Activity(0),
                CompactPage::Activity(1),
            ]
        );
        assert_eq!(st.compact_page(), CompactPage::Media);
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Focus);
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Activity(0));
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Activity(1));
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Media);

        // Removing the selected activity cleanly falls back.
        assert!(st.select_compact_page(CompactPage::Activity(1)));
        assert!(st.remove_live_activity("ag-1"));
        assert_eq!(st.compact_page(), CompactPage::Media);
    }

    #[test]
    fn live_activity_upsert_updates_in_place_and_smart_expand_routes_to_today() {
        use super::{LiveItemState, LiveSource};
        let mut st = AppState::new(AppConfig::default());
        st.upsert_live_activity(make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Working, "Antigravity"));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.compact_page(), CompactPage::Activity(0));

        let mut updated = make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Waiting, "Antigravity");
        updated.detail = Some("Needs approval".into());
        st.upsert_live_activity(updated);
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].state, LiveItemState::Waiting);

        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
        assert!(st.today_activity_view);

        // Focus compact page expands to Today (not activity sub-view).
        st.begin_collapse();
        st.remove_live_activity("ag-1");
        st.focus_running = true;
        st.active_tab = TabId::Controls;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
        assert!(!st.today_activity_view);
    }

    #[test]
    fn agent_notices_temporarily_reveal_auto_hidden_notch_and_pin_keeps_it_visible() {
        use super::{LiveItemState, LiveSource};
        use crate::config::VisibilityMode;
        let mut st = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, ..Default::default() });
        assert!(st.should_hide());
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Working, "Codex"));
        assert!(!st.should_hide());
        assert_eq!(st.active_live_event().unwrap().state, LiveItemState::Working);
        st.dismiss_active_live_event();
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Working, "Codex"));
        assert!(st.should_hide(), "routine updates must not repeatedly reveal Kaze");
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Waiting, "Codex"));
        assert_eq!(st.active_live_event().unwrap().state, LiveItemState::Waiting);
        assert!(!st.should_hide());
        st.live.media.active = true;
        st.focus_running = true;
        st.toggle_agent_notch_pin();
        assert!(st.config.agent_notch_pinned);
        assert_eq!(st.compact_page(), CompactPage::Activity(0));
        st.dismiss_active_live_event();
        assert!(!st.should_hide());
        assert!(st.select_compact_page(CompactPage::Media));
        assert!(st.should_hide());
        assert!(st.select_compact_page(CompactPage::Focus));
        assert!(st.should_hide());
        assert!(st.select_compact_page(CompactPage::Activity(0)));
        assert!(!st.should_hide());
        st.remove_live_activity("codex");
        st.live.media.active = false;
        st.focus_running = false;
        assert!(st.should_hide());
        let idle_width = st.compact_target_size().0;
        st.config.agent_notch_pinned = false;
        assert_eq!(st.compact_target_size().0, idle_width);
        assert!(st.should_hide());
    }

    #[test]
    fn completed_hook_reconciles_only_the_matching_turn_and_blocks_stale_passive_work() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::{AgentDiscoverySnapshot, DiscoveredAgentHint, hook_activity_id, now_unix_ms};
        let mut st = AppState::new(AppConfig::default());
        let finished = hook_activity_id(LiveSource::Codex, Some("one"));
        let active = hook_activity_id(LiveSource::Codex, Some("two"));
        st.upsert_live_activity(make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex"));
        st.upsert_live_activity(make_activity(&active, LiveSource::Codex, LiveItemState::Working, "Codex"));
        let completed_ms = now_unix_ms();
        st.live.agents = std::sync::Arc::new(AgentDiscoverySnapshot {
            completed_sessions: [(finished.clone(), completed_ms)].into_iter().collect(),
            hints: vec![DiscoveredAgentHint {
                id: "codex-passive".into(), source: LiveSource::Codex,
                state: LiveItemState::Working, title: "Codex".into(),
                detail: "Old passive hint".into(), tokens: 0,
                target_hwnd: None, hook_id: finished.clone(), observed_ms: completed_ms,
            }],
            ..Default::default()
        });
        assert!(st.sync_discovered_agents());
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, active);
        st.remove_live_activity(&active);
        st.sync_discovered_agents();
        assert!(st.live_activities.is_empty());
        let mut late = make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex");
        late.telemetry.hook_event = Some("posttooluse".into());
        st.upsert_live_activity(late);
        assert!(st.live_activities.is_empty());
        let mut next = make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex");
        next.telemetry.hook_event = Some("userpromptsubmit".into());
        st.upsert_live_activity(next);
        assert_eq!(st.live_activities.len(), 1);
    }

    #[test]
    fn codex_prompt_without_a_session_does_not_leave_a_working_card() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::{AgentDiscoverySnapshot, hook_activity_id};
        let mut st = AppState::new(AppConfig::default());
        let id = hook_activity_id(LiveSource::Codex, Some("internal"));
        st.live.agents = std::sync::Arc::new(AgentDiscoverySnapshot {
            native_sources: [LiveSource::Codex].into_iter().collect(),
            ..Default::default()
        });
        let mut prompt = make_activity(&id, LiveSource::Codex, LiveItemState::Working, "Codex");
        prompt.telemetry.hook_event = Some("userpromptsubmit".into());
        st.upsert_live_activity(prompt.clone());
        assert!(st.live_activities.is_empty());
        assert!(st.pending_agent_prompts.contains_key(&id));
        st.pending_agent_prompts.get_mut(&id).unwrap().started -= Duration::from_secs(16);
        st.sync_discovered_agents();
        assert!(st.pending_agent_prompts.is_empty());
        assert!(st.live_activities.is_empty());
        st.upsert_live_activity(prompt);
        let mut tool = make_activity(&id, LiveSource::Codex, LiveItemState::Working, "Codex");
        tool.telemetry.hook_event = Some("pretooluse".into());
        st.upsert_live_activity(tool);
        assert_eq!(st.live_activities.len(), 1);
        assert!(st.pending_agent_prompts.is_empty());
    }

    #[test]
    fn pending_approval_remains_visible_and_resets_live_page_until_resolved() {
        use super::{LiveAction, LiveItemState, LiveSource};
        use crate::config::VisibilityMode;
        let mut st = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, ..Default::default() });
        st.live.media.active = true;
        st.agent_session_page = 3;
        st.selected_agent_activity = Some("old-details".into());
        let id = "hook:codex:session:approval:1";
        let mut approval = make_activity(id, LiveSource::Codex, LiveItemState::Waiting, "Codex");
        approval.actions = vec![
            LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
            LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
        ];
        st.upsert_live_activity(approval);
        assert_eq!(st.agent_session_page, 0);
        assert!(st.selected_agent_activity.is_none());
        st.dismiss_active_live_event();
        assert!(!st.should_hide());
        assert_eq!(st.compact_target_size().0, super::metrics::COMPACT_APPROVAL_WIDTH);
        assert_eq!(st.pending_agent_approval().map(|a| a.id.as_str()), Some(id));
        st.resolve_approval_notice(id, Some("allow"), true);
        st.remove_live_activity(id);
        assert!(st.pending_agent_approval().is_none());
        assert!(st.should_hide());
        assert!(st.recent_live_events.iter().any(|e| e.detail.as_deref().is_some_and(|detail| detail.starts_with("Allowed"))));
    }

    #[test]
    fn approval_requests_share_the_session_card_and_keep_independent_actions() {
        use super::{LiveAction, LiveItemState, LiveSource};
        let mut st = AppState::new(AppConfig::default());
        st.expanded = true;
        st.active_tab = TabId::Today;
        st.today_activity_view = true;
        let parent = "hook:codex:one";
        let first = "hook:codex:one:approval:1";
        let second = "hook:codex:one:approval:2";
        let third = "hook:codex:one:approval:3";
        let other = "hook:codex:two";
        let mut working = make_activity(parent, LiveSource::Codex, LiveItemState::Working, "Codex");
        working.telemetry.input_tokens = Some(2000);
        st.upsert_live_activity(working);
        st.upsert_live_activity(make_activity(other, LiveSource::Codex, LiveItemState::Working, "Codex"));
        for id in [first, second, third] {
            let mut approval = make_activity(id, LiveSource::Codex, LiveItemState::Waiting, "Codex");
            approval.actions = vec![
                LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
                LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
            ];
            st.upsert_live_activity(approval);
        }
        let ordered = st.sorted_working_station_indices();
        assert_eq!(ordered.len(), 2);
        assert_eq!(st.compact_pages().len(), 2);
        assert_eq!(st.pending_approval_count(Some(parent)), 3);
        assert_eq!(st.pending_approval_count(Some(other)), 0);
        assert_eq!(st.pending_approval_count(None), 3);
        assert_eq!(st.live_activities[ordered[0]].id, first);
        assert_eq!(st.session_activity(ordered[0]).telemetry.input_tokens, Some(2000));
        assert_ne!(super::live_activity_action_key(first, "allow"), super::live_activity_action_key(second, "allow"));
        let event = st.active_live_event().unwrap();
        assert!(st.live_event_is_visible_in_recent(event));
        st.selected_agent_activity = Some(parent.into());
        assert_eq!(st.selected_agent_index(), Some(ordered[0]));

        // An asynchronous tool result updates the parent without displacing the approval.
        let mut late = make_activity(parent, LiveSource::Codex, LiveItemState::Working, "Codex");
        late.telemetry.output_tokens = Some(300);
        late.telemetry.hook_event = Some("posttooluse".into());
        st.upsert_live_activity(late);
        assert_eq!(st.session_activity(st.selected_agent_index().unwrap()).telemetry.output_tokens, Some(300));
        st.live_activities.iter_mut().find(|a| a.id == first).unwrap().actions.clear();
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, first);
        assert_eq!(st.pending_agent_approval().unwrap().id, first);
        st.remove_live_activity(first);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, second);
        assert_eq!(st.pending_approval_count(Some(parent)), 2);
        st.remove_live_activity(second);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, third);
        st.remove_live_activity(third);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, parent);
        assert_eq!(st.sorted_working_station_indices().len(), 2);
    }

    #[test]
    fn today_and_integrations_keep_ambient_blob_animation() {
        let mut st = AppState::new(AppConfig::default());
        st.expanded = true;
        st.active_tab = TabId::Today;
        st.today_activity_view = true;
        assert!(st.has_live_animation());
        st.settings_open = true;
        st.settings_section = super::SettingsSection::Integrations;
        assert!(st.has_live_animation());
    }

    #[test]
    fn completion_timestamp_preceding_new_turn_does_not_clear_it() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::AgentDiscoverySnapshot;
        let mut st = AppState::new(AppConfig::default());
        let id = "hook:codex:one";
        let mut activity = make_activity(id, LiveSource::Codex, LiveItemState::Working, "Codex");
        let completed = activity.started_unix_ms.saturating_sub(1);
        activity.started -= Duration::from_secs(1);
        st.upsert_live_activity(activity);
        st.live.agents = Arc::new(AgentDiscoverySnapshot {
            completed_sessions: [(id.to_string(), completed)].into_iter().collect(),
            ..Default::default()
        });
        assert!(!st.sync_discovered_agents());
        assert_eq!(st.live_activities.len(), 1);
        let mut delayed = make_activity(id, LiveSource::Codex, LiveItemState::Working, "Codex");
        delayed.started_unix_ms = completed;
        delayed.telemetry.hook_event = Some("posttooluse".into());
        delayed.detail = Some("Stale previous-turn result".into());
        st.upsert_live_activity(delayed);
        assert_eq!(st.live_activities[0].detail.as_deref(), Some("Running"));
    }

    #[test]
    fn approval_from_later_agent_jumps_to_page_one_and_sorts_first() {
        use super::{LiveAction, LiveItemState, LiveSource};
        let mut st = AppState::new(AppConfig::default());
        st.active_tab = super::TabId::Today;
        st.today_activity_view = true;
        st.upsert_live_activity(make_activity("hook:codex:1", LiveSource::Codex, LiveItemState::Working, "Codex"));
        st.upsert_live_activity(make_activity("hook:claude:2", LiveSource::Claude, LiveItemState::Working, "Claude"));
        st.upsert_live_activity(make_activity("hook:gemini:3", LiveSource::Gemini, LiveItemState::Working, "Gemini"));
        st.agent_session_page = 1;

        // Existing agent #3 transitions into a pending approval -> auto-jumps to Page 1 at slot 0.
        let mut approval = make_activity("hook:gemini:3", LiveSource::Gemini, LiveItemState::Waiting, "Gemini");
        approval.actions = vec![
            LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
            LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
        ];
        st.upsert_live_activity(approval);
        assert_eq!(st.agent_session_page, 0);
        let ordered = st.sorted_working_station_indices();
        assert_eq!(st.live_activities[ordered[0]].id, "hook:gemini:3");

        // Two full-telemetry cards + 3 recent events fit within the Live panel height cap.
        for id in ["hook:codex:1", "hook:claude:2"] {
            if let Some(a) = st.live_activities.iter_mut().find(|a| a.id == id) {
                a.telemetry.input_tokens = Some(1_000_000);
                a.telemetry.output_tokens = Some(20_000);
                a.telemetry.cached_tokens = Some(800_000);
                a.telemetry.context_percent = Some(25.0);
                a.telemetry.limit_percent = Some(20.0);
                a.telemetry.secondary_limit_percent = Some(3.0);
            }
        }
        assert_eq!(st.live_activities[ordered[1]].working_card_height(true), 162.0);
        assert!(130.0 + 162.0 + 6.0 + 162.0 + 8.0 + 18.0 + 23.0 * 3.0 + 8.0 <= super::metrics::SETTINGS_SIZE.1);
        assert!(st.panel_size().1 <= super::metrics::SETTINGS_SIZE.1);
    }

    #[test]
    fn details_panel_height_adapts_to_available_agent_telemetry() {
        use super::LiveItemState;
        use super::LiveSource;
        let mut st = AppState::new(AppConfig::default());
        st.active_tab = super::TabId::Today;
        st.today_activity_view = true;

        // Minimal agent (task only) uses compact height.
        let minimal = make_activity("hook:antigravity:1", LiveSource::Antigravity, LiveItemState::Working, "Antigravity");
        st.upsert_live_activity(minimal);
        st.selected_agent_activity = Some("hook:antigravity:1".into());
        let min_h = st.panel_size().1;
        assert_eq!(min_h, 216.0);

        // Full-telemetry agent expands cleanly to fit all 3 dashboard tiers.
        if let Some(a) = st.live_activities.iter_mut().find(|a| a.id == "hook:antigravity:1") {
            a.telemetry.project = Some(r"D:\My creations\Athena".into());
            a.telemetry.session = Some("sess-0195".into());
            a.telemetry.model = Some("gpt-6.2-sol".into());
            a.telemetry.input_tokens = Some(1_000_000);
            a.telemetry.output_tokens = Some(20_000);
            a.telemetry.cached_tokens = Some(800_000);
            a.telemetry.context_percent = Some(25.0);
            a.telemetry.limit_percent = Some(20.0);
        }
        let full_h = st.panel_size().1;
        assert_eq!(full_h, 440.0);
        assert!(full_h > min_h);

        // Timeline view keeps a consistent height for 7 rows + footer.
        st.agent_timeline = true;
        assert_eq!(st.panel_size().1, 436.0);
    }

    #[test]
    fn completing_a_session_removes_only_its_approval_cards() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::hook_activity_id;
        let mut st = AppState::new(AppConfig::default());
        let first = hook_activity_id(LiveSource::Codex, Some("first"));
        let other = hook_activity_id(LiveSource::Codex, Some("other"));
        for id in [first.clone(), format!("{first}:approval:1"), format!("{first}:approval:2"), format!("{other}:approval:3")] {
            st.upsert_live_activity(make_activity(&id, LiveSource::Codex, LiveItemState::Waiting, "Codex"));
        }
        assert!(st.remove_live_activity(&first));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, format!("{other}:approval:3"));
    }

    #[test]
    fn live_events_respect_priority_sticky_dismiss_and_recent_cap() {
        use super::{LiveEvent, LiveItemState, LiveSource, MAX_RECENT_LIVE_EVENTS};
        let mut st = AppState::new(AppConfig::default());
        let now = Instant::now();
        st.push_live_event(LiveEvent {
            id: "low".into(),
            source: LiveSource::Terminal,
            state: LiveItemState::Done,
            title: "Build done".into(),
            detail: None,
            progress: None,
            priority: 1,
            started: now,
            until: Some(now + Duration::from_secs(10)),
            sticky: false,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });
        st.push_live_event(LiveEvent {
            id: "urgent".into(),
            source: LiveSource::Claude,
            state: LiveItemState::Waiting,
            title: "Claude".into(),
            detail: Some("Approve command".into()),
            progress: None,
            priority: 10,
            started: now,
            until: None,
            sticky: true,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });

        assert_eq!(st.active_live_event().map(|e| e.id.as_str()), Some("urgent"));
        assert!(st.dismiss_active_live_event());
        assert_eq!(st.active_live_event().map(|e| e.id.as_str()), Some("low"));

        for i in 0..12 {
            st.push_live_event(LiveEvent {
                id: format!("ev-{i}"),
                source: LiveSource::System,
                state: LiveItemState::Info,
                title: format!("Event {i}"),
                detail: None,
                progress: None,
                priority: 1,
                started: now,
                until: Some(now + Duration::from_secs(5)),
                sticky: false,
                paused_remaining: None,
                actions: Vec::new(),
                target_hwnd: None,
                target_url: None,
                system_icon: None,
            });
        }
        assert_eq!(st.recent_live_events.len(), MAX_RECENT_LIVE_EVENTS);
    }

    #[test]
    fn first_party_events_seed_silently_and_emit_on_transitions() {
        use super::{LiveItemState, SystemAlertIcon};
        let mut st = AppState::new(AppConfig::default());

        // Placeholder defaults should never trigger alerts
        st.live.audio.device_name = "Default Audio".into();
        st.live.audio.mic_device_name = "No Microphone".into();
        assert!(!st.sync_first_party_live_events());
        assert!(st.active_live_event().is_none());

        // First real device name seeds silently without spamming banners
        st.live.audio.device_name = "Speakers".into();
        st.live.audio.mic_device_name = "Built-in Mic".into();
        st.live.controls.wifi_on = Some(true);
        assert!(!st.sync_first_party_live_events());
        assert!(st.active_live_event().is_none());

        // Switching output device emits an icon-only system alert NOT recorded in recent_live_events
        st.live.audio.device_name = "WH-1000XM5".into();
        assert!(st.sync_first_party_live_events());
        let ev = st.active_live_event().expect("should emit audio switch");
        assert_eq!(ev.title, "Audio Output");
        assert_eq!(ev.detail.as_deref(), Some("WH-1000XM5"));
        assert_eq!(ev.system_icon, Some(SystemAlertIcon::AudioOut));
        assert!(st.recent_live_events.is_empty());

        // Wi-Fi disconnect emits an error event with higher priority
        st.live.controls.wifi_on = Some(false);
        assert!(st.sync_first_party_live_events());
        assert_eq!(st.active_live_event().map(|e| e.title.as_str()), Some("Wi-Fi"));
        assert_eq!(st.active_live_event().map(|e| e.state), Some(LiveItemState::Error));
        assert!(st.recent_live_events.is_empty());
    }

    #[test]
    fn active_downloads_add_activity_and_emit_done_banner_on_finish() {
        let mut st = AppState::new(AppConfig::default());
        assert!(st.sync_active_downloads(Some(crate::sys::downloads::ActiveDownload {
            display_name: "kaze-setup.exe".into(),
            bytes: 1024 * 1024,
            active_count: 1,
        })));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, "downloads-active");

        assert!(st.sync_active_downloads(None));
        assert!(st.live_activities.is_empty());
        assert_eq!(
            st.active_live_event().map(|e| e.title.as_str()),
            Some("Download complete")
        );
    }
}

fn parse_timer_snapshot(v: &serde_json::Value) -> Option<(u32, f32, u32, u32)> {
    let duration = v.get("duration_secs")?.as_u64()?.clamp(60, 6 * 3600 + 59 * 60) as u32;
    let remaining = v.get("remaining_secs")?.as_f64()? as f32;
    if !remaining.is_finite() {
        return None;
    }
    let break_count = v
        .get("break_count")
        .and_then(|x| x.as_u64())
        .map(|x| x.clamp(0, 6) as u32)
        .unwrap_or(0);
    let break_dur = v
        .get("break_duration_secs")
        .and_then(|x| x.as_u64())
        .map(|x| x.clamp(60, 30 * 60) as u32)
        .unwrap_or(2 * 60);
    Some((duration, remaining.clamp(0.0, duration as f32), break_count, break_dur))
}
