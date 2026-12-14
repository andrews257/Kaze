use crate::config::{AppConfig, Posture, RgbColor, VisibilityMode};
use crate::sys::clipboard::ClipboardFilter;
use crate::sys::power::PowerAction;
use crate::sys::stats::StatsSort;
use crate::sys::worker::LiveSnapshot;
use crate::theme::metrics;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabId {
    Controls,
    Today,
    Stats,
    Clipboard,
    Apps,
    Shelf,
    Wallpaper,
    Power,
}

impl TabId {
    pub const ALL: [TabId; 8] = [
        TabId::Controls,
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
            Self::Today => "Today",
            Self::Stats => "Stats",
            Self::Clipboard => "Clipboard",
            Self::Apps => "Apps",
            Self::Shelf => "Shelf",
            Self::Wallpaper => "Wallpaper",
            Self::Power => "Power",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Controls => "System toggles, volume/brightness slider, and live media playback.",
            Self::Today => "Date, weather, weekly calendar, focus timer, and quick to-dos.",
            Self::Stats => "Live CPU, GPU, RAM gauges, top apps, and on-demand speed test.",
            Self::Clipboard => "Searchable disk-backed clipboard history for text, links, and images.",
            Self::Apps => "Instant Start Menu & app launcher with lazily cached icons.",
            Self::Shelf => "Dropshelf: drag files onto Athena to hold them, then drag out anywhere.",
            Self::Wallpaper => "Thumbnail carousel to preview and switch desktop wallpapers.",
            Self::Power => "Quick Lock, Sleep, Restart, and Shut down with safety confirmation.",
        }
    }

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
        }
    }

    /// Tailored expanded dimensions (width, height) in logical DIPs per tab.
    /// Every tab respects MIN_EXPANDED_WIDTH so the tab strip never wraps or squishes.
    pub fn expanded_size(self) -> (f32, f32) {
        let w = metrics::MIN_EXPANDED_WIDTH;
        match self {
            Self::Controls => (684.0, 376.0),
            Self::Today => (730.0, 368.0),
            Self::Stats => (730.0, 366.0),
            Self::Clipboard => (730.0, 396.0),
            Self::Apps => (730.0, 400.0),
            Self::Shelf => (730.0, 310.0),
            Self::Wallpaper => (730.0, 276.0),
            Self::Power => (684.0, 214.0),
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitAction {
    ExpandPill,
    SelectTab(TabId),
    ToggleSettings,
    Collapse,
    SetVisibility(VisibilityMode),
    SetPosture(Posture),
    FrostSlider,
    SelectAccent(RgbColor),
    OpenCustomHexPrompt,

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
    ConnectWifiIdx(usize),
    ToggleBluetoothIdx(usize),
    SelectAudioOutput(usize),
    SelectAudioInput(usize),
    ToggleMute,
    ToggleMicMute,
    ToggleNightLight,
    ToggleDarkMode,
    ToggleKeepAwake,
    VolumeSlider,
    MicVolumeSlider,
    BrightnessSlider,
    MediaPlayPause,
    MediaNext,
    MediaPrev,

    // Section 3: Power
    RequestPower(PowerAction),
    ConfirmPower,
    CancelPower,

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
    SetFocusPreset(u32),
    ToggleFocusTimer,
    ResetFocusTimer,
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

    // Section 9: Shelf (Dropshelf)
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
}

pub struct AppState {
    pub config: AppConfig,
    pub expanded: bool,
    pub active_tab: TabId,
    pub settings_open: bool,

    // Live hardware/media state synced from background SystemWorker
    pub live: LiveSnapshot,
    pub controls_view: ControlsSubView,
    pub active_picker: ControlsSubView,
    pub subview_anim: f32,
    pub subview_target: f32,
    pub picker_scroll_target: f32,
    pub picker_scroll_anim: f32,
    pub picker_max_scroll: f32,
    pub wave_phase: f32,

    // Fullscreen auto-hide & top-edge peek state
    pub fullscreen_active: bool,
    pub peeking: bool,

    // Smooth animation values
    pub anim_w: f32,
    pub anim_h: f32,
    pub hide_progress: f32,
    pub expand_progress: f32,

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

    // Section 5: Clipboard state
    pub clip_filter: ClipboardFilter,
    pub clip_search: String,
    pub clip_search_active: bool,
    pub clip_scroll_target: f32,
    pub clip_scroll_anim: f32,
    pub clip_max_scroll: f32,
    pub clip_copied_flash: Option<(u64, Instant)>,

    // Section 6: Today (Focus Timer & Quick To-Dos)
    pub focus_duration_secs: u32,
    pub focus_remaining_secs: f32,
    pub focus_running: bool,
    pub focus_last_tick: Instant,
    pub focus_finished_flash: Option<Instant>,
    pub todo_input_active: bool,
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

    // Section 8: Wallpaper carousel
    pub wp_selected_id: Option<u64>,
    pub wp_scroll_target: f32,
    pub wp_scroll_anim: f32,
    pub wp_max_scroll: f32,

    // Section 9: Shelf (Dropshelf)
    pub shelf_drag_hover: bool,
    pub shelf_scroll_target: f32,
    pub shelf_scroll_anim: f32,
    pub shelf_max_scroll: f32,

    // Custom hex input mode inside Settings
    pub hex_input_active: bool,
    pub hex_buffer: String,
    pub hex_error: bool,

    pub last_tick: Instant,
    pub dirty: bool,
    pub peek_grace_until: Option<Instant>,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            expanded: false,
            active_tab: TabId::Controls,
            settings_open: false,
            live: LiveSnapshot::default(),
            controls_view: ControlsSubView::Main,
            active_picker: ControlsSubView::WifiPicker,
            subview_anim: 0.0,
            subview_target: 0.0,
            picker_scroll_target: 0.0,
            picker_scroll_anim: 0.0,
            picker_max_scroll: 0.0,
            wave_phase: 0.0,
            fullscreen_active: false,
            peeking: false,
            anim_w: metrics::COMPACT_WIDTH,
            anim_h: metrics::COMPACT_HEIGHT,
            hide_progress: 0.0,
            expand_progress: 0.0,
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
            clip_filter: ClipboardFilter::All,
            clip_search: String::new(),
            clip_search_active: false,
            clip_scroll_target: 0.0,
            clip_scroll_anim: 0.0,
            clip_max_scroll: 0.0,
            clip_copied_flash: None,
            focus_duration_secs: 25 * 60,
            focus_remaining_secs: (25 * 60) as f32,
            focus_running: false,
            focus_last_tick: Instant::now(),
            focus_finished_flash: None,
            todo_input_active: false,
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
            wp_max_scroll: 0.0,
            shelf_drag_hover: false,
            shelf_scroll_target: 0.0,
            shelf_scroll_anim: 0.0,
            shelf_max_scroll: 0.0,
            hex_input_active: false,
            hex_buffer: String::new(),
            hex_error: false,
            last_tick: Instant::now(),
            dirty: true,
            peek_grace_until: None,
        }
    }

    pub fn compact_target_size(&self) -> (f32, f32) {
        if self.live.media.active {
            (metrics::COMPACT_MEDIA_WIDTH, metrics::COMPACT_MEDIA_HEIGHT)
        } else {
            (metrics::COMPACT_WIDTH, metrics::COMPACT_HEIGHT)
        }
    }

    pub fn target_size(&self) -> (f32, f32) {
        if !self.expanded {
            self.compact_target_size()
        } else if self.settings_open {
            (684.0, 396.0)
        } else if self.active_tab == TabId::Controls {
            match self.controls_view {
                ControlsSubView::Main => TabId::Controls.expanded_size(),
                ControlsSubView::WifiPicker | ControlsSubView::BluetoothPicker => (684.0, 428.0),
                ControlsSubView::AudioPicker => (684.0, 452.0),
            }
        } else {
            self.active_tab.expanded_size()
        }
    }

    pub fn should_hide(&self) -> bool {
        if self.expanded {
            return false;
        }
        match self.config.visibility_mode {
            VisibilityMode::AlwaysVisible => false,
            VisibilityMode::SmartFullscreenHide => self.fullscreen_active && !self.peeking,
            VisibilityMode::AutoHideTopHover => !self.peeking,
        }
    }

    pub fn is_animating(&self) -> bool {
        let (tw, th) = self.target_size();
        let target_hide = if self.should_hide() { 1.0 } else { 0.0 };
        let target_exp = if self.expanded { 1.0 } else { 0.0 };

        (self.anim_w - tw).abs() > 0.4
            || (self.anim_h - th).abs() > 0.4
            || (self.hide_progress - target_hide).abs() > 0.006
            || (self.expand_progress - target_exp).abs() > 0.006
            || (self.subview_anim - self.subview_target).abs() > 0.006
            || (self.picker_scroll_anim - self.picker_scroll_target).abs() > 0.35
            || (self.clip_scroll_anim - self.clip_scroll_target).abs() > 0.35
            || (self.todo_scroll_anim - self.todo_scroll_target).abs() > 0.35
            || (self.apps_scroll_anim - self.apps_scroll_target).abs() > 0.35
            || (self.wp_scroll_anim - self.wp_scroll_target).abs() > 0.35
            || (self.shelf_scroll_anim - self.shelf_scroll_target).abs() > 0.35
    }

    /// Advances the Focus Timer using wall-clock `Instant` without requiring a 100Hz timer.
    /// Returns true if the displayed second changed or session just completed.
    pub fn step_focus_timer(&mut self) -> bool {
        if !self.focus_running {
            return false;
        }
        let now = Instant::now();
        let dt = (now - self.focus_last_tick).as_secs_f32().max(0.0);
        self.focus_last_tick = now;

        let prev_sec = self.focus_remaining_secs.ceil() as u32;
        self.focus_remaining_secs = (self.focus_remaining_secs - dt).max(0.0);
        let next_sec = self.focus_remaining_secs.ceil() as u32;

        if self.focus_remaining_secs <= 0.0 {
            self.focus_remaining_secs = 0.0;
            self.focus_running = false;
            self.focus_finished_flash = Some(now);
            self.dirty = true;
            return true;
        }
        if next_sec != prev_sec {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn step_animations(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.08);
        self.last_tick = now;

        let (tw, th) = self.target_size();
        let target_hide = if self.should_hide() { 1.0 } else { 0.0 };
        let target_exp = if self.expanded { 1.0 } else { 0.0 };

        let k_size = 1.0 - (-26.0 * dt).exp();
        let k_slide = 1.0 - (-21.0 * dt).exp();
        let k_subview = 1.0 - (-22.0 * dt).exp();
        let k_scroll = 1.0 - (-24.0 * dt).exp();

        let prev_w = self.anim_w;
        let prev_h = self.anim_h;
        let prev_hide = self.hide_progress;
        let prev_exp = self.expand_progress;
        let prev_sub = self.subview_anim;
        let prev_scroll = self.picker_scroll_anim;
        let prev_clip_scroll = self.clip_scroll_anim;
        let prev_todo_scroll = self.todo_scroll_anim;
        let prev_apps_scroll = self.apps_scroll_anim;
        let prev_wp_scroll = self.wp_scroll_anim;
        let prev_shelf_scroll = self.shelf_scroll_anim;

        self.anim_w += (tw - self.anim_w) * k_size;
        self.anim_h += (th - self.anim_h) * k_size;
        self.hide_progress += (target_hide - self.hide_progress) * k_slide;
        self.expand_progress += (target_exp - self.expand_progress) * k_size;
        self.subview_anim += (self.subview_target - self.subview_anim) * k_subview;
        self.picker_scroll_anim += (self.picker_scroll_target - self.picker_scroll_anim) * k_scroll;
        self.clip_scroll_anim += (self.clip_scroll_target - self.clip_scroll_anim) * k_scroll;
        self.todo_scroll_anim += (self.todo_scroll_target - self.todo_scroll_anim) * k_scroll;
        self.apps_scroll_anim += (self.apps_scroll_target - self.apps_scroll_anim) * k_scroll;
        self.wp_scroll_anim += (self.wp_scroll_target - self.wp_scroll_anim) * k_scroll;
        self.shelf_scroll_anim += (self.shelf_scroll_target - self.shelf_scroll_anim) * k_scroll;

        if (self.anim_w - tw).abs() <= 0.4 {
            self.anim_w = tw;
        }
        if (self.anim_h - th).abs() <= 0.4 {
            self.anim_h = th;
        }
        if (self.hide_progress - target_hide).abs() <= 0.005 {
            self.hide_progress = target_hide;
        }
        if (self.expand_progress - target_exp).abs() <= 0.005 {
            self.expand_progress = target_exp;
        }
        if (self.subview_anim - self.subview_target).abs() <= 0.005 {
            self.subview_anim = self.subview_target;
        }
        if (self.picker_scroll_anim - self.picker_scroll_target).abs() <= 0.35 {
            self.picker_scroll_anim = self.picker_scroll_target;
        }
        if (self.clip_scroll_anim - self.clip_scroll_target).abs() <= 0.35 {
            self.clip_scroll_anim = self.clip_scroll_target;
        }
        if (self.todo_scroll_anim - self.todo_scroll_target).abs() <= 0.35 {
            self.todo_scroll_anim = self.todo_scroll_target;
        }
        if (self.apps_scroll_anim - self.apps_scroll_target).abs() <= 0.35 {
            self.apps_scroll_anim = self.apps_scroll_target;
        }
        if (self.wp_scroll_anim - self.wp_scroll_target).abs() <= 0.35 {
            self.wp_scroll_anim = self.wp_scroll_target;
        }
        if (self.shelf_scroll_anim - self.shelf_scroll_target).abs() <= 0.35 {
            self.shelf_scroll_anim = self.shelf_scroll_target;
        }

        if let Some((_, t)) = self.clip_copied_flash {
            if t.elapsed().as_secs_f32() > 1.2 {
                self.clip_copied_flash = None;
                self.dirty = true;
            }
        }

        let _ = self.step_focus_timer();

        if self.live.media.playing {
            self.wave_phase = (self.wave_phase + dt * 5.2) % std::f32::consts::TAU;
        }

        let moved = (self.anim_w - prev_w).abs() > 0.01
            || (self.anim_h - prev_h).abs() > 0.01
            || (self.hide_progress - prev_hide).abs() > 0.001
            || (self.expand_progress - prev_exp).abs() > 0.001
            || (self.subview_anim - prev_sub).abs() > 0.001
            || (self.picker_scroll_anim - prev_scroll).abs() > 0.02
            || (self.clip_scroll_anim - prev_clip_scroll).abs() > 0.02
            || (self.todo_scroll_anim - prev_todo_scroll).abs() > 0.02
            || (self.apps_scroll_anim - prev_apps_scroll).abs() > 0.02
            || (self.wp_scroll_anim - prev_wp_scroll).abs() > 0.02
            || (self.shelf_scroll_anim - prev_shelf_scroll).abs() > 0.02;

        moved || self.dirty
    }

    pub fn update_hover(&mut self, pos: Option<(f32, f32)>) -> bool {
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
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn slider_ratio(rect: Option<RectF>, dip_x: f32) -> Option<f32> {
        rect.map(|r| ((dip_x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0))
    }
}
