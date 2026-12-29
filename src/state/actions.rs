use super::{LiveSource, RectF};
use crate::config::{
    AdjustmentHotkeys, AppConfig, AppearanceMode, LyricsBackdrop, Posture, RgbColor, ToggleHotkey,
    VisibilityMode,
};
use crate::sys::clipboard::ClipboardFilter;
use crate::sys::power::PowerAction;
use crate::sys::stats::StatsSort;
use crate::theme::metrics;
use std::hash::{Hash, Hasher};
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

    pub(super) fn slot(self) -> f32 {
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
    pub(super) const ALL: [Self; 7] = [
        Self::Posture,
        Self::Theme,
        Self::LyricsBackdrop,
        Self::Visibility,
        Self::Hotkey,
        Self::AdjustmentHotkey,
        Self::FeedbackKind,
    ];

    pub(super) fn section(self) -> SettingsSection {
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
    OpenSponsor,
    #[cfg(feature = "store")]
    OpenStoreReview,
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
    ToggleLiveAgentsEnabled,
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
    ToggleLyricsFullscreen,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactPage {
    Idle,
    Media,
    Focus,
    Activity(usize),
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
