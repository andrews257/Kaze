use crate::config::RgbColor;
use crate::render::extract_average_accent;
use crate::sys::adjustment::{AdjustmentBatch, LevelResult};
use crate::sys::apps::{AppItem, AppsCatalog};
use crate::sys::audio::{
    set_default_audio_device, set_master_volume, set_mic_volume, toggle_mic_mute, toggle_mute,
    AudioPoller, AudioState,
};
use crate::sys::clipboard::{ClipboardEntry, ClipboardStore};
use crate::sys::controls::{
    brightness_target_matches, connect_wifi_network, monitor_supports_brightness, pair_bluetooth_device, read_brightness,
    read_controls_snapshot, scan_bluetooth_devices, scan_wifi_networks, set_brightness,
    set_brightness_for_monitor, set_keep_awake, set_target_brightness_monitor, toggle_bluetooth_device, toggle_dark_mode,
    toggle_night_light, toggle_radio, BluetoothDeviceItem, ControlsSnapshot, WifiNetwork,
};
use crate::sys::lyrics::{fetch_synced_lyrics_outcome, LyricLine, LyricsFetchOutcome, TrackLyrics};
use crate::sys::media::{MediaController, MediaState};
use crate::sys::power::{execute_power_action, read_power_status, PowerAction, PowerStatusInfo};
use crate::sys::shelf::{pick_shelf_files_dialog, ShelfItem, ShelfStore};
use crate::sys::stats::{SpeedTestHandle, SpeedTestPhase, StatsCollector, StatsSnapshot, StatsSort};
use crate::sys::today::{
    fetch_live_weather, search_cities, CitySuggestion, TodaySnapshot, TodayStore,
    WeatherFetchOutcome, WeatherSource,
};
use crate::sys::wallpaper::{
    current_wallpaper_fingerprint, decode_active_wallpaper_thumb, pick_folder_dialog,
    pick_wallpaper_files_dialog, read_current_wallpaper, WallpaperCatalog, WallpaperItem,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Devices::Radios::RadioKind;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_APP};
use windows::core::w;

pub const WM_SYSTEM_UPDATE: u32 = WM_APP + 2;
pub const WM_CLIP_COPY_RESULT: u32 = WM_APP + 16;

type WeatherSlot = Arc<Mutex<Option<(u64, Result<WeatherFetchOutcome, String>)>>>;

#[derive(Clone, Default)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        unsafe {
            self.0.as_mut_vec().fill(0);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerFeedbackStatus {
    Working,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct UiNotice {
    pub id: u64,
    pub message: String,
    pub is_error: bool,
}

static NOTICE_SEQ: AtomicU64 = AtomicU64::new(1);

fn publish_notice(
    snapshot: &Arc<Mutex<LiveSnapshot>>,
    hwnd_raw: isize,
    message: impl Into<String>,
    is_error: bool,
) {
    let notice = UiNotice {
        id: NOTICE_SEQ.fetch_add(1, Ordering::Relaxed),
        message: message.into(),
        is_error,
    };
    if let Ok(mut guard) = snapshot.lock() {
        guard.notice = Some(notice);
    }
    unsafe {
        let target = HWND(hwnd_raw as *mut _);
        let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
    }
}

fn command_forces_refresh(cmd: &SystemCommand) -> bool {
    !matches!(
        cmd,
        SystemCommand::MediaWake
            | SystemCommand::MediaSeek(_)
            | SystemCommand::SetVolume(_)
            | SystemCommand::SetMicVolume(_)
            | SystemCommand::SetBrightness(_)
            | SystemCommand::ApplyShortcutLevels(_)
            | SystemCommand::SetTargetMonitor { .. }
            | SystemCommand::ProbeBrightnessMonitors(_)
    )
}

fn spawn_radio_task(name: &'static str, f: impl FnOnce() + Send + 'static) {
    let _ = thread::Builder::new().name(name.into()).spawn(move || unsafe {
        let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        f();
        if initialized {
            CoUninitialize();
        }
    });
}

#[derive(Debug, Clone)]
pub struct PickerFeedback {
    pub target: String,
    pub message: String,
    pub status: PickerFeedbackStatus,
    pub allow_settings_fallback: bool,
}

fn publish_picker_feedback(
    snapshot: &Arc<Mutex<LiveSnapshot>>,
    hwnd_raw: isize,
    feedback: PickerFeedback,
) {
    if let Ok(mut guard) = snapshot.lock() {
        guard.picker_feedback = Some(feedback);
    }
    unsafe {
        let target = HWND(hwnd_raw as *mut _);
        let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
    }
}

struct LyricsCacheEntry {
    lines: Arc<Vec<LyricLine>>,
    cached_at: Instant,
}

type LyricsSlot = Arc<Mutex<Option<(u64, String, String, bool, LyricsFetchOutcome)>>>;

#[derive(Debug, Clone)]
pub enum SystemCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaSeek(f64),
    SetVolume(f32),
    ToggleMute,
    SetMicVolume(f32),
    ToggleMicMute,
    RefreshAudioDevices,
    SetDefaultAudioOutput(String),
    SetDefaultAudioInput(String),
    OpenSoundSettings,
    ToggleWifi,
    ToggleBluetooth,
    ToggleNightLight,
    ToggleDarkMode,
    ToggleKeepAwake,
    ToggleKeepScreenOn,
    SetBrightness(u8),
    ApplyShortcutLevels(Arc<Mutex<AdjustmentBatch>>),
    SetTargetMonitor { hmon_raw: isize, is_primary: bool },
    ProbeBrightnessMonitors(Vec<(String, isize, bool)>),
    ScanWifi(bool),
    ConnectWifi {
        ssid: String,
        profile: String,
        has_profile: bool,
        auth_algorithm: i32,
        cipher_algorithm: i32,
        password: SecretString,
    },
    ScanBluetooth(bool),
    PairBluetoothDevice { address: u64 },
    ToggleBluetoothDevice { address: u64, connected: bool },
    OpenWifiSettings,
    OpenBluetoothSettings,
    ExecutePower(PowerAction),
    SetStatsSort(StatsSort),
    ToggleSpeedTest,
    CaptureClipboard,
    CopyClip(u64),
    TogglePinClip(u64),
    DeleteClip(u64),
    ClearUnpinnedClips,
    AddTodo(String),
    ToggleTodo(u64),
    DeleteTodo(u64),
    ClearDoneTodos,
    ToggleTempUnit,
    RefreshWeather,
    SetWeatherSource(WeatherSource),
    SearchCities(String),
    SetClipboardEnabled(bool),
    SetLyricsEnabled(bool),
    SetLiveAgentsEnabled(bool),
    RefreshApps,
    LaunchApp(u64),
    RefreshWallpapers,
    RefreshActiveWallpaper,
    SetWallpaper(u64),
    PickWallpaperFolder,
    SetWallpaperFolder(String),
    AddWallpaperPaths(Vec<String>),
    PickWallpaperFiles,
    DeleteWallpapers(Vec<u64>),
    AddShelfPaths(Vec<String>),
    RemoveShelfItem(u64),
    ClearShelf,
    PickShelfFiles,
    RefreshNow,
    MediaWake,
    RadioStateUpdated { is_wifi: bool, on: bool },
}

