mod actions;
mod animation;
mod live;
mod relocate;
mod text_edit;
mod animate;
mod focus_timer;
mod live_sync;

pub use actions::*;
pub use animation::*;
pub use live::*;
pub use relocate::*;
pub use text_edit::*;
#[cfg(test)]
use focus_timer::parse_timer_snapshot;

use crate::config::{
    AppConfig, AppearanceMode, LyricsLayout, MonitorMode, NotchAnchor, Posture, RgbColor,
    VisibilityMode,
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
use std::sync::Arc;
use std::time::{Duration, Instant};

const LYRICS_HOLD_DURATION: Duration = Duration::from_secs(12);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FocusPhase {
    Focus { segment: u32 },
    Break { index: u32 },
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
    pub feedback_scroll: ScrollState,
    pub behavior_scroll: ScrollState,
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
    pub picker_scroll: ScrollState,
    pub audio_out_scroll: ScrollState,
    pub audio_out_list_rect: Option<RectF>,
    pub audio_in_scroll: ScrollState,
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
    pub active_monitor_width_dips: f32,
    pub notch_drag: NotchDragState,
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
    pub clip_scroll: ScrollState,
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
    pub slider_wheel_accum: f32,
    pub slider_wheel_is_brightness: bool,
    pub slider_wheel_is_trackpad: bool,
    pub slider_wheel_at: Instant,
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
    pub todo_scroll: ScrollState,

    // Section 7: Apps launcher
    pub apps_search: String,
    pub apps_search_active: bool,
    pub apps_scroll: ScrollState,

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
    pub shelf_scroll: ScrollState,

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
    pub lyrics_fullscreen: bool,
    pub lyrics_fs_progress: f32,
    pub lyrics_fs_hud_last_move: Instant,
    pub lyrics_fs_hud_alpha: f32,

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
            feedback_scroll: ScrollState::new(),
            behavior_scroll: ScrollState::new(),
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
            picker_scroll: ScrollState::new(),
            audio_out_scroll: ScrollState::new(),
            audio_out_list_rect: None,
            audio_in_scroll: ScrollState::new(),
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
            active_monitor_width_dips: 1920.0,
            notch_drag: NotchDragState::new(),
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
            clip_scroll: ScrollState::new(),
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
            slider_wheel_accum: 0.0,
            slider_wheel_is_brightness: false,
            slider_wheel_is_trackpad: false,
            slider_wheel_at: Instant::now(),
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
            todo_scroll: ScrollState::new(),
            apps_search: String::new(),
            apps_search_active: false,
            apps_scroll: ScrollState::new(),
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
            shelf_scroll: ScrollState::new(),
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
            lyrics_fullscreen: false,
            lyrics_fs_progress: 0.0,
            lyrics_fs_hud_last_move: Instant::now(),
            lyrics_fs_hud_alpha: 1.0,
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

    /// True when Kaze is snapped into the complete Top-Left or Top-Right corner.
    pub fn is_corner_mode(&self) -> bool {
        let anchor = if self.notch_drag.is_dragging() {
            self.notch_drag.preview_anchor
        } else {
            self.config.notch_anchor
        };
        matches!(anchor, NotchAnchor::CornerLeft | NotchAnchor::CornerRight)
    }

    /// Corner mode always renders in Floating Pill posture (S10 punch-hole style).
    pub fn effective_posture(&self) -> Posture {
        if self.is_corner_mode() {
            Posture::FloatingPill
        } else {
            self.config.posture
        }
    }

    /// True when parked in a corner with nothing active and not hovered — renders as the 24×24 S10 punch-hole dot.
    pub fn is_punch_hole_idle(&self) -> bool {
        self.is_corner_mode()
            && !self.expanded
            && !self.is_compact_hovered()
            && !self.notch_drag.is_dragging()
            && self.compact_page() == CompactPage::Idle
            && self.active_adjustment().is_none()
            && self.pending_agent_approval().is_none()
            && !self.is_live_event_banner_active()
            && !self.is_focus_banner_active()
            && !self.is_battery_banner_active()
            && !self.is_dev_msg_banner_active()
    }

    /// Resets Kaze back to top-center along the sliding edge.
    pub fn reset_notch_position(&mut self) {
        self.config.notch_anchor = NotchAnchor::Edge;
        self.config.notch_offset = 0.5;
        self.notch_drag.cancel();
        self.notch_drag.preview_anchor = NotchAnchor::Edge;
        self.notch_drag.preview_offset = 0.5;
        self.dirty = true;
    }

    pub fn compact_target_size(&self) -> (f32, f32) {
        if self.is_punch_hole_idle() {
            return (metrics::PUNCH_HOLE_DIAMETER, metrics::PUNCH_HOLE_DIAMETER);
        }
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
            self.feedback_scroll.target = 0.0;
            self.feedback_scroll.anim = 0.0;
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
        self.picker_scroll.target = 0.0;
        self.picker_scroll.anim = 0.0;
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
            || self.lyrics_fullscreen
            || self.lyrics_fs_progress > 0.002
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
        self.picker_scroll.target = 0.0;
        self.picker_scroll.anim = 0.0;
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
        let target_posture = if self.effective_posture() == Posture::FloatingPill {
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
            || self.notch_drag.is_visual_active()
            || self.is_battery_banner_active()
            || self.is_dev_msg_banner_active()
            || self.shelf_drag_hover
            || self.clip_copied_flash.is_some()
            || self.focus_finished_flash.is_some()
            || (self.picker_scroll.anim - self.picker_scroll.target).abs() > 0.25
            || (self.audio_out_scroll.anim - self.audio_out_scroll.target).abs() > 0.25
            || (self.audio_in_scroll.anim - self.audio_in_scroll.target).abs() > 0.25
            || self.audio_picker_is_animating()
            || self.media_seek_is_animating()
            || (self.clip_scroll.anim - self.clip_scroll.target).abs() > 0.25
            || (self.feedback_scroll.anim - self.feedback_scroll.target).abs() > 0.25
            || (self.behavior_scroll.anim - self.behavior_scroll.target).abs() > 0.25
            || (self.todo_scroll.anim - self.todo_scroll.target).abs() > 0.25
            || (self.apps_scroll.anim - self.apps_scroll.target).abs() > 0.25
            || (self.wp_scroll_anim - self.wp_scroll_target).abs() > 0.001
            || self.wp_scroll_vel.abs() > 0.002
            || self.wp_snap_at.is_some()
            || self.wp_glow_is_moving()
            || (self.shelf_scroll.anim - self.shelf_scroll.target).abs() > 0.25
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
mod tests;