#[derive(Debug, Clone, Default)]
pub struct CitySearchResult {
    pub query: String,
    pub seq: u64,
    pub results: Arc<Vec<CitySuggestion>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LiveSnapshot {
    pub media: MediaState,
    pub lyrics: TrackLyrics,
    pub audio: AudioState,
    pub controls: ControlsSnapshot,
    pub power: PowerStatusInfo,
    pub stats: StatsSnapshot,
    pub clipboard: Arc<Vec<ClipboardEntry>>,
    pub today: TodaySnapshot,
    pub apps: Arc<Vec<AppItem>>,
    pub wallpapers: Arc<Vec<WallpaperItem>>,
    pub active_wallpaper_accent: Option<RgbColor>,
    pub shelf: Arc<Vec<ShelfItem>>,
    pub wifi_networks: Arc<Vec<WifiNetwork>>,
    pub bt_devices: Arc<Vec<BluetoothDeviceItem>>,
    pub brightness_monitors: Arc<Vec<String>>,
    pub picker_scanning: bool,
    pub picker_feedback: Option<PickerFeedback>,
    pub notice: Option<UiNotice>,
    pub agents: Arc<crate::sys::agents::AgentDiscoverySnapshot>,
    pub city_search: CitySearchResult,
    pub shortcut_volume: LevelResult,
    pub shortcut_brightness: LevelResult,
    pub brightness_target: Option<(isize, bool)>,
}

pub struct SystemWorker {
    pub snapshot: Arc<Mutex<LiveSnapshot>>,
    pub tx: mpsc::Sender<SystemCommand>,
    pub window_visible: Arc<AtomicBool>,
    pub active_ui: Arc<AtomicBool>,
    pub stats_active: Arc<AtomicBool>,
    pub apps_active: Arc<AtomicBool>,
    pub wallpaper_active: Arc<AtomicBool>,
    pub clipboard_active: Arc<AtomicBool>,
}

impl SystemWorker {
    pub fn start(
        hwnd: HWND,
        init_weather: WeatherSource,
        init_clipboard_enabled: bool,
        init_lyrics_enabled: bool,
        init_live_agents_enabled: bool,
    ) -> Self {
        let snapshot = Arc::new(Mutex::new(LiveSnapshot::default()));
        let (tx, rx) = mpsc::channel::<SystemCommand>();
        let window_visible = Arc::new(AtomicBool::new(true));
        let active_ui = Arc::new(AtomicBool::new(false));
        let stats_active = Arc::new(AtomicBool::new(false));
        let apps_active = Arc::new(AtomicBool::new(false));
        let wallpaper_active = Arc::new(AtomicBool::new(false));
        let clipboard_active = Arc::new(AtomicBool::new(false));

        let snap_clone = Arc::clone(&snapshot);
        let visible_clone = Arc::clone(&window_visible);
        let active_clone = Arc::clone(&active_ui);
        let stats_clone = Arc::clone(&stats_active);
        let apps_clone = Arc::clone(&apps_active);
        let wp_clone = Arc::clone(&wallpaper_active);
        let clip_clone = Arc::clone(&clipboard_active);
        let cmd_tx_for_thread = tx.clone();
        let hwnd_raw = hwnd.0 as isize;

        thread::spawn(move || unsafe {
            let com_initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();

            let wake_tx = cmd_tx_for_thread.clone();
            let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                let _ = wake_tx.send(SystemCommand::MediaWake);
            });
            let mut media_ctrl = MediaController::new(Some(wake_cb));
            let mut audio_poller = AudioPoller::new();
            let mut last_audio = AudioState::default();
            let mut stats_collector = StatsCollector::new();
            let speed_test = SpeedTestHandle::new();
            let mut clip_store = ClipboardStore::load();
            let mut clipboard_enabled = init_clipboard_enabled;
            let mut lyrics_enabled = init_lyrics_enabled;
            let mut live_agents_enabled = init_live_agents_enabled;
            let mut today_store = TodayStore::load();
            let mut weather_source = init_weather;
            let mut apps_catalog = AppsCatalog::new();
            apps_catalog.scan_start_menu();
            let mut wp_catalog = WallpaperCatalog::new();
            wp_catalog.scan();
            let mut last_wp_fp = String::new();
            let mut active_wp_accent: Option<RgbColor> = None;
            let init_wp_updated = sync_active_wallpaper_accent(
                &mut wp_catalog,
                &mut last_wp_fp,
                &mut active_wp_accent,
            );
            let mut shelf_store = ShelfStore::load();
            let weather_slot: WeatherSlot = Arc::new(Mutex::new(None));
            let weather_inflight = Arc::new(AtomicBool::new(false));
            let weather_gen = Arc::new(AtomicU64::new(1));
            let wifi_scan_gen = Arc::new(AtomicU64::new(0));
            let bt_scan_gen = Arc::new(AtomicU64::new(0));
            let wifi_op_busy = Arc::new(AtomicBool::new(false));
            let bt_op_busy = Arc::new(AtomicBool::new(false));
            let city_search_gen = Arc::new(AtomicU64::new(0));
            let lyrics_slot: LyricsSlot = Arc::new(Mutex::new(None));
            let lyrics_gen = Arc::new(AtomicU64::new(0));
            let mut lyrics_cache: HashMap<String, LyricsCacheEntry> = HashMap::new();
            let mut last_lyrics_key = String::new();
            let mut lyrics_track_seen_at = Instant::now();
            let mut lyrics_fetched = false;
            let mut lyrics_fetched_with_duration = false;
            let mut lyrics_retry_at: Option<Instant> = None;
            let mut lyrics_retries = 0u8;
            let mut current_lyrics = TrackLyrics::default();
            let mut last_active_media: Option<MediaState> = None;
            let mut media_inactive_since: Option<Instant> = None;

            let init_key = weather_source.cache_key();
            if init_key.is_empty() {
                if today_store.weather.temp_c.is_some() || today_store.weather.error.is_some() {
                    today_store.clear_weather();
                }
            } else if today_store.cached_source_key != init_key {
                today_store.clear_weather();
            }

            if let Ok(mut g) = snap_clone.lock() {
                g.clipboard = Arc::new(clip_store.snapshot_entries());
                g.today = today_store.snapshot();
                g.apps = Arc::new(apps_catalog.items.clone());
                g.wallpapers = Arc::new(wp_catalog.items.clone());
                g.active_wallpaper_accent = active_wp_accent;
                g.shelf = Arc::new(shelf_store.items.clone());
            }
            if init_wp_updated {
                let target = HWND(hwnd_raw as *mut _);
                let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
            }

            // Only fetch weather at boot if enabled, a location source is configured, and cached data is stale
            if !init_key.is_empty() && !today_store.is_weather_fresh(&init_key) {
                spawn_weather_fetch(
                    &weather_source,
                    &weather_slot,
                    &weather_inflight,
                    &weather_gen,
                    &mut today_store,
                );
            }
            let mut last_weather_fetch = Instant::now();
            let mut last_manual_weather_refresh: Option<Instant> = None;
            let mut stats_sort = StatsSort::Ram;
            let mut last_slow_poll = Instant::now() - Duration::from_secs(10);
            let mut last_agent_poll = Instant::now() - Duration::from_secs(20);
            let mut last_agents = crate::sys::agents::AgentDiscoverySnapshot::default();
            let mut last_stats_poll = Instant::now() - Duration::from_secs(10);
            let mut last_controls = ControlsSnapshot::default();
            let mut last_power = PowerStatusInfo::default();
            let mut last_stats = StatsSnapshot::default();
            let mut last_media_key = String::new();
            let mut last_art_rev = 0u64;
            let mut last_playing = false;
            let mut last_active = false;
            let mut last_vol = -1.0f32;
            let mut last_muted = false;
            let mut last_peak = -1.0f32;
            let mut last_mic_vol = -1.0f32;
            let mut last_mic_muted = false;
            let mut last_dev_name = String::new();
            let mut last_mic_name = String::new();
            let mut last_pos_sec = -1i64;
            let mut last_playback_rate = 1.0f64;
            let mut last_timeline_ticks = 0i64;
            let mut was_stats_open = false;
            let mut prev_speed_running = false;
            let mut last_speed_phase = SpeedTestPhase::Idle;

            loop {
                let is_visible = visible_clone.load(Ordering::Relaxed);
                let is_ui_open = active_clone.load(Ordering::Relaxed);
                let is_stats_open = stats_clone.load(Ordering::Relaxed);
                let is_apps_open = apps_clone.load(Ordering::Relaxed);
                let is_wp_open = wp_clone.load(Ordering::Relaxed);
                let is_clip_open = clip_clone.load(Ordering::Relaxed);
                let speed_running = speed_test.is_running();
                let timeout = if is_ui_open || (is_visible && last_playing) || speed_running {
                    Duration::from_millis(120)
                } else {
                    Duration::from_millis(320)
                };

                let mut force_refresh = false;
                let mut media_wake = false;
                let mut shortcut_updated = false;
                match rx.recv_timeout(timeout) {
                    Ok(cmd) => {
                        shortcut_updated |= matches!(cmd, SystemCommand::ApplyShortcutLevels(_) | SystemCommand::SetTargetMonitor { .. });
                        if matches!(cmd, SystemCommand::MediaWake | SystemCommand::MediaSeek(_)) {
                            media_wake = true;
                        } else if command_forces_refresh(&cmd) {
                            force_refresh = true;
                        }
                        Self::handle_cmd(
                            cmd,
                            &mut media_ctrl,
                            &mut last_controls,
                            &mut stats_sort,
                            &speed_test,
                            &mut clip_store,
                            &mut clipboard_enabled,
                            &mut lyrics_enabled,
                            &mut live_agents_enabled,
                            &mut last_agent_poll,
                            &mut last_agents,
                            &mut today_store,
                            &mut weather_source,
                            &mut apps_catalog,
                            &mut wp_catalog,
                            &mut last_wp_fp,
                            &mut active_wp_accent,
                            &mut shelf_store,
                            &cmd_tx_for_thread,
                            &weather_slot,
                            &weather_inflight,
                            &weather_gen,
                            &wifi_scan_gen,
                            &bt_scan_gen,
                            &wifi_op_busy,
                            &bt_op_busy,
                            &city_search_gen,
                            &mut last_weather_fetch,
                            &mut last_manual_weather_refresh,
                            &snap_clone,
                            hwnd_raw,
                        );
                        while !shortcut_updated {
                            let Ok(extra) = rx.try_recv() else { break; };
                            shortcut_updated |= matches!(extra, SystemCommand::ApplyShortcutLevels(_) | SystemCommand::SetTargetMonitor { .. });
                            if matches!(extra, SystemCommand::MediaWake | SystemCommand::MediaSeek(_)) {
                                media_wake = true;
                            } else if command_forces_refresh(&extra) {
                                force_refresh = true;
                            }
                            Self::handle_cmd(
                                extra,
                                &mut media_ctrl,
                                &mut last_controls,
                                &mut stats_sort,
                                &speed_test,
                                &mut clip_store,
                                &mut clipboard_enabled,
                                &mut lyrics_enabled,
                                &mut live_agents_enabled,
                                &mut last_agent_poll,
                                &mut last_agents,
                                &mut today_store,
                                &mut weather_source,
                                &mut apps_catalog,
                                &mut wp_catalog,
                                &mut last_wp_fp,
                                &mut active_wp_accent,
                                &mut shelf_store,
                                &cmd_tx_for_thread,
                                &weather_slot,
                                &weather_inflight,
                                &weather_gen,
                                &wifi_scan_gen,
                                &bt_scan_gen,
                                &wifi_op_busy,
                                &bt_op_busy,
                                &city_search_gen,
                                &mut last_weather_fetch,
                                &mut last_manual_weather_refresh,
                                &snap_clone,
                                hwnd_raw,
                            );
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }

                let raw_media = media_ctrl.poll();
                // Debounce brief SMTC session/property dropouts (~550 ms) so mid-song glitches
                // don't wipe cached lyrics or flicker the Lyrics button away.
                let media = if raw_media.active {
                    media_inactive_since = None;
                    last_active_media = Some(raw_media.clone());
                    raw_media
                } else if let Some(ref held) = last_active_media {
                    let since = media_inactive_since.get_or_insert_with(Instant::now);
                    if since.elapsed() < Duration::from_millis(550) {
                        held.clone()
                    } else {
                        last_active_media = None;
                        media_inactive_since = None;
                        raw_media
                    }
                } else {
                    media_inactive_since = None;
                    raw_media
                };
                let do_slow = force_refresh
                    || (last_slow_poll.elapsed() >= Duration::from_millis(1800)
                        && (is_ui_open || last_slow_poll.elapsed() >= Duration::from_secs(5)));

                let audio_polled = do_slow || force_refresh || shortcut_updated || is_visible || is_ui_open;
                let mut audio = if audio_polled {
                    let polled = audio_poller.poll(do_slow);
                    last_audio = polled.clone();
                    polled
                } else {
                    last_audio.clone()
                };

                let mut wp_accent_updated = false;
                let mut agent_updated = false;
                if do_slow {
                    last_controls = read_controls_snapshot(
                        last_controls.keep_awake_on,
                        last_controls.keep_screen_on,
                    );
                    last_power = read_power_status();
                    wp_accent_updated = sync_active_wallpaper_accent(
                        &mut wp_catalog,
                        &mut last_wp_fp,
                        &mut active_wp_accent,
                    );
                    if live_agents_enabled && last_agent_poll.elapsed() >= Duration::from_secs(5) {
                        last_agents = crate::sys::agents::discover_agent_snapshot();
                        last_agent_poll = Instant::now();
                        agent_updated = true;
                    }
                    last_slow_poll = Instant::now();
                }

                let mut do_stats = false;
                if is_stats_open {
                    if !was_stats_open {
                        // Seed fresh baseline immediately so RAM/GPU/TopApps render on frame 0
                        // and live CPU % updates cleanly ~200 ms later.
                        stats_collector.reset_baseline();
                        last_stats = stats_collector.poll(true, stats_sort);
                        last_stats_poll = Instant::now() - Duration::from_millis(750);
                        do_stats = true;
                    } else if force_refresh || last_stats_poll.elapsed() >= Duration::from_millis(950) {
                        last_stats = stats_collector.poll(true, stats_sort);
                        last_stats_poll = Instant::now();
                        do_stats = true;
                    }
                }
                was_stats_open = is_stats_open;

                let mut speed_changed = false;
                if let Ok(sp) = speed_test.state.lock() {
                    if sp.running != prev_speed_running || sp.phase != last_speed_phase || sp.running {
                        speed_changed = true;
                    }
                    prev_speed_running = sp.running;
                    last_speed_phase = sp.phase.clone();
                    last_stats.speed = sp.clone();
                }

                let clip_captured = if clipboard_enabled {
                    clip_store.capture_from_system()
                } else {
                    false
                };
                if clip_captured {
                    if let Ok(mut guard) = snap_clone.lock() {
                        guard.clipboard = Arc::new(clip_store.snapshot_entries());
                    }
                }

                // Collect background weather result if ready, or auto-refresh every 30 min when configured
                let mut weather_updated = false;
                if let Ok(mut slot) = weather_slot.lock() {
                    if let Some((gen, res)) = slot.take() {
                        if gen == weather_gen.load(Ordering::SeqCst) {
                            match res {
                                Ok(outcome) => {
                                    today_store.weather = outcome.info;
                                    today_store.cached_source_key = outcome.source_key;
                                    today_store.last_fetched_unix = outcome.fetched_unix;
                                    if let Some((cname, lat, lon)) = outcome.resolved_coords {
                                        today_store.cached_city_name = cname;
                                        today_store.cached_lat = Some(lat);
                                        today_store.cached_lon = Some(lon);
                                    }
                                    today_store.save();
                                }
                                Err(err) => {
                                    today_store.weather.loading = false;
                                    today_store.weather.error = Some(err);
                                }
                            }
                            weather_updated = true;
                        }
                    }
                }
                let src_key = weather_source.cache_key();
                if !src_key.is_empty() && last_weather_fetch.elapsed() >= Duration::from_secs(1800) {
                    if !today_store.is_weather_fresh(&src_key) {
                        spawn_weather_fetch(
                            &weather_source,
                            &weather_slot,
                            &weather_inflight,
                            &weather_gen,
                            &mut today_store,
                        );
                        weather_updated = true;
                    }
                    last_weather_fetch = Instant::now();
                }
                if weather_updated {
                    if let Ok(mut guard) = snap_clone.lock() {
                        guard.today = today_store.snapshot();
                    }
                }

                let apps_icons_updated = if is_apps_open && apps_catalog.has_pending_icons() {
                    let extracted = apps_catalog.extract_next_batch(8);
                    if extracted {
                        if let Ok(mut guard) = snap_clone.lock() {
                            guard.apps = Arc::new(apps_catalog.items.clone());
                        }
                    }
                    extracted
                } else {
                    false
                };

                let clip_thumbs_updated = if is_clip_open && clip_store.has_pending_thumbs() {
                    let extracted = clip_store.extract_next_batch(6);
                    if extracted {
                        if let Ok(mut guard) = snap_clone.lock() {
                            guard.clipboard = Arc::new(clip_store.snapshot_entries());
                        }
                    }
                    extracted
                } else {
                    false
                };

                let wp_thumbs_updated = if is_wp_open && wp_catalog.has_pending_thumbs() {
                    let extracted = wp_catalog.extract_next_batch(4);
                    if extracted {
                        if let Ok(mut guard) = snap_clone.lock() {
                            guard.wallpapers = Arc::new(wp_catalog.items.clone());
                        }
                    }
                    extracted
                } else {
                    false
                };

                // Collect background lyrics fetch result and trigger lookup when track changes
                let mut lyrics_updated = false;
                if let Ok(mut slot) = lyrics_slot.lock() {
                    if let Some((gen, key, cache_key, has_dur, outcome)) = slot.take() {
                        let is_current =
                            gen == lyrics_gen.load(Ordering::SeqCst) && key == last_lyrics_key;
                        match outcome {
                            LyricsFetchOutcome::Found(lines) => {
                                let shared_lines = Arc::new(lines);
                                if has_dur && !shared_lines.is_empty() {
                                    insert_lyrics_cache(
                                        &mut lyrics_cache,
                                        cache_key,
                                        Arc::clone(&shared_lines),
                                    );
                                }
                                if is_current {
                                    lyrics_retry_at = None;
                                    lyrics_retries = 0;
                                    current_lyrics = TrackLyrics {
                                        track_key: key,
                                        loading: false,
                                        lines: shared_lines,
                                    };
                                    lyrics_updated = true;
                                }
                            }
                            LyricsFetchOutcome::NotFound => {
                                if has_dur {
                                    insert_lyrics_cache(
                                        &mut lyrics_cache,
                                        cache_key,
                                        Arc::new(Vec::new()),
                                    );
                                }
                                if is_current {
                                    lyrics_retry_at = None;
                                    if current_lyrics.track_key != key
                                        || current_lyrics.lines.is_empty()
                                    {
                                        current_lyrics = TrackLyrics {
                                            track_key: key,
                                            loading: false,
                                            lines: Arc::new(Vec::new()),
                                        };
                                    } else {
                                        current_lyrics.loading = false;
                                    }
                                    lyrics_updated = true;
                                }
                            }
                            LyricsFetchOutcome::TransientError => {
                                // Never cache transient network/rate-limit errors; retry with backoff
                                if is_current {
                                    if lyrics_retries < 2 {
                                        let delay = if lyrics_retries == 0 { 3 } else { 8 };
                                        lyrics_retry_at =
                                            Some(Instant::now() + Duration::from_secs(delay));
                                        lyrics_retries += 1;
                                    } else {
                                        lyrics_retry_at = None;
                                    }
                                    if current_lyrics.track_key != key
                                        || current_lyrics.lines.is_empty()
                                    {
                                        current_lyrics = TrackLyrics {
                                            track_key: key,
                                            loading: lyrics_retry_at.is_some(),
                                            lines: Arc::new(Vec::new()),
                                        };
                                    } else {
                                        current_lyrics.loading = false;
                                    }
                                    lyrics_updated = true;
                                }
                            }
                        }
                    }
                }
                if !media.active || !lyrics_enabled {
                    if !last_lyrics_key.is_empty()
                        || !current_lyrics.lines.is_empty()
                        || current_lyrics.loading
                    {
                        last_lyrics_key.clear();
                        lyrics_fetched = false;
                        lyrics_fetched_with_duration = false;
                        lyrics_retry_at = None;
                        lyrics_retries = 0;
                        current_lyrics = TrackLyrics::default();
                        lyrics_gen.fetch_add(1, Ordering::SeqCst);
                        lyrics_updated = true;
                    }
                } else {
                    if media.art_key != last_lyrics_key {
                        last_lyrics_key = media.art_key.clone();
                        lyrics_track_seen_at = Instant::now();
                        lyrics_fetched = false;
                        lyrics_fetched_with_duration = false;
                        lyrics_retry_at = None;
                        lyrics_retries = 0;
                        lyrics_gen.fetch_add(1, Ordering::SeqCst);
                        current_lyrics = TrackLyrics {
                            track_key: last_lyrics_key.clone(),
                            loading: true,
                            lines: Arc::new(Vec::new()),
                        };
                        lyrics_updated = true;
                    }

                    let has_dur = media.duration_secs > 5.0;
                    let cache_key = lyrics_cache_key(
                        &media.title,
                        &media.artist,
                        &media.album,
                        media.duration_secs,
                    );
                    let cache_hit = if has_dur {
                        lyrics_cache.get(&cache_key).and_then(|entry| {
                            if !entry.lines.is_empty()
                                || entry.cached_at.elapsed() < Duration::from_secs(90)
                            {
                                Some(Arc::clone(&entry.lines))
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    let should_fetch = if !lyrics_fetched {
                        // Serve cached tracks immediately; debounce fresh remote lookups briefly
                        // so rapid track skips don't spawn HTTP floods or hit LRCLIB rate limits.
                        if cache_hit.is_some() {
                            lyrics_fetched = true;
                            lyrics_fetched_with_duration = has_dur;
                            true
                        } else if (!has_dur && lyrics_track_seen_at.elapsed() < Duration::from_millis(1200))
                            || (has_dur && lyrics_track_seen_at.elapsed() < Duration::from_millis(180))
                        {
                            false
                        } else {
                            lyrics_fetched = true;
                            lyrics_fetched_with_duration = has_dur;
                            true
                        }
                    } else if !lyrics_fetched_with_duration && has_dur {
                        // Re-query once duration arrives if initial lookup ran without duration
                        lyrics_fetched_with_duration = true;
                        lyrics_retry_at = None;
                        lyrics_retries = 0;
                        true
                    } else if lyrics_retry_at.is_some_and(|t| Instant::now() >= t) {
                        lyrics_retry_at = None;
                        true
                    } else {
                        false
                    };

                    if should_fetch {
                        let gen = lyrics_gen.fetch_add(1, Ordering::SeqCst) + 1;

                        if let Some(cached) = cache_hit {
                            if !cached.is_empty() || current_lyrics.lines.is_empty() {
                                current_lyrics = TrackLyrics {
                                    track_key: last_lyrics_key.clone(),
                                    loading: false,
                                    lines: cached,
                                };
                                lyrics_updated = true;
                            }
                        } else {
                            if current_lyrics.lines.is_empty() {
                                current_lyrics = TrackLyrics {
                                    track_key: last_lyrics_key.clone(),
                                    loading: true,
                                    lines: Arc::new(Vec::new()),
                                };
                                lyrics_updated = true;
                            }
                            let slot_c = Arc::clone(&lyrics_slot);
                            let gen_c = Arc::clone(&lyrics_gen);
                            let tx_c = cmd_tx_for_thread.clone();
                            let key_c = last_lyrics_key.clone();
                            let title_c = media.title.clone();
                            let artist_c = media.artist.clone();
                            let album_c = media.album.clone();
                            let app_c = media.app_id.clone();
                            let dur_c = media.duration_secs;
                            thread::spawn(move || {
                                let outcome = fetch_synced_lyrics_outcome(
                                    &title_c, &artist_c, &album_c, dur_c, &app_c,
                                );
                                if gen_c.load(Ordering::SeqCst) == gen {
                                    if let Ok(mut g) = slot_c.lock() {
                                        *g = Some((gen, key_c, cache_key, has_dur, outcome));
                                    }
                                    let _ = tx_c.send(SystemCommand::MediaWake);
                                }
                            });
                        }
                    }
                }

                let pos_sec = media.position_secs.floor() as i64;
                let changed = force_refresh
                    || shortcut_updated
                    || media_wake
                    || do_stats
                    || clip_captured
                    || weather_updated
                    || lyrics_updated
                    || apps_icons_updated
                    || clip_thumbs_updated
                    || wp_thumbs_updated
                    || wp_accent_updated
                    || speed_running
                    || speed_changed
                    || media.active != last_active
                    || media.playing != last_playing
                    || media.art_key != last_media_key
                    || media.art_rev != last_art_rev
                    || pos_sec != last_pos_sec
                    || (media.playback_rate - last_playback_rate).abs() > 0.001
                    || media.timeline_updated_ticks != last_timeline_ticks
                    || (audio.volume - last_vol).abs() > 0.005
                    || audio.muted != last_muted
                    || (is_visible && (is_ui_open || media.playing) && (audio.peak - last_peak).abs() > 0.015)
                    || (audio.mic_volume - last_mic_vol).abs() > 0.005
                    || audio.mic_muted != last_mic_muted
                    || audio.device_name != last_dev_name
                    || audio.mic_device_name != last_mic_name
                    || (is_visible && is_ui_open && audio.mic_available && audio.mic_peak > 0.02);

                last_active = media.active;
                last_playing = media.playing;
                last_media_key = media.art_key.clone();
                last_art_rev = media.art_rev;
                last_pos_sec = pos_sec;
                last_playback_rate = media.playback_rate;
                last_timeline_ticks = media.timeline_updated_ticks;
                last_vol = audio.volume;
                last_muted = audio.muted;
                last_peak = audio.peak;
                last_mic_vol = audio.mic_volume;
                last_mic_muted = audio.mic_muted;
                last_dev_name = audio.device_name.clone();
                last_mic_name = audio.mic_device_name.clone();

                let update_snapshot = changed || do_slow;
                if update_snapshot {
                    if let Ok(mut guard) = snap_clone.lock() {
                        if !do_slow {
                            audio.outputs = std::mem::take(&mut guard.audio.outputs);
                            audio.inputs = std::mem::take(&mut guard.audio.inputs);
                        }
                        guard.media = media;
                        guard.lyrics = current_lyrics.clone();
                        guard.audio = audio;
                        guard.controls = last_controls.clone();
                        guard.power = last_power.clone();
                        guard.stats = last_stats.clone();
                        if agent_updated {
                            guard.agents = Arc::new(last_agents.clone());
                        }
                        if wp_accent_updated {
                            guard.wallpapers = Arc::new(wp_catalog.items.clone());
                            guard.active_wallpaper_accent = active_wp_accent;
                        }
                    }
                }

                if changed {
                    let target = HWND(hwnd_raw as *mut _);
                    let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
                }
            }

            set_keep_awake(false, false);
            if com_initialized {
                CoUninitialize();
            }
        });

        Self {
            snapshot,
            tx,
            window_visible,
            active_ui,
            stats_active,
            apps_active,
            wallpaper_active,
            clipboard_active,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_cmd(
        cmd: SystemCommand,
        media: &mut MediaController,
        controls: &mut ControlsSnapshot,
        stats_sort: &mut StatsSort,
        speed_test: &SpeedTestHandle,
        clip_store: &mut ClipboardStore,
        clipboard_enabled: &mut bool,
        lyrics_enabled: &mut bool,
        live_agents_enabled: &mut bool,
        last_agent_poll: &mut Instant,
        last_agents: &mut crate::sys::agents::AgentDiscoverySnapshot,
        today_store: &mut TodayStore,
        weather_source: &mut WeatherSource,
        apps_catalog: &mut AppsCatalog,
        wp_catalog: &mut WallpaperCatalog,
        last_wp_fp: &mut String,
        active_wp_accent: &mut Option<RgbColor>,
        shelf_store: &mut ShelfStore,
        self_tx: &mpsc::Sender<SystemCommand>,
        weather_slot: &WeatherSlot,
        weather_inflight: &Arc<AtomicBool>,
        weather_gen: &Arc<AtomicU64>,
        wifi_scan_gen: &Arc<AtomicU64>,
        bt_scan_gen: &Arc<AtomicU64>,
        wifi_op_busy: &Arc<AtomicBool>,
        bt_op_busy: &Arc<AtomicBool>,
        city_search_gen: &Arc<AtomicU64>,
        last_weather_fetch: &mut Instant,
        last_manual_weather_refresh: &mut Option<Instant>,
        snap: &Arc<Mutex<LiveSnapshot>>,
        hwnd_raw: isize,
    ) {
        match cmd {
            SystemCommand::MediaPlayPause => media.toggle_play_pause(),
            SystemCommand::MediaNext => media.next_track(),
            SystemCommand::MediaPrev => media.previous_track(),
            SystemCommand::MediaSeek(secs) => {
                let _ = media.seek_to(secs);
            }
            SystemCommand::SetVolume(v) => {
                set_master_volume(v);
                if let Ok(mut g) = snap.lock() {
                    g.audio.volume = v.clamp(0.0, 1.0);
                    if v > 0.01 {
                        g.audio.muted = false;
                    }
                }
            }
            SystemCommand::ToggleMute => {
                if let Some(m) = toggle_mute() {
                    if let Ok(mut g) = snap.lock() {
                        g.audio.muted = m;
                    }
                } else {
                    publish_notice(snap, hwnd_raw, "Could not change audio mute state.", true);
                }
            }
            SystemCommand::SetMicVolume(v) => {
                set_mic_volume(v);
                if let Ok(mut g) = snap.lock() {
                    g.audio.mic_volume = v.clamp(0.0, 1.0);
                    if v > 0.01 {
                        g.audio.mic_muted = false;
                    }
                }
            }
            SystemCommand::ToggleMicMute => {
                if let Some(m) = toggle_mic_mute() {
                    if let Ok(mut g) = snap.lock() {
                        g.audio.mic_muted = m;
                    }
                } else {
                    publish_notice(snap, hwnd_raw, "Could not change microphone mute state.", true);
                }
            }
            SystemCommand::RefreshAudioDevices => {
                if let Ok(mut g) = snap.lock() {
                    g.picker_scanning = false;
                }
            }
            SystemCommand::SetDefaultAudioOutput(id) => {
                if !set_default_audio_device(&id) {
                    publish_notice(snap, hwnd_raw, "Could not switch audio output device.", true);
                }
            }
            SystemCommand::SetDefaultAudioInput(id) => {
                if !set_default_audio_device(&id) {
                    publish_notice(snap, hwnd_raw, "Could not switch microphone input device.", true);
                }
            }
            SystemCommand::OpenSoundSettings => unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    w!("ms-settings:sound"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            },
            SystemCommand::ToggleWifi => {
                if wifi_op_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    return;
                }
                let busy = Arc::clone(wifi_op_busy);
                let scan_gen = Arc::clone(wifi_scan_gen);
                let snap_c = Arc::clone(snap);
                let tx_c = self_tx.clone();
                spawn_radio_task("kaze-wifi", move || {
                    match toggle_radio(RadioKind::WiFi) {
                        Ok(on) => {
                            let gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                            let nets = if on {
                                scan_wifi_networks(true)
                            } else {
                                Vec::new()
                            };
                            if let Ok(mut g) = snap_c.lock() {
                                g.controls.wifi_on = Some(on);
                                if scan_gen.load(Ordering::SeqCst) == gen {
                                    g.wifi_networks = Arc::new(nets);
                                }
                            }
                            let _ = tx_c.send(SystemCommand::RadioStateUpdated {
                                is_wifi: true,
                                on,
                            });
                        }
                        Err(err) => {
                            publish_notice(&snap_c, hwnd_raw, err, true);
                        }
                    }
                    busy.store(false, Ordering::SeqCst);
                });
            }
            SystemCommand::ToggleBluetooth => {
                if bt_op_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    return;
                }
                let busy = Arc::clone(bt_op_busy);
                let scan_gen = Arc::clone(bt_scan_gen);
                let snap_c = Arc::clone(snap);
                let tx_c = self_tx.clone();
                spawn_radio_task("kaze-bt", move || {
                    match toggle_radio(RadioKind::Bluetooth) {
                        Ok(on) => {
                            let gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                            let devs = if on {
                                scan_bluetooth_devices(false)
                            } else {
                                Vec::new()
                            };
                            if let Ok(mut g) = snap_c.lock() {
                                g.controls.bluetooth_on = Some(on);
                                if scan_gen.load(Ordering::SeqCst) == gen {
                                    g.bt_devices = Arc::new(devs);
                                }
                            }
                            let _ = tx_c.send(SystemCommand::RadioStateUpdated {
                                is_wifi: false,
                                on,
                            });
                        }
                        Err(err) => {
                            publish_notice(&snap_c, hwnd_raw, err, true);
                        }
                    }
                    busy.store(false, Ordering::SeqCst);
                });
            }
            SystemCommand::ToggleNightLight => {
                controls.night_light_on = toggle_night_light();
            }
            SystemCommand::ToggleDarkMode => {
                controls.dark_mode_on = toggle_dark_mode();
            }
            SystemCommand::ToggleKeepAwake => {
                let enable = !controls.keep_awake_on;
                if set_keep_awake(enable, false) {
                    controls.keep_awake_on = enable;
                    controls.keep_screen_on = false;
                }
            }
            SystemCommand::ToggleKeepScreenOn => {
                let enable = !controls.keep_screen_on;
                if controls.keep_awake_on && set_keep_awake(true, enable) {
                    controls.keep_screen_on = enable;
                }
            }
            SystemCommand::SetBrightness(b) => {
                set_brightness(b);
                controls.brightness = Some(b.min(100));
            }
            SystemCommand::ApplyShortcutLevels(pending) => {
                let batch = pending.lock().map(|mut pending| std::mem::take(&mut *pending)).unwrap_or_default();
                if let Some(request) = batch.volume {
                    let applied = set_master_volume(request.percent as f32 / 100.0);
                    if let Ok(mut guard) = snap.lock() {
                        guard.shortcut_volume = LevelResult { sequence: request.sequence, applied };
                        if applied {
                            guard.audio.volume = request.percent as f32 / 100.0;
                            if request.percent > 1 { guard.audio.muted = false; }
                        }
                    }
                }
                if let Some(request) = batch.brightness {
                    let applied = request.monitor.is_some_and(|(raw, primary)| {
                        let applied = set_brightness_for_monitor(raw, primary, request.percent);
                        if brightness_target_matches(raw, primary) {
                            controls.brightness = if applied { Some(request.percent) } else { read_brightness() };
                        }
                        applied
                    });
                    if let Ok(mut guard) = snap.lock() {
                        guard.shortcut_brightness = LevelResult { sequence: request.sequence, applied };
                        if request.monitor == guard.brightness_target { guard.controls.brightness = controls.brightness; }
                    }
                }
            }
            SystemCommand::SetTargetMonitor {
                hmon_raw,
                is_primary,
            } => {
                set_target_brightness_monitor(hmon_raw, is_primary);
                controls.brightness = read_brightness();
                if let Ok(mut guard) = snap.lock() {
                    guard.brightness_target = Some((hmon_raw, is_primary));
                    guard.controls.brightness = controls.brightness;
                }
            }
            SystemCommand::ProbeBrightnessMonitors(candidates) => {
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-bri-probe", move || {
                    let supported: Vec<String> = candidates
                        .into_iter()
                        .filter_map(|(dev, hmon_raw, is_primary)| {
                            if monitor_supports_brightness(hmon_raw, is_primary) {
                                Some(dev)
                            } else {
                                None
                            }
                        })
                        .collect();
                    if let Ok(mut g) = snap_c.lock() {
                        g.brightness_monitors = Arc::new(supported);
                    }
                    let target = HWND(hwnd_raw as *mut _);
                    unsafe {
                        let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
                    }
                });
            }
            SystemCommand::ScanWifi(rescan) => {
                let gen = wifi_scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let scan_gen = Arc::clone(wifi_scan_gen);
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-wifi", move || {
                    let nets = scan_wifi_networks(rescan);
                    if scan_gen.load(Ordering::SeqCst) == gen {
                        if let Ok(mut g) = snap_c.lock() {
                            g.wifi_networks = Arc::new(nets);
                            g.picker_scanning = false;
                        }
                        let target = HWND(hwnd_raw as *mut _);
                        unsafe {
                            let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
                        }
                    }
                });
            }
            SystemCommand::ConnectWifi {
                ssid,
                profile,
                has_profile,
                auth_algorithm,
                cipher_algorithm,
                password,
            } => {
                let target_key = format!("wifi:{ssid}");
                if wifi_op_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    publish_picker_feedback(
                        snap,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key,
                            message: "Another Wi-Fi operation is already running.".to_string(),
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: false,
                        },
                    );
                    return;
                }
                let busy = Arc::clone(wifi_op_busy);
                let scan_gen = Arc::clone(wifi_scan_gen);
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-wifi", move || {
                    publish_picker_feedback(
                        &snap_c,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key.clone(),
                            message: format!("Connecting to {ssid}..."),
                            status: PickerFeedbackStatus::Working,
                            allow_settings_fallback: false,
                        },
                    );
                    let result = connect_wifi_network(
                        &ssid,
                        &profile,
                        has_profile,
                        auth_algorithm,
                        cipher_algorithm,
                        password.as_str(),
                    );
                    let gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    let nets = scan_wifi_networks(false);
                    if let Ok(mut g) = snap_c.lock() {
                        if scan_gen.load(Ordering::SeqCst) == gen {
                            g.wifi_networks = Arc::new(nets);
                        }
                        g.picker_scanning = false;
                    }
                    let feedback = match result {
                        Ok(()) => PickerFeedback {
                            target: target_key,
                            message: format!("Connected to {ssid}."),
                            status: PickerFeedbackStatus::Success,
                            allow_settings_fallback: false,
                        },
                        Err(error) => PickerFeedback {
                            target: target_key,
                            message: error,
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: true,
                        },
                    };
                    publish_picker_feedback(&snap_c, hwnd_raw, feedback);
                    busy.store(false, Ordering::SeqCst);
                });
            }
            SystemCommand::ScanBluetooth(inquiry) => {
                let gen = bt_scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let scan_gen = Arc::clone(bt_scan_gen);
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-bt", move || {
                    let devs = scan_bluetooth_devices(inquiry);
                    if scan_gen.load(Ordering::SeqCst) == gen {
                        if let Ok(mut g) = snap_c.lock() {
                            g.bt_devices = Arc::new(devs);
                            g.picker_scanning = false;
                        }
                        let target = HWND(hwnd_raw as *mut _);
                        unsafe {
                            let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
                        }
                    }
                });
            }
            SystemCommand::PairBluetoothDevice { address } => {
                let target_key = format!("bluetooth:{address:016X}");
                if bt_op_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    publish_picker_feedback(
                        snap,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key,
                            message: "Another Bluetooth operation is already running.".to_string(),
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: false,
                        },
                    );
                    return;
                }
                let busy = Arc::clone(bt_op_busy);
                let scan_gen = Arc::clone(bt_scan_gen);
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-bt", move || {
                    publish_picker_feedback(
                        &snap_c,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key.clone(),
                            message: "Pairing device...".to_string(),
                            status: PickerFeedbackStatus::Working,
                            allow_settings_fallback: false,
                        },
                    );
                    let mut result = pair_bluetooth_device(address);
                    if result.is_ok() {
                        let deadline = Instant::now() + Duration::from_secs(8);
                        loop {
                            let devices = scan_bluetooth_devices(false);
                            if devices
                                .iter()
                                .any(|device| device.address == address && device.paired)
                            {
                                break;
                            }
                            if Instant::now() >= deadline {
                                result = Err(
                                    "Windows completed pairing but has not reported the device yet."
                                        .to_string(),
                                );
                                break;
                            }
                            thread::sleep(Duration::from_millis(300));
                        }
                    }
                    let gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    let devs = scan_bluetooth_devices(false);
                    if let Ok(mut g) = snap_c.lock() {
                        if scan_gen.load(Ordering::SeqCst) == gen {
                            g.bt_devices = Arc::new(devs);
                        }
                    }
                    let feedback = match result {
                        Ok(()) => PickerFeedback {
                            target: target_key,
                            message: "Device paired. You can connect now.".to_string(),
                            status: PickerFeedbackStatus::Success,
                            allow_settings_fallback: false,
                        },
                        Err(error) => PickerFeedback {
                            target: target_key,
                            message: error,
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: true,
                        },
                    };
                    publish_picker_feedback(&snap_c, hwnd_raw, feedback);
                    busy.store(false, Ordering::SeqCst);
                });
            }
            SystemCommand::ToggleBluetoothDevice { address, connected } => {
                let target_key = format!("bluetooth:{address:016X}");
                if bt_op_busy
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    publish_picker_feedback(
                        snap,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key,
                            message: "Another Bluetooth operation is already running.".to_string(),
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: false,
                        },
                    );
                    return;
                }
                let busy = Arc::clone(bt_op_busy);
                let scan_gen = Arc::clone(bt_scan_gen);
                let snap_c = Arc::clone(snap);
                spawn_radio_task("kaze-bt", move || {
                    let action_label = if connected {
                        "Disconnecting"
                    } else {
                        "Connecting"
                    };
                    publish_picker_feedback(
                        &snap_c,
                        hwnd_raw,
                        PickerFeedback {
                            target: target_key.clone(),
                            message: format!("{action_label} device..."),
                            status: PickerFeedbackStatus::Working,
                            allow_settings_fallback: false,
                        },
                    );
                    let mut result = toggle_bluetooth_device(address, connected);
                    let expected_connected = !connected;
                    let deadline = Instant::now() + Duration::from_secs(8);
                    let mut devs = scan_bluetooth_devices(false);
                    if result.is_ok() {
                        loop {
                            if devs.iter().any(|device| {
                                device.address == address && device.connected == expected_connected
                            }) {
                                break;
                            }
                            if Instant::now() >= deadline {
                                result =
                                    Err("Windows did not confirm the connection change.".into());
                                break;
                            }
                            thread::sleep(Duration::from_millis(300));
                            devs = scan_bluetooth_devices(false);
                        }
                    }
                    let gen = scan_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Ok(mut g) = snap_c.lock() {
                        if scan_gen.load(Ordering::SeqCst) == gen {
                            g.bt_devices = Arc::new(devs);
                        }
                    }
                    let feedback = match result {
                        Ok(()) if expected_connected => PickerFeedback {
                            target: target_key,
                            message: "Device connected.".to_string(),
                            status: PickerFeedbackStatus::Success,
                            allow_settings_fallback: false,
                        },
                        Ok(()) => PickerFeedback {
                            target: target_key,
                            message: "Device disconnected.".to_string(),
                            status: PickerFeedbackStatus::Success,
                            allow_settings_fallback: false,
                        },
                        Err(error) => PickerFeedback {
                            target: target_key,
                            message: error,
                            status: PickerFeedbackStatus::Error,
                            allow_settings_fallback: true,
                        },
                    };
                    publish_picker_feedback(&snap_c, hwnd_raw, feedback);
                    busy.store(false, Ordering::SeqCst);
                });
            }
            SystemCommand::OpenWifiSettings => unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    w!("ms-settings:network-wifi"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            },
            SystemCommand::OpenBluetoothSettings => unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    w!("ms-settings:bluetooth"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            },
            SystemCommand::ExecutePower(action) => {
                // Brief yield so the collapse frame renders cleanly before Lock/Sleep
                std::thread::sleep(Duration::from_millis(80));
                execute_power_action(action);
            }
            SystemCommand::SetStatsSort(sort) => {
                *stats_sort = sort;
            }
            SystemCommand::ToggleSpeedTest => {
                if speed_test.is_running() {
                    speed_test.stop();
                } else {
                    speed_test.start();
                }
            }
            SystemCommand::CaptureClipboard => {
                if *clipboard_enabled && clip_store.capture_from_system() {
                    if let Ok(mut g) = snap.lock() {
                        g.clipboard = Arc::new(clip_store.snapshot_entries());
                    }
                }
            }
            SystemCommand::SetClipboardEnabled(enabled) => {
                if enabled && !*clipboard_enabled {
                    clip_store.sync_sequence();
                }
                *clipboard_enabled = enabled;
            }
            SystemCommand::SetLyricsEnabled(enabled) => {
                *lyrics_enabled = enabled;
            }
            SystemCommand::SetLiveAgentsEnabled(enabled) => {
                *live_agents_enabled = enabled;
                if enabled {
                    *last_agent_poll = Instant::now() - Duration::from_secs(20);
                } else {
                    *last_agents = crate::sys::agents::AgentDiscoverySnapshot::default();
                    if let Ok(mut g) = snap.lock() {
                        g.agents = Arc::new(last_agents.clone());
                    }
                }
            }
            SystemCommand::CopyClip(id) => {
                let copied = clip_store.copy_to_system(id);
                if copied {
                    if let Ok(mut g) = snap.lock() {
                        g.clipboard = Arc::new(clip_store.snapshot_entries());
                    }
                }
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut _),
                        WM_CLIP_COPY_RESULT,
                        WPARAM(id as usize),
                        LPARAM(if copied { 1 } else { 0 }),
                    );
                }
            }
            SystemCommand::TogglePinClip(id) => {
                if clip_store.toggle_pin(id) {
                    if let Ok(mut g) = snap.lock() {
                        g.clipboard = Arc::new(clip_store.snapshot_entries());
                    }
                }
            }
            SystemCommand::DeleteClip(id) => {
                if clip_store.delete_entry(id) {
                    if let Ok(mut g) = snap.lock() {
                        g.clipboard = Arc::new(clip_store.snapshot_entries());
                    }
                }
            }
            SystemCommand::ClearUnpinnedClips => {
                clip_store.clear_unpinned();
                if let Ok(mut g) = snap.lock() {
                    g.clipboard = Arc::new(clip_store.snapshot_entries());
                }
            }
            SystemCommand::AddTodo(text) => {
                today_store.add_todo(text);
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::ToggleTodo(id) => {
                today_store.toggle_todo(id);
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::DeleteTodo(id) => {
                today_store.delete_todo(id);
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::ClearDoneTodos => {
                today_store.clear_done();
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::ToggleTempUnit => {
                today_store.toggle_unit();
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::RefreshWeather => {
                if !weather_source.cache_key().is_empty() {
                    let cooled_down = last_manual_weather_refresh
                        .map(|t| t.elapsed() >= Duration::from_secs(5))
                        .unwrap_or(true);
                    if cooled_down {
                        *last_manual_weather_refresh = Some(Instant::now());
                        *last_weather_fetch = Instant::now();
                        spawn_weather_fetch(
                            weather_source,
                            weather_slot,
                            weather_inflight,
                            weather_gen,
                            today_store,
                        );
                        if let Ok(mut g) = snap.lock() {
                            g.today = today_store.snapshot();
                        }
                    }
                }
            }
            SystemCommand::SetWeatherSource(next_source) => {
                *weather_source = next_source;
                weather_gen.fetch_add(1, Ordering::SeqCst);
                weather_inflight.store(false, Ordering::SeqCst);
                *last_manual_weather_refresh = None;
                let key = weather_source.cache_key();
                if key.is_empty() {
                    today_store.clear_weather();
                } else if today_store.cached_source_key != key || !today_store.is_weather_fresh(&key) {
                    if today_store.cached_source_key != key {
                        today_store.clear_weather();
                    }
                    *last_weather_fetch = Instant::now();
                    spawn_weather_fetch(
                        weather_source,
                        weather_slot,
                        weather_inflight,
                        weather_gen,
                        today_store,
                    );
                }
                if let Ok(mut g) = snap.lock() {
                    g.today = today_store.snapshot();
                }
            }
            SystemCommand::SearchCities(query) => {
                let gen = city_search_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let gen_c = Arc::clone(city_search_gen);
                let snap_c = Arc::clone(snap);
                let q = query.trim().to_string();
                let _ = thread::Builder::new().name("kaze-geo".into()).spawn(move || {
                    let res = search_cities(&q);
                    if gen_c.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Ok(mut g) = snap_c.lock() {
                        match res {
                            Ok(list) => {
                                g.city_search = CitySearchResult {
                                    query: q,
                                    seq: gen,
                                    results: Arc::new(list),
                                    error: None,
                                };
                            }
                            Err(err) => {
                                g.city_search = CitySearchResult {
                                    query: q,
                                    seq: gen,
                                    results: Arc::new(Vec::new()),
                                    error: Some(err),
                                };
                            }
                        }
                    }
                    unsafe {
                        let target = HWND(hwnd_raw as *mut _);
                        let _ = PostMessageW(target, WM_SYSTEM_UPDATE, WPARAM(0), LPARAM(0));
                    }
                });
            }
            SystemCommand::RefreshApps => {
                apps_catalog.scan_start_menu();
                let _ = apps_catalog.extract_next_batch(16);
                if let Ok(mut g) = snap.lock() {
                    g.apps = Arc::new(apps_catalog.items.clone());
                }
            }
            SystemCommand::LaunchApp(id) => {
                apps_catalog.launch(id);
            }
            SystemCommand::RefreshWallpapers => {
                wp_catalog.scan();
                let _ = wp_catalog.extract_next_batch(6);
                *last_wp_fp = String::new();
                let _ = sync_active_wallpaper_accent(wp_catalog, last_wp_fp, active_wp_accent);
                if let Ok(mut g) = snap.lock() {
                    g.wallpapers = Arc::new(wp_catalog.items.clone());
                    g.active_wallpaper_accent = *active_wp_accent;
                }
            }
            SystemCommand::RefreshActiveWallpaper => {
                *last_wp_fp = String::new();
                if sync_active_wallpaper_accent(wp_catalog, last_wp_fp, active_wp_accent) {
                    if let Ok(mut g) = snap.lock() {
                        g.wallpapers = Arc::new(wp_catalog.items.clone());
                        g.active_wallpaper_accent = *active_wp_accent;
                    }
                }
            }
            SystemCommand::SetWallpaper(id) => {
                if wp_catalog.set_wallpaper(id) {
                    let selected_path = wp_catalog
                        .items
                        .iter()
                        .find(|w| w.id == id)
                        .map(|w| w.path.clone());
                    let next_accent = wp_catalog
                        .items
                        .iter()
                        .find(|w| w.id == id)
                        .and_then(|w| w.thumb.as_deref())
                        .and_then(extract_average_accent)
                        .or_else(|| {
                            selected_path
                                .as_deref()
                                .and_then(decode_active_wallpaper_thumb)
                                .as_ref()
                                .and_then(extract_average_accent)
                        });
                    *active_wp_accent = next_accent;
                    *last_wp_fp = read_current_wallpaper()
                        .map(|p| current_wallpaper_fingerprint(&p))
                        .unwrap_or_default();
                    if let Ok(mut g) = snap.lock() {
                        g.wallpapers = Arc::new(wp_catalog.items.clone());
                        g.active_wallpaper_accent = *active_wp_accent;
                    }
                }
            }
            SystemCommand::PickWallpaperFolder => {
                let tx_c = self_tx.clone();
                thread::spawn(move || unsafe {
                    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                    if let Some(folder) = pick_folder_dialog() {
                        let _ = tx_c.send(SystemCommand::SetWallpaperFolder(folder));
                    }
                    if initialized {
                        CoUninitialize();
                    }
                });
            }
            SystemCommand::SetWallpaperFolder(folder) => {
                wp_catalog.set_custom_folder(folder);
                let _ = wp_catalog.extract_next_batch(6);
                if let Ok(mut g) = snap.lock() {
                    g.wallpapers = Arc::new(wp_catalog.items.clone());
                }
            }
            SystemCommand::AddWallpaperPaths(paths) => {
                let (added, unsupported) = wp_catalog.add_paths(paths);
                if added > 0 {
                    let _ = wp_catalog.extract_next_batch(6);
                    if let Ok(mut g) = snap.lock() {
                        g.wallpapers = Arc::new(wp_catalog.items.clone());
                    }
                }
                match (added, unsupported) {
                    (0, u) if u > 0 => {
                        publish_notice(
                            snap,
                            hwnd_raw,
                            "Not supported for wallpaper",
                            true,
                        );
                    }
                    (a, 0) if a == 1 => {
                        publish_notice(snap, hwnd_raw, "Added 1 wallpaper", false);
                    }
                    (a, 0) if a > 1 => {
                        publish_notice(snap, hwnd_raw, format!("Added {} wallpapers", a), false);
                    }
                    (a, u) if a > 0 && u > 0 => {
                        publish_notice(
                            snap,
                            hwnd_raw,
                            format!(
                                "Added {} wallpaper{} · {} not supported for wallpaper",
                                a,
                                if a == 1 { "" } else { "s" },
                                u
                            ),
                            false,
                        );
                    }
                    _ => {}
                }
            }
            SystemCommand::PickWallpaperFiles => {
                let tx_c = self_tx.clone();
                thread::spawn(move || unsafe {
                    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                    let paths = pick_wallpaper_files_dialog();
                    if !paths.is_empty() {
                        let _ = tx_c.send(SystemCommand::AddWallpaperPaths(paths));
                    }
                    if initialized {
                        CoUninitialize();
                    }
                });
            }
            SystemCommand::DeleteWallpapers(ids) => {
                let removed = wp_catalog.remove_from_list(&ids);
                if removed > 0 {
                    if let Ok(mut g) = snap.lock() {
                        g.wallpapers = Arc::new(wp_catalog.items.clone());
                    }
                    let msg = if removed == 1 {
                        "Removed 1 wallpaper from list".to_string()
                    } else {
                        format!("Removed {} wallpapers from list", removed)
                    };
                    publish_notice(snap, hwnd_raw, msg, false);
                }
            }
            SystemCommand::AddShelfPaths(paths) => {
                if shelf_store.add_paths(paths, true) {
                    if let Ok(mut g) = snap.lock() {
                        g.shelf = Arc::new(shelf_store.items.clone());
                    }
                }
            }
            SystemCommand::RemoveShelfItem(id) => {
                if shelf_store.remove(id) {
                    if let Ok(mut g) = snap.lock() {
                        g.shelf = Arc::new(shelf_store.items.clone());
                    }
                }
            }
            SystemCommand::ClearShelf => {
                shelf_store.clear();
                if let Ok(mut g) = snap.lock() {
                    g.shelf = Arc::new(shelf_store.items.clone());
                }
            }
            SystemCommand::PickShelfFiles => {
                let tx_c = self_tx.clone();
                thread::spawn(move || unsafe {
                    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                    let files = pick_shelf_files_dialog();
                    if !files.is_empty() {
                        let _ = tx_c.send(SystemCommand::AddShelfPaths(files));
                    }
                    if initialized {
                        CoUninitialize();
                    }
                });
            }
            SystemCommand::RadioStateUpdated { is_wifi, on } => {
                if is_wifi {
                    controls.wifi_on = Some(on);
                } else {
                    controls.bluetooth_on = Some(on);
                }
            }
            SystemCommand::RefreshNow | SystemCommand::MediaWake => {}
        }
    }
}

fn sync_active_wallpaper_accent(
    wp_catalog: &mut WallpaperCatalog,
    last_wp_fp: &mut String,
    active_wp_accent: &mut Option<RgbColor>,
) -> bool {
    let Some(path) = read_current_wallpaper() else {
        if last_wp_fp.is_empty() && active_wp_accent.is_none() {
            return false;
        }
        last_wp_fp.clear();
        *active_wp_accent = None;
        for item in &mut wp_catalog.items {
            item.is_active = false;
        }
        return true;
    };

    let fp = current_wallpaper_fingerprint(&path);
    if fp == *last_wp_fp {
        return false;
    }
    *last_wp_fp = fp;

    let mut cached_thumb = None;
    for item in &mut wp_catalog.items {
        let is_match = item.path.eq_ignore_ascii_case(&path);
        item.is_active = is_match;
        if is_match && cached_thumb.is_none() {
            cached_thumb = item.thumb.as_ref();
        }
    }

    *active_wp_accent = if let Some(t) = cached_thumb {
        extract_average_accent(t)
    } else {
        decode_active_wallpaper_thumb(&path)
            .as_ref()
            .and_then(extract_average_accent)
    };
    true
}

fn spawn_weather_fetch(
    source: &WeatherSource,
    slot: &WeatherSlot,
    inflight: &Arc<AtomicBool>,
    gen_counter: &Arc<AtomicU64>,
    today_store: &mut TodayStore,
) {
    let key = source.cache_key();
    if key.is_empty() {
        return;
    }
    if inflight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let gen = gen_counter.load(Ordering::SeqCst);
    let cached_coords = today_store.cached_coords_for(&key);
    today_store.weather.loading = true;
    today_store.weather.error = None;
    let source_c = source.clone();
    let slot_c = Arc::clone(slot);
    let inflight_c = Arc::clone(inflight);
    let gen_c = Arc::clone(gen_counter);
    thread::spawn(move || {
        let res = fetch_live_weather(&source_c, cached_coords);
        if gen_c.load(Ordering::SeqCst) == gen {
            if let Ok(mut guard) = slot_c.lock() {
                *guard = Some((gen, res));
            }
            inflight_c.store(false, Ordering::SeqCst);
        }
    });
}

fn insert_lyrics_cache(
    cache: &mut HashMap<String, LyricsCacheEntry>,
    key: String,
    lines: Arc<Vec<LyricLine>>,
) {
    if cache.len() >= 64 && !cache.contains_key(&key) {
        if let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, entry)| entry.cached_at)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest);
        }
    }
    cache.insert(
        key,
        LyricsCacheEntry {
            lines,
            cached_at: Instant::now(),
        },
    );
}

fn lyrics_cache_key(title: &str, artist: &str, album: &str, duration_secs: f64) -> String {
    let dur_bucket = if duration_secs > 5.0 {
        duration_secs.round() as u64
    } else {
        0
    };
    format!(
        "{}|{}|{}|{}",
        title.trim().to_lowercase(),
        artist.trim().to_lowercase(),
        album.trim().to_lowercase(),
        dur_bucket
    )
}

#[cfg(test)]
mod tests {
    use super::{
        LyricsCacheEntry, SystemCommand, command_forces_refresh, insert_lyrics_cache,
        lyrics_cache_key,
    };
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn slider_and_media_wake_commands_do_not_force_slow_refresh() {
        assert!(!command_forces_refresh(&SystemCommand::MediaWake));
        assert!(!command_forces_refresh(&SystemCommand::SetVolume(0.5)));
        assert!(!command_forces_refresh(&SystemCommand::SetMicVolume(0.5)));
        assert!(!command_forces_refresh(&SystemCommand::SetBrightness(50)));
        assert!(command_forces_refresh(&SystemCommand::ToggleMute));
        assert!(command_forces_refresh(&SystemCommand::RefreshNow));
    }

    #[test]
    fn lyrics_cache_key_separates_duration_and_album() {
        let album_ver = lyrics_cache_key("Song", "Artist", "Album A", 200.2);
        let mv_ver = lyrics_cache_key("Song", "Artist", "Album A", 214.0);
        let other_alb = lyrics_cache_key("Song", "Artist", "Album B", 200.2);
        assert_ne!(album_ver, mv_ver);
        assert_ne!(album_ver, other_alb);
        assert_eq!(
            lyrics_cache_key(" Song ", "Artist", "", 0.0),
            "song|artist||0"
        );
    }

    #[test]
    fn insert_lyrics_cache_evicts_only_oldest_entry_when_full() {
        let base = Instant::now();
        let mut cache = HashMap::new();
        for i in 0..64u64 {
            cache.insert(
                format!("track-{i}"),
                LyricsCacheEntry {
                    lines: Arc::new(Vec::new()),
                    cached_at: base + Duration::from_millis(i),
                },
            );
        }
        insert_lyrics_cache(&mut cache, "track-64".to_string(), Arc::new(Vec::new()));
        assert_eq!(cache.len(), 64);
        assert!(!cache.contains_key("track-0"));
        assert!(cache.contains_key("track-1"));
        assert!(cache.contains_key("track-64"));

        // Updating an existing key at capacity does not evict another entry.
        insert_lyrics_cache(&mut cache, "track-1".to_string(), Arc::new(Vec::new()));
        assert_eq!(cache.len(), 64);
        assert!(cache.contains_key("track-2"));
        assert!(cache.contains_key("track-64"));
    }
}
