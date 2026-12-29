#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod render;
mod state;
mod sys;
mod theme;

#[cfg(any(test, feature = "motion-preview"))]
mod motion_preview;

#[cfg(feature = "demo-render")]
mod demo_render;

use crate::config::{AppConfig, LyricsLayout, MonitorMode, RgbColor, VisibilityMode};
use crate::render::GlassRenderer;
use crate::state::{
    ActiveDrag, AppState, CompactPage, ControlsSubView, HitAction, SettingsSection, TabId,
    TodaySubView, FEEDBACK_LIMIT,
};
use crate::sys::adjustment::{AdjustmentDispatch, AdjustmentKind};
use crate::sys::touchpad::TouchpadInput;
use crate::sys::fullscreen::{
    cursor_monitor, device_name_for_hmon, foreground_monitor, hmon_for_device,
    is_cursor_in_top_trigger, is_fullscreen_app_active, list_monitors, next_monitor_after,
    resolve_target_monitor,
};
use crate::sys::lyrics::LyricOffsetStore;
use crate::sys::power::read_power_status;
use crate::sys::shelf::{
    start_ole_drag_out, KazeDropTarget, WM_SHELF_DRAG_LEAVE, WM_SHELF_DRAG_OVER,
    WM_SHELF_DROPPED,
};
use crate::sys::spectrum::AudioSpectrum;
use crate::sys::startup::sync_startup_registration;
use crate::sys::tray::{
    taskbar_created_message, TrayIcon, CMD_MON_FOLLOW, CMD_MON_PIN_BASE, CMD_MON_PRIMARY,
    CMD_OPEN_SETTINGS, CMD_QUIT, CMD_RESET_POSITION, CMD_TOGGLE_EXPAND, CMD_TOGGLE_STARTUP,
    CMD_VIS_ALWAYS, CMD_VIS_AUTOHIDE, CMD_VIS_SMART, WM_TRAY_ICON,
};
use crate::sys::feedback::{
    self, FeedbackStatus, WM_FEEDBACK_REPLIES, WM_FEEDBACK_RESULT, WM_VERSION_PING_DONE,
};
use crate::sys::ipc::{self, IpcBridge, IpcCommand, WM_LIVE_IPC};
use crate::sys::updater::{UpdateService, UpdateStatus, WM_UPDATE_STATE};
use crate::sys::today::WeatherSource;
use crate::sys::worker::{
    PickerFeedback, PickerFeedbackStatus, SecretString, SystemCommand, SystemWorker,
    WM_CLIP_COPY_RESULT, WM_SYSTEM_UPDATE,
};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, ScreenToClient, HMONITOR, PAINTSTRUCT};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    IDropTarget, OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowLongW, GetWindowThreadProcessId, KillTimer,
    LoadCursorW, LoadImageW, PeekMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongW, SetWindowPos, ShowWindow,
    TranslateMessage, GWL_EXSTYLE, HICON, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IMAGE_ICON,
    LR_DEFAULTCOLOR, LR_SHARED, LWA_ALPHA, MSG, PM_REMOVE, SPI_SETDESKWALLPAPER, SW_HIDE,
    SW_SHOWNA, SWP_NOACTIVATE, WM_CHAR, WM_CREATE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_INPUT, WM_INPUT_DEVICE_CHANGE, WM_QUIT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE,
};
use windows::core::{w, PCWSTR};

const TIMER_ANIM: usize = 1;
const TIMER_MONITOR: usize = 2;
const TIMER_CARET: usize = 3;
const HOTKEY_TOGGLE_ID: i32 = 1;
const HOTKEY_CYCLE_MONITOR_ID: i32 = 2;
const LEVEL_HOTKEYS: [(i32, u32, AdjustmentKind, i32); 4] = [
    (3, 0x26, AdjustmentKind::Volume, 5),
    (4, 0x28, AdjustmentKind::Volume, -5),
    (5, 0x27, AdjustmentKind::Brightness, 5),
    (6, 0x25, AdjustmentKind::Brightness, -5),
];
const WM_HOTKEY: u32 = 0x0312;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_CANCELMODE: u32 = 0x001F;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

struct WheelSwipeGate {
    accum: f32,
    locked: bool,
    last_dir: i8,
    last_event: Option<Instant>,
}

impl WheelSwipeGate {
    const fn new() -> Self {
        Self {
            accum: 0.0,
            locked: false,
            last_dir: 0,
            last_event: None,
        }
    }

    fn reset(&mut self) {
        self.accum = 0.0;
        self.locked = false;
        self.last_dir = 0;
        self.last_event = None;
    }

    /// Returns `Some(1)` or `Some(-1)` at most once per continuous swipe gesture
    /// (including touchpad inertia tails). Unlocks only after an idle gap or a
    /// deliberate opposite-direction swipe.
    fn feed(&mut self, delta: f32, now: Instant) -> Option<isize> {
        if delta.abs() < 0.01 {
            return None;
        }
        let dir: i8 = if delta > 0.0 { 1 } else { -1 };
        let gap = self.last_event.map(|t| now.saturating_duration_since(t));
        self.last_event = Some(now);

        if gap.is_some_and(|g| g >= Duration::from_millis(160)) {
            self.locked = false;
            self.accum = 0.0;
        } else if self.last_dir != 0 && dir != self.last_dir && delta.abs() >= 25.0 {
            self.locked = false;
            self.accum = 0.0;
        } else if self.locked {
            return None;
        }
        self.last_dir = dir;

        if self.locked {
            return None;
        }
        self.accum += delta;
        if self.accum.abs() >= 120.0 {
            let step = if self.accum > 0.0 { 1 } else { -1 };
            self.accum = 0.0;
            self.locked = true;
            Some(step)
        } else {
            None
        }
    }
}

struct Runtime {
    hwnd: HWND,
    state: AppState,
    renderer: GlassRenderer,
    tray: Option<TrayIcon>,
    taskbar_created_msg: u32,
    worker: SystemWorker,
    updater: UpdateService,
    target_hmon: HMONITOR,
    pending_monitor: Option<(HMONITOR, RECT, f32)>,
    dpi_scale: f32,
    monitor_rect: RECT,
    anim_timer_active: bool,
    ambient_timer_ms: u32,
    caret_timer_active: bool,
    mouse_tracking: bool,
    prev_lbutton_down: bool,
    window_visible: bool,
    last_brightness_sent: Option<u8>,
    last_volume_sent: f32,
    last_mic_volume_sent: f32,
    shelf_dragging_out: Arc<AtomicBool>,
    wp_add_drop_active: Arc<AtomicBool>,
    shelf_drag_pending: Option<(Vec<String>, (f32, f32))>,
    render_retry_after: Option<Instant>,
    hwheel_gate: WheelSwipeGate,
    compact_wheel_gate: WheelSwipeGate,
    touchpad: TouchpadInput,
    adjustments: AdjustmentDispatch,
    last_feedback_cooldown_shown: u64,
    last_reply_check: Option<Instant>,
    last_seasonal_check: Instant,
    last_downloads_check: Instant,
    ipc: IpcBridge,
    fs_hwnd: Option<HWND>,
    fs_renderer: Option<Box<GlassRenderer>>,
    fs_visible: bool,
    fs_alpha: u8,
    fs_bounds: (i32, i32, i32, i32),
}

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
    // Defers monitor refresh when WM_DPICHANGED/WM_DISPLAYCHANGE fires synchronously
    // inside SetWindowPos while RUNTIME is already mutably borrowed.
    static PENDING_DISPLAY_REFRESH: Cell<Option<bool>> = const { Cell::new(None) };
}

fn main() {
    if ipc::try_handle_cli_args() {
        return;
    }
    #[cfg(feature = "motion-preview")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--motion-preview") {
        motion_preview::run();
        return;
    }
    #[cfg(feature = "demo-render")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--demo-render") {
        demo_render::run();
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);

        let _mutex = CreateMutexW(None, false, w!("Local\\KazeNotchSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            OleUninitialize();
            return;
        }
        let _legacy_mutex = CreateMutexW(None, false, w!("Local\\AthenaNotchSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            OleUninitialize();
            return;
        }

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = w!("KazeGlassNotchWnd");

        let hicon = LoadImageW(
            hinstance,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_SHARED | LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: hicon,
            hIconSm: hicon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            OleUninitialize();
            return;
        }

        let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let _hwnd = match CreateWindowExW(
            ex_style,
            class_name,
            w!("Kaze"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            260,
            60,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(_) => {
                OleUninitialize();
                return;
            }
        };

        let mut msg = MSG::default();
        loop {
            let should_drive = RUNTIME.with(|cell| {
                cell.borrow_mut().as_mut().is_some_and(|rt| {
                    let moving = rt.window_visible && rt.state.is_animating();
                    let drive = moving || (rt.window_visible && rt.state.dirty);
                    let ambient_ms = if !moving && rt.window_visible {
                        if needs_ambient_playback_pacing(rt) {
                            Some(33)
                        } else {
                            rt.state.ambient_anim_interval_ms()
                        }
                    } else {
                        None
                    };
                    set_ambient_timer(rt, ambient_ms);
                    drive
                })
            });

            if should_drive {
                let mut quit = false;
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }
                RUNTIME.with(|cell| {
                    if let Some(rt) = cell.borrow_mut().as_mut() {
                        tick_animation(rt);
                    }
                });
                if DwmFlush().is_err() {
                    std::thread::sleep(Duration::from_millis(8));
                }
            } else {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        RUNTIME.with(|cell| {
            *cell.borrow_mut() = None;
        });
        OleUninitialize();
        std::process::exit(0);
    }
}

fn log_startup_issue(message: &str) {
    use std::io::Write;
    let log_path = std::env::temp_dir().join("Kaze-Startup.log");
    if let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(log, "[{ts}] {message}");
    }
}

fn create_renderer_with_retry(hwnd: HWND, init_w: u32, init_h: u32) -> Option<GlassRenderer> {
    const RETRY_DELAYS_MS: [u64; 7] = [250, 500, 1000, 1500, 2000, 3000, 4000];
    match GlassRenderer::new(hwnd, init_w, init_h) {
        Ok(renderer) => return Some(renderer),
        Err(err) => {
            log_startup_issue(&format!(
                "GlassRenderer::new attempt 1 failed: {err:?} (code={:#010x})",
                err.code().0 as u32
            ));
        }
    }
    for (idx, delay_ms) in RETRY_DELAYS_MS.iter().enumerate() {
        std::thread::sleep(Duration::from_millis(*delay_ms));
        let attempt = idx + 2;
        match GlassRenderer::new(hwnd, init_w, init_h) {
            Ok(renderer) => {
                log_startup_issue(&format!(
                    "GlassRenderer::new succeeded on attempt {attempt} after {delay_ms}ms wait"
                ));
                return Some(renderer);
            }
            Err(err) => {
                log_startup_issue(&format!(
                    "GlassRenderer::new attempt {attempt} failed: {err:?} (code={:#010x})",
                    err.code().0 as u32
                ));
            }
        }
    }
    None
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => msg_create(hwnd),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        if rt.window_visible && !rt.anim_timer_active {
                            rt.state.dirty = true;
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LIVE_IPC => msg_live_ipc(),
        WM_CLIP_COPY_RESULT => {
            RUNTIME.with(|cell| {
                if let Some(rt) = cell.borrow_mut().as_mut() {
                    if lparam.0 != 0 {
                        rt.state.clip_copied_flash = Some((wparam.0 as u64, Instant::now()));
                    } else {
                        rt.state.clip_copied_flash = None;
                        rt.state.show_toast("Could not copy this item.".to_string(), true);
                    }
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                }
            });
            LRESULT(0)
        }
        WM_SYSTEM_UPDATE => msg_system_update(),
        WM_UPDATE_STATE => {
            RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                if let Some(rt) = borrow.as_mut() {
                    let was_available =
                        matches!(rt.state.update_status, UpdateStatus::Available(_));
                    rt.state.update_status = rt
                        .updater
                        .status()
                        .unwrap_or_else(UpdateStatus::Failed);
                    let is_available =
                        matches!(rt.state.update_status, UpdateStatus::Available(_));
                    if is_available && !was_available {
                        rt.state.update_prompt_pending = true;
                    } else if !is_available {
                        rt.state.update_confirm_open = false;
                        rt.state.update_prompt_pending = false;
                        rt.state.update_prompt_active = false;
                    }
                    rt.state.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_FEEDBACK_RESULT => msg_feedback_result(wparam),
        WM_VERSION_PING_DONE => {
            RUNTIME.with(|cell| {
                if let Some(rt) = cell.borrow_mut().as_mut() {
                    let current = env!("CARGO_PKG_VERSION");
                    if rt.state.config.last_reported_version.as_deref() != Some(current)
                        || rt.state.config.pending_ping_event_id.is_some()
                    {
                        rt.state.config.last_reported_version = Some(current.to_string());
                        rt.state.config.pending_ping_event_id = None;
                        rt.state.config.save();
                    }
                }
            });
            LRESULT(0)
        }
        WM_FEEDBACK_REPLIES => {
            RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                if let Some(rt) = borrow.as_mut() {
                    let replies = rt
                        .state
                        .feedback_replies_slot
                        .lock()
                        .ok()
                        .and_then(|mut slot| slot.take());
                    if let Some(replies) = replies {
                        let changed = rt.state.feedback_store.apply_replies(&replies);
                        if changed {
                            rt.state.feedback_store.save();
                            rt.state.feedback_scroll.target = 0.0;
                            rt.state.feedback_scroll.anim = 0.0;
                            if !rt.state.expanded {
                                rt.state.trigger_dev_msg_banner(3800);
                            }
                            rt.state.dirty = true;
                            if rt.window_visible {
                                ensure_anim_timer(rt);
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            let id = wparam.0;
            RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(rt) = borrow.as_mut() else {
                    return;
                };
                if id == TIMER_ANIM && rt.ambient_timer_ms > 0 {
                    rt.state.dirty = true;
                } else if id == TIMER_MONITOR {
                    tick_monitor(rt);
                } else if id == TIMER_CARET && rt.state.has_text_focus() {
                    rt.state.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => msg_mouse_move(hwnd, lparam),
        WM_INPUT => {
            RUNTIME.with(|cell| {
                let Ok(mut borrow) = cell.try_borrow_mut() else { return; };
                let Some(rt) = borrow.as_mut() else { return; };
                if rt.state.config.trackpad_edge_shortcuts {
                    if let Some(adjustments) = rt.touchpad.input(lparam) {
                        for (kind, delta) in adjustments {
                            if delta != 0 { adjust_level(rt, kind, delta); }
                        }
                    }
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_INPUT_DEVICE_CHANGE => {
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() { rt.touchpad.device_changed(lparam); }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => msg_mouse_wheel(wparam, lparam),
        WM_MOUSEHWHEEL => msg_mouse_hwheel(wparam, lparam),
        WM_SHELF_DRAG_OVER => {
            RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(rt) = borrow.as_mut() else {
                    return;
                };
                if rt.state.wp_add_mode {
                    rt.state.wp_add_drag_hover = true;
                    rt.state.shelf_drag_hover = false;
                    if rt.state.active_tab != TabId::Wallpaper || rt.state.settings_open {
                        rt.state.select_tab(TabId::Wallpaper);
                    }
                } else {
                    rt.state.shelf_drag_hover = true;
                    if rt.state.active_tab != TabId::Shelf || rt.state.settings_open {
                        rt.state.select_tab(TabId::Shelf);
                    }
                }
                if !rt.state.expanded {
                    expand_panel(rt, false);
                } else {
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                }
            });
            LRESULT(0)
        }
        WM_SHELF_DRAG_LEAVE | WM_SHELF_DROPPED => {
            RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(rt) = borrow.as_mut() else {
                    return;
                };
                rt.state.shelf_drag_hover = false;
                rt.state.wp_add_drag_hover = false;
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            });
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            RUNTIME.with(|cell| {
                if let Some(rt) = cell.borrow().as_ref() {
                    if rt.state.config.clipboard_enabled {
                        let _ = rt.worker.tx.send(SystemCommand::CaptureClipboard);
                    }
                }
            });
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            RUNTIME.with(|cell| {
                if let Some(rt) = cell.borrow_mut().as_mut() {
                    if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND {
                        refresh_target_monitor(rt, true);
                    }
                    sync_live_power(rt);
                }
            });
            LRESULT(1)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            // Use try_borrow_mut: SetCapture/ReleaseCapture can fire WM_CAPTURECHANGED
            // synchronously while an input handler already holds RUNTIME borrowed.
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        let lost_self = msg == WM_CANCELMODE || lparam.0 != rt.hwnd.0 as isize;
                        if lost_self {
                            rt.shelf_drag_pending = None;
                            let had_notch_drag = rt.state.notch_drag.is_charging()
                                || rt.state.notch_drag.is_dragging();
                            if had_notch_drag {
                                rt.state.notch_drag.cancel();
                            }
                            if rt.state.cancel_active_drag() || had_notch_drag {
                                rt.state.dirty = true;
                                ensure_anim_timer(rt);
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            RUNTIME.with(|cell| {
                let Ok(mut borrow) = cell.try_borrow_mut() else {
                    return;
                };
                let Some(rt) = borrow.as_mut() else {
                    return;
                };
                rt.mouse_tracking = false;
                rt.compact_wheel_gate.reset();
                if rt.state.active_drag.is_none() && rt.state.update_hover(None) {
                    ensure_anim_timer(rt);
                }
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let show_hand = RUNTIME.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| {
                        b.as_ref()
                            .map(|rt| rt.state.hover_action.is_some() || rt.state.active_drag.is_some())
                    })
                    .unwrap_or(false)
            });
            if show_hand {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(cur);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => msg_lbutton_down(hwnd, lparam),
        WM_LBUTTONUP => msg_lbutton_up(),
        WM_CHAR => msg_char(wparam),
        WM_KEYDOWN => msg_keydown(wparam),
        WM_TRAY_ICON => msg_tray_icon(lparam),
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let refresh_list = msg == WM_DISPLAYCHANGE;
            // Use try_borrow_mut: SetWindowPos can fire WM_DPICHANGED synchronously
            // while RUNTIME is borrowed (e.g. when crossing a stacked top/bottom
            // monitor boundary with different DPI).
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        refresh_target_monitor(rt, refresh_list);
                    }
                } else {
                    PENDING_DISPLAY_REFRESH.with(|flag| {
                        let prev = flag.get().unwrap_or(false);
                        flag.set(Some(prev || refresh_list));
                    });
                }
            });
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if wparam.0 == SPI_SETDESKWALLPAPER.0 as usize {
                RUNTIME.with(|cell| {
                    if let Ok(borrow) = cell.try_borrow() {
                        if let Some(rt) = borrow.as_ref() {
                            let _ = rt.worker.tx.send(SystemCommand::RefreshActiveWallpaper);
                        }
                    }
                });
            }
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        if let Some(t) = rt.tray.as_mut() {
                            t.refresh_theme();
                        }
                    }
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_HOTKEY => msg_hotkey(wparam),
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
            let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_MONITOR_ID);
            for (id, _, _, _) in LEVEL_HOTKEYS { let _ = UnregisterHotKey(hwnd, id); }
            TouchpadInput::register(hwnd, false);
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
                        rt.state.save_focus_timer_state();
                        rt.fs_renderer = None;
                        if let Some(fs_hwnd) = rt.fs_hwnd.take() {
                            let _ = DestroyWindow(fs_hwnd);
                        }
                    }
                }
            });
            let _ = RevokeDragDrop(hwnd);
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = KillTimer(hwnd, TIMER_ANIM);
            let _ = KillTimer(hwnd, TIMER_MONITOR);
            let _ = KillTimer(hwnd, TIMER_CARET);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => {
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        if rt.taskbar_created_msg != 0 && msg == rt.taskbar_created_msg {
                            if let Some(tray) = rt.tray.as_mut() {
                                tray.re_add();
                            }
                        }
                    }
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

unsafe fn msg_create(hwnd: HWND) -> LRESULT {
    let (mut cfg, config_existed) = AppConfig::load_with_meta();
    let current_ver = env!("CARGO_PKG_VERSION");
    if feedback::configured() && cfg.last_reported_version.as_deref() != Some(current_ver) {
        if cfg.pending_ping_event_id.as_deref().is_none_or(|s| s.trim().is_empty()) {
            cfg.pending_ping_event_id = Some(feedback::generate_ping_event_id());
            cfg.save();
        }
        feedback::send_version_ping_if_needed(
            hwnd,
            cfg.last_reported_version.as_deref(),
            config_existed,
            cfg.pending_ping_event_id.as_deref(),
        );
    }
    sync_startup_registration(cfg.launch_on_startup);
    let init_weather = WeatherSource::from_config(&cfg);
    let init_clip = cfg.clipboard_enabled;
    let init_lyrics = cfg.lyrics_enabled;
    let init_live_agents = cfg.live_agents_enabled;
    let init_auto_updates = cfg.auto_update_checks;
    let mut state = AppState::new(cfg);
    if state.initialize_release_notice(config_existed, env!("CARGO_PKG_VERSION")) {
        state.config.save();
    }
    state.lyric_offsets = LyricOffsetStore::load_default();
    state.load_focus_timer_state();
    state.feedback_store = feedback::FeedbackStore::load();
    let mut last_reply_check = None;
    if feedback::configured() && state.feedback_store.has_reports() {
        let pairs = state.feedback_store.query_pairs();
        if !pairs.is_empty() {
            let _ = feedback::fetch_replies(
                hwnd,
                pairs,
                Arc::clone(&state.feedback_replies_slot),
            );
            last_reply_check = Some(Instant::now());
        }
    }
    state.spectrum = AudioSpectrum::spawn();
    let init_power = read_power_status();
    let _ = state.sync_power_events(&init_power);
    state.live.power = init_power;
    let (init_cw, init_ch) = state.compact_target_size();
    state.anim_w = init_cw;
    state.anim_h = init_ch;
    state.spring_w.set(init_cw);
    state.spring_h.set(init_ch);
    let (target_hmon, mon, dpi_scale) = resolve_initial_monitor(hwnd, &state.config);
    state.active_monitor_width_dips = ((mon.right - mon.left) as f32 / dpi_scale).max(320.0);
    state.monitors = list_monitors();
    state.active_monitor_device =
        device_name_for_hmon(target_hmon).unwrap_or_default();
    let monitor_slot = state.preferred_monitor_slot();
    state.monitor_pill.set(monitor_slot, monitor_slot + 1.0);

    let (init_w, init_h) = GlassRenderer::surface_size(dpi_scale);
    let Some(mut renderer) = create_renderer_with_retry(hwnd, init_w, init_h) else {
        PostQuitMessage(1);
        return LRESULT(-1);
    };
    let mut tray = Some(TrayIcon::new(hwnd));
    if let Some(t) = tray.as_mut() {
        t.set_seasonal(state.is_christmas_window);
    }
    let taskbar_created_msg = taskbar_created_message();
    let worker = SystemWorker::start(hwnd, init_weather, init_clip, init_lyrics, init_live_agents);
    let init_primary = state
        .monitors
        .iter()
        .find(|m| m.device_name.eq_ignore_ascii_case(&state.active_monitor_device))
        .is_some_and(|m| m.is_primary);
    let _ = worker.tx.send(SystemCommand::SetTargetMonitor {
        hmon_raw: target_hmon.0 as isize,
        is_primary: init_primary,
    });
    let probe_list: Vec<(String, isize, bool)> = state
        .monitors
        .iter()
        .filter_map(|m| {
            hmon_for_device(&m.device_name)
                .map(|h| (m.device_name.clone(), h.0 as isize, m.is_primary))
        })
        .collect();
    let _ = worker
        .tx
        .send(SystemCommand::ProbeBrightnessMonitors(probe_list));
    let updater = UpdateService::start(hwnd, init_auto_updates);
    let _ = AddClipboardFormatListener(hwnd);

    let shelf_dragging_out = Arc::new(AtomicBool::new(false));
    let wp_add_drop_active = Arc::new(AtomicBool::new(false));
    let drop_target: IDropTarget = KazeDropTarget::new(
        hwnd,
        worker.tx.clone(),
        Arc::clone(&shelf_dragging_out),
        Arc::clone(&wp_add_drop_active),
    )
    .into();
    let _ = RegisterDragDrop(hwnd, &drop_target);

    state.fullscreen_active = is_fullscreen_app_active(hwnd, target_hmon);
    let mut window_visible = true;
    if state.should_hide() {
        state.hide_progress = 1.0;
        state.spring_hide.set(1.0);
        let _ = ShowWindow(hwnd, SW_HIDE);
        window_visible = false;
    } else {
        let _ = renderer.render_and_present(hwnd, &mut state, mon, dpi_scale);
    }
    worker.window_visible.store(window_visible, Ordering::Relaxed);

    let _ = SetTimer(hwnd, TIMER_MONITOR, 90, None);

    sync_global_hotkey(hwnd, &mut state);
    sync_adjustment_hotkeys(hwnd, &mut state);
    state.trackpad_registration_error = state.config.trackpad_edge_shortcuts && !TouchpadInput::register(hwnd, true);
    let ipc_bridge = IpcBridge::new();
    ipc_bridge.spawn_listener(hwnd);
    RUNTIME.with(|cell| {
        *cell.borrow_mut() = Some(Runtime {
            hwnd,
            state,
            renderer,
            tray,
            taskbar_created_msg,
            worker,
            updater,
            target_hmon,
            pending_monitor: None,
            dpi_scale,
            monitor_rect: mon,
            anim_timer_active: false,
            ambient_timer_ms: 0,
            caret_timer_active: false,
            mouse_tracking: false,
            prev_lbutton_down: false,
            window_visible,
            last_brightness_sent: None,
            last_volume_sent: -1.0,
            last_mic_volume_sent: -1.0,
            shelf_dragging_out,
            wp_add_drop_active,
            shelf_drag_pending: None,
            render_retry_after: None,
            hwheel_gate: WheelSwipeGate::new(),
            compact_wheel_gate: WheelSwipeGate::new(),
            touchpad: TouchpadInput::default(),
            adjustments: AdjustmentDispatch::default(),
            last_feedback_cooldown_shown: 0,
            last_reply_check,
            last_seasonal_check: Instant::now(),
            last_downloads_check: Instant::now(),
            ipc: ipc_bridge,
            fs_hwnd: None,
            fs_renderer: None,
            fs_visible: false,
            fs_alpha: 0,
            fs_bounds: (0, 0, 0, 0),
        });
    });
    LRESULT(0)
}

unsafe fn msg_live_ipc() -> LRESULT {
    RUNTIME.with(|cell| {
        if let Some(rt) = cell.borrow_mut().as_mut() {
            let cmds = rt.ipc.drain();
            let mut changed = false;
            for cmd in cmds {
                match cmd {
                    IpcCommand::Event { event, reply_tx } => {
                        if event.source.is_agent() && !rt.state.config.live_agents_enabled {
                            continue;
                        }
                        if let Some(tx) = reply_tx {
                            rt.ipc.register_reply(event.id.clone(), tx);
                        }
                        if event.state == crate::state::LiveItemState::Done {
                            if let Some(id) = event.id.strip_suffix(":done").filter(|id| id.starts_with("hook:")) {
                                rt.ipc.clear_hook_replies(id);
                            }
                        }
                        rt.state.push_live_event(event);
                        changed = true;
                    }
                    IpcCommand::Activity { activity, reply_tx } => {
                        if activity.source.is_agent() && !rt.state.config.live_agents_enabled {
                            // Dropping the reply channel releases Codex to its normal prompt
                            // when Live agents are explicitly disabled.
                            continue;
                        }
                        if let Some(tx) = reply_tx {
                            rt.ipc.register_reply(activity.id.clone(), tx);
                        }
                        rt.state.upsert_live_activity(activity);
                        changed = true;
                    }
                    IpcCommand::ReplyFinished { id, action, delivered } => {
                        rt.ipc.clear_reply(&id);
                        if id.contains(":approval:") {
                            rt.state.resolve_approval_notice(&id, action.as_deref(), delivered);
                        }
                        let removed = rt.state.remove_live_activity(&id);
                        if let Some(action) = action {
                            let message = if delivered {
                                if action == "allow" { "Approval sent to agent" } else { "Denial sent to agent" }
                            } else { "Agent did not receive the decision. Use its permission prompt." };
                            let live_recent_visible = rt.state.expanded && !rt.state.settings_open
                                && rt.state.active_tab == TabId::Today && rt.state.today_activity_view
                                && rt.state.selected_agent_activity.is_none()
                                && rt.state.recent_live_events.iter().take(3).any(|event| event.id == format!("{id}:notice"));
                            if !delivered || !live_recent_visible {
                                rt.state.show_toast(message, !delivered);
                            }
                        } else if removed && id.contains(":approval:") {
                            rt.state.show_toast("Agent approval expired or was cancelled", true);
                        }
                        changed = true;
                    }
                    IpcCommand::Clear { id } => {
                        if id.starts_with("hook:") && crate::sys::agents::hook_session_id(&id) == id {
                            rt.ipc.clear_hook_replies(&id);
                        } else {
                            rt.ipc.clear_reply(&id);
                        }
                        if id == "all" {
                            rt.state.live_events.clear();
                            rt.state.live_activities.clear();
                            rt.state.pending_agent_prompts.clear();
                            rt.state.compact_activity_id = None;
                            rt.state.sync_compact_pages();
                            rt.state.dirty = true;
                            changed = true;
                        } else {
                            let ev_prev = rt.state.live_events.len();
                            rt.state.live_events.retain(|e| e.id != id);
                            if rt.state.live_events.len() != ev_prev {
                                rt.state.dirty = true;
                                changed = true;
                            }
                            if rt.state.remove_live_activity(&id) {
                                changed = true;
                            }
                        }
                    }
                }
            }
            if changed {
                ensure_visible(rt);
                sync_window_visibility(rt);
                ensure_anim_timer(rt);
            }
        }
    });
    LRESULT(0)
}

unsafe fn msg_system_update() -> LRESULT {
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        let prev_media_active = rt.state.live.media.active;
        let prev_media_playing = rt.state.live.media.playing;
        let prev_art_key = rt.state.live.media.art_key.clone();
        let prev_art_rev = rt.state.live.media.art_rev;
        let prev_wp_accent = rt.state.live.active_wallpaper_accent;
        let prev_dur_bucket =
            LyricOffsetStore::duration_bucket(rt.state.live.media.duration_secs);
        let prev_has_lyrics = rt.state.has_synced_lyrics();
        let prev_lyrics_sticky = rt.state.is_lyrics_sticky();
        let prev_should_hide = rt.state.should_hide();
        if let Ok(snap) = rt.worker.snapshot.lock() {
            let mut next = snap.clone();
            // Preserve smooth drag feedback while user is actively dragging sliders
            if rt.state.active_drag == Some(ActiveDrag::Volume) {
                next.audio.volume = rt.state.live.audio.volume;
                next.audio.muted = rt.state.live.audio.muted;
            }
            if rt.state.active_drag == Some(ActiveDrag::MicVolume) {
                next.audio.mic_volume = rt.state.live.audio.mic_volume;
                next.audio.mic_muted = rt.state.live.audio.mic_muted;
            }
            if rt.state.active_drag == Some(ActiveDrag::Brightness) {
                next.controls.brightness = rt.state.live.controls.brightness;
            }
            reconcile_shortcut_levels(&mut rt.adjustments, &mut rt.state, &mut next);
            next.power = read_power_status();
            if let Some(notice) = next.notice.clone() {
                if notice.id > rt.state.last_notice_id {
                    rt.state.last_notice_id = notice.id;
                    let added_wp = !notice.is_error && notice.message.starts_with("Added ");
                    rt.state.show_toast(notice.message, notice.is_error);
                    if added_wp && rt.state.wp_add_mode {
                        rt.state.wp_add_mode = false;
                        rt.state.wp_add_drag_hover = false;
                        rt.wp_add_drop_active.store(false, Ordering::Release);
                    }
                }
            }
            if next.city_search.seq != rt.state.city_search_seq_seen {
                rt.state.city_search_seq_seen = next.city_search.seq;
                rt.state.city_highlight_idx = 0;
                if next
                    .city_search
                    .query
                    .eq_ignore_ascii_case(rt.state.city_buffer.trim())
                {
                    rt.state.city_search_loading = false;
                }
            }
            rt.state.live = next;
        }
        let agents_changed = rt.state.sync_discovered_agents();
        rt.state.sync_compact_pages();
        let power_banner_triggered = {
            let info = rt.state.live.power.clone();
            rt.state.sync_power_events(&info)
        };
        let fp_event_triggered = rt.state.sync_first_party_live_events();
        if agents_changed {
            rt.ipc.clear_orphan_hook_replies(&rt.state.live_activities);
            rt.state.dirty = true;
        }
        if !rt.state.wallpaper_accent_seeded
            && rt.state.live.active_wallpaper_accent.is_some()
        {
            rt.state.wallpaper_accent_seeded = true;
            if rt.state.config.accent_from_wallpaper && !rt.state.live.media.active {
                let target = rt.state.target_accent_rgb();
                rt.state.accent_rgb = [target.r as f32, target.g as f32, target.b as f32];
            }
        }
        rt.state
            .sync_media_clock(&prev_art_key, prev_media_playing);
        rt.state
            .sync_lyric_offset(&prev_art_key, prev_dur_bucket);
        if rt.state.live.media.art_key != prev_art_key {
            rt.state.active_lyric_idx = None;
            rt.state.lyric_scroll_pos = -1.0;
            rt.state.lyric_scroll_vel = 0.0;
            rt.state.lyric_returning = false;
            rt.state.lyric_manual_scroll = None;
            rt.state.previous_lyric = None;
            rt.state.spring_lyric.set(0.0);
            if rt.state.lyrics_mode
                && rt.state.live.media.active
                && (prev_lyrics_sticky || !prev_should_hide)
            {
                rt.state.arm_lyrics_hold();
            }
        }
        if !rt.state.live.media.active || rt.state.has_synced_lyrics() {
            rt.state.lyrics_hold_until = None;
        }
        if !prev_has_lyrics && rt.state.has_synced_lyrics() {
            rt.state.lyric_scroll_pos = rt.state.active_lyric_target_pos();
        }
        rt.state.dirty = true;

        if rt.state.live.media.active != prev_media_active
            || rt.state.live.media.playing != prev_media_playing
            || rt.state.live.media.art_key != prev_art_key
            || rt.state.live.media.art_rev != prev_art_rev
            || rt.state.live.active_wallpaper_accent != prev_wp_accent
            || rt.state.has_synced_lyrics() != prev_has_lyrics
            || rt.state.is_lyrics_sticky() != prev_lyrics_sticky
            || power_banner_triggered
            || fp_event_triggered
            || agents_changed
            || rt.state.is_battery_banner_active()
            || rt.state.live.media.playing
            || rt.state.is_animating()
        {
            if !rt.state.should_hide() {
                ensure_visible(rt);
            }
            ensure_anim_timer(rt);
        }
    });
    LRESULT(0)
}

unsafe fn msg_feedback_result(wparam: WPARAM) -> LRESULT {
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if let Some(rt) = borrow.as_mut() {
            if rt.state.feedback_status == FeedbackStatus::Sending {
                let outcome = rt
                    .state
                    .feedback_submit_slot
                    .lock()
                    .ok()
                    .and_then(|mut slot| slot.take());
                let status = outcome.as_ref().map(|o| o.status).unwrap_or(wparam.0 as u32);
                rt.state.feedback_status = match status {
                    201 | 204 => {
                        let sent_text = std::mem::take(&mut rt.state.feedback_last_sent_text);
                        if let Some(o) = outcome.as_ref() {
                            if let (Some(id), Some(token)) =
                                (o.id.clone(), o.token.clone())
                            {
                                rt.state.feedback_store.record_sent(
                                    id,
                                    token,
                                    rt.state.feedback_kind,
                                    &sent_text,
                                    crate::sys::today::now_unix(),
                                );
                                rt.state.feedback_store.save();
                            }
                        }
                        rt.state.feedback_message.clear();
                        rt.state.feedback_cooldown_until = Some(feedback::cooldown_instant(
                            feedback::SEND_COOLDOWN_SECS,
                        ));
                        FeedbackStatus::Sent
                    }
                    429 => {
                        let secs = outcome
                            .as_ref()
                            .map(|o| o.retry_after_secs)
                            .unwrap_or(feedback::SEND_COOLDOWN_SECS);
                        rt.state.feedback_cooldown_until =
                            Some(feedback::cooldown_instant(secs));
                        FeedbackStatus::RateLimited
                    }
                    _ => FeedbackStatus::Failed,
                };
                rt.state.dirty = true;
                if rt.window_visible {
                    ensure_anim_timer(rt);
                }
            }
        }
    });
    LRESULT(0)
}

unsafe fn msg_mouse_move(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let mut pending_ole_drag: Option<(Vec<String>, Arc<AtomicBool>)> = None;
    let mut release_capture = false;

    RUNTIME.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if !rt.mouse_tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut tme).is_ok() {
                rt.mouse_tracking = true;
            }
        }
        if rt.state.lyrics_fullscreen {
            let now = Instant::now();
            let was_hidden = rt.state.lyrics_fs_hud_alpha < 0.99;
            rt.state.lyrics_fs_hud_last_move = now;
            if was_hidden {
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        let dip_x = if rt.state.lyrics_fullscreen {
            x / rt.dpi_scale
        } else {
            rt.renderer.content_x(x)
        };
        let dip_y = y / rt.dpi_scale;

        if let Some((_, (sx, sy))) = rt.shelf_drag_pending {
            let lbutton_held =
                (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            if !lbutton_held {
                rt.shelf_drag_pending = None;
                release_capture = true;
            } else if (dip_x - sx).hypot(dip_y - sy) > 5.0 {
                if let Some((paths, _)) = rt.shelf_drag_pending.take() {
                    release_capture = true;
                    pending_ole_drag =
                        Some((paths, Arc::clone(&rt.shelf_dragging_out)));
                }
                return;
            }
        }

        if let Some(drag) = rt.state.active_drag {
            handle_drag_move(rt, drag, dip_x, dip_y);
            return;
        }

        if rt.state.notch_drag.is_charging() {
            if rt.state.notch_drag.check_charge_hysteresis(dip_x, dip_y) {
                release_capture = true;
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        } else if rt.state.notch_drag.is_dragging() {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                let cursor_mon_x_dip = (pt.x - rt.monitor_rect.left) as f32 / rt.dpi_scale;
                let mon_w = rt.state.active_monitor_width_dips;
                let (cw, _) = rt.state.compact_target_size();
                rt.state.notch_drag.update_drag_pointer(cursor_mon_x_dip, mon_w, cw, 0.016);
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
            return;
        }

        if rt.state.update_hover(Some((dip_x, dip_y))) {
            ensure_anim_timer(rt);
        }
    });

    if release_capture {
        let _ = ReleaseCapture();
    }
    if let Some((paths, flag)) = pending_ole_drag {
        let _ = start_ole_drag_out(&paths, &flag);
    }
    LRESULT(0)
}

unsafe fn msg_mouse_wheel(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if !rt.state.expanded {
            handle_compact_wheel(rt, lparam, -f32::from(delta));
            return;
        }
        let notches = -(delta as f32 / 120.0);
        if !rt.state.settings_open
            && rt.state.active_tab == TabId::Controls
            && rt.state.controls_view == ControlsSubView::Main
            && rt.state.active_drag.is_none()
        {
            let pos = rt.state.mouse_pos;
            let over_vol = matches!(
                (pos, rt.state.volume_slider_rect),
                (Some((mx, my)), Some(r)) if r.contains(mx, my)
            );
            let over_bri = !over_vol
                && matches!(
                    (pos, rt.state.brightness_slider_rect),
                    (Some((mx, my)), Some(r)) if r.contains(mx, my)
                );
            if over_vol || over_bri {
                let now = Instant::now();
                let new_gesture = rt.state.slider_wheel_is_brightness != over_bri
                    || now.saturating_duration_since(rt.state.slider_wheel_at).as_millis() > 260;
                if new_gesture {
                    rt.state.slider_wheel_accum = 0.0;
                    rt.state.slider_wheel_is_trackpad = delta.unsigned_abs() % 120 != 0;
                } else if delta.unsigned_abs() % 120 != 0 {
                    rt.state.slider_wheel_is_trackpad = true;
                }
                rt.state.slider_wheel_is_brightness = over_bri;
                rt.state.slider_wheel_at = now;
                // Mouse wheel: scroll up (+delta) increases slider, scroll down (-delta) decreases.
                // Precision trackpad (default Windows natural scroll): swiping down sends +delta,
                // so invert the sign for trackpad gestures so finger direction matches the slider.
                let signed_delta = if rt.state.slider_wheel_is_trackpad {
                    -(delta as f32)
                } else {
                    delta as f32
                };
                // 5% per standard wheel notch (delta = 120); accumulates fractional trackpad deltas.
                rt.state.slider_wheel_accum += (signed_delta / 120.0) * 5.0;
                let steps = rt.state.slider_wheel_accum.trunc() as i32;
                if steps != 0 {
                    rt.state.slider_wheel_accum -= steps as f32;
                    if over_vol {
                        let current = if rt.state.live.audio.muted {
                            0
                        } else {
                            (rt.state.live.audio.volume * 100.0).round() as u8
                        };
                        let next = (i32::from(current) + steps).clamp(0, 100) as u8;
                        if next != current {
                            let vol = next as f32 / 100.0;
                            rt.state.live.audio.volume = vol;
                            if next > 0 {
                                rt.state.live.audio.muted = false;
                            }
                            rt.last_volume_sent = vol;
                            rt.adjustments.stage(AdjustmentKind::Volume, next, None);
                            rt.adjustments.flush(&rt.worker.tx, now, false);
                            rt.state.dirty = true;
                            ensure_anim_timer(rt);
                        } else {
                            rt.state.slider_wheel_accum = 0.0;
                        }
                    } else if let Some(current) = rt.state.live.controls.brightness {
                        let next = (i32::from(current) + steps).clamp(0, 100) as u8;
                        if next != current {
                            let monitor = brightness_shortcut_target(rt);
                            rt.state.live.controls.brightness = Some(next);
                            rt.last_brightness_sent = Some(next);
                            rt.adjustments.stage(AdjustmentKind::Brightness, next, monitor);
                            rt.adjustments.flush(&rt.worker.tx, now, false);
                            rt.state.dirty = true;
                            ensure_anim_timer(rt);
                        } else {
                            rt.state.slider_wheel_accum = 0.0;
                        }
                    }
                }
            }
        } else if !rt.state.settings_open
            && rt.state.active_tab == TabId::Controls
            && rt.state.controls_view == ControlsSubView::AudioPicker
        {
            let pos = rt.state.mouse_pos;
            let over_out = matches!(
                (pos, rt.state.audio_out_list_rect),
                (Some((mx, my)), Some(r)) if r.contains(mx, my)
            );
            let over_in = matches!(
                (pos, rt.state.audio_in_list_rect),
                (Some((mx, my)), Some(r)) if r.contains(mx, my)
            );
            if over_out && rt.state.audio_out_scroll.max > 0.5 {
                rt.state.audio_out_scroll.target = (rt.state.audio_out_scroll.target
                    + notches * 52.0)
                    .clamp(0.0, rt.state.audio_out_scroll.max);
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            } else if over_in && rt.state.audio_in_scroll.max > 0.5 {
                rt.state.audio_in_scroll.target = (rt.state.audio_in_scroll.target
                    + notches * 52.0)
                    .clamp(0.0, rt.state.audio_in_scroll.max);
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Controls
            && rt.state.controls_view != ControlsSubView::Main
            && rt.state.picker_scroll.max > 0.5
        {
            rt.state.picker_scroll.target = (rt.state.picker_scroll.target
                + notches * 52.0)
                .clamp(0.0, rt.state.picker_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Clipboard
            && rt.state.clip_scroll.max > 0.5
        {
            rt.state.clip_scroll.target = (rt.state.clip_scroll.target + notches * 56.0)
                .clamp(0.0, rt.state.clip_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && rt.state.settings_open
            && rt.state.settings_section == SettingsSection::Feedback
            && rt.state.feedback_scroll.max > 0.5
        {
            rt.state.feedback_scroll.target = (rt.state.feedback_scroll.target
                + notches * 48.0)
                .clamp(0.0, rt.state.feedback_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && rt.state.settings_open
            && rt.state.settings_section == SettingsSection::Behavior
            && rt.state.behavior_scroll.max > 0.5
        {
            rt.state.behavior_scroll.target = (rt.state.behavior_scroll.target
                + notches * 48.0)
                .clamp(0.0, rt.state.behavior_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Today
            && rt.state.today_view == TodaySubView::FocusTimer
            && !rt.state.focus_has_started
            && !rt.state.focus_running
        {
            let over_hour = rt.state.focus_hour_wheel_rect.is_some_and(|r| {
                rt.state
                    .mouse_pos
                    .is_some_and(|(mx, my)| r.contains(mx, my))
            });
            let over_min = rt.state.focus_wheel_rect.is_some_and(|r| {
                rt.state
                    .mouse_pos
                    .is_some_and(|(mx, my)| r.contains(mx, my))
            });
            let target_hour = over_hour && !over_min;
            let now = Instant::now();
            if rt.state.focus_wheel_accum_is_hour != target_hour
                || now.saturating_duration_since(rt.state.focus_wheel_accum_at).as_millis() > 260
            {
                rt.state.focus_wheel_accum = 0.0;
            }
            rt.state.focus_wheel_accum_is_hour = target_hour;
            rt.state.focus_wheel_accum_at = now;
            // Accumulate precision trackpad micro-deltas so 1 full notch (120) = 1 crisp step.
            rt.state.focus_wheel_accum += delta as f32;
            let steps = (rt.state.focus_wheel_accum / 120.0).trunc() as i32;
            if steps != 0 {
                rt.state.focus_wheel_accum -= (steps * 120) as f32;
                let total_mins = (rt.state.focus_duration_secs as f32 / 60.0).round() as i32;
                let cur_h = total_mins / 60;
                let cur_m = total_mins % 60;
                if target_hour {
                    let next_h = (cur_h - steps).clamp(0, 6) as u32;
                    rt.state.set_focus_hours_mins(next_h, cur_m as u32);
                } else {
                    let next_m = (cur_m - steps).clamp(0, 59) as u32;
                    rt.state.set_focus_hours_mins(cur_h as u32, next_m);
                }
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Today
            && rt.state.today_view == TodaySubView::Main
            && rt.state.todo_scroll.max > 0.5
        {
            rt.state.todo_scroll.target = (rt.state.todo_scroll.target + notches * 42.0)
                .clamp(0.0, rt.state.todo_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Apps
            && rt.state.apps_scroll.max > 0.5
        {
            rt.state.apps_scroll.target = (rt.state.apps_scroll.target + notches * 64.0)
                .clamp(0.0, rt.state.apps_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Wallpaper
            && rt.state.live.wallpapers.len() > 1
        {
            let discrete = delta.unsigned_abs() >= 100;
            let step = if discrete {
                if notches > 0.0 { notches.round().max(1.0) } else { notches.round().min(-1.0) }
            } else {
                notches * 0.75
            };
            rt.state.scroll_wallpaper_by(step, discrete);
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Shelf
            && rt.state.shelf_scroll.max > 0.5
        {
            rt.state.shelf_scroll.target = (rt.state.shelf_scroll.target + notches * 64.0)
                .clamp(0.0, rt.state.shelf_scroll.max);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if rt.state.expanded
            && !rt.state.settings_open
            && rt.state.active_tab == TabId::Lyrics
            && rt.state.has_synced_lyrics()
        {
            let max_idx = rt.state.live.lyrics.lines.len().saturating_sub(1) as f32;
            let base = rt
                .state
                .lyric_manual_scroll
                .map(|(p, _)| p)
                .unwrap_or(rt.state.lyric_scroll_pos);
            let next_pos = (base + notches * 1.15).clamp(0.0, max_idx);
            rt.state.lyric_manual_scroll = Some((
                next_pos,
                std::time::Instant::now() + std::time::Duration::from_millis(4000),
            ));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
    });
    LRESULT(0)
}

unsafe fn msg_mouse_hwheel(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if !rt.state.expanded {
            handle_compact_wheel(rt, lparam, delta);
            return;
        }
        if rt.state.settings_open || rt.state.prompt_active() || rt.state.active_drag.is_some() {
            return;
        }
        // Suppress accidental horizontal/diagonal trackpad swipes from switching tabs
        // while inside the Focus Timer subpage.
        if rt.state.active_tab == TabId::Today
            && rt.state.today_view == TodaySubView::FocusTimer
        {
            rt.hwheel_gate.reset();
            return;
        }
        // On Wallpaper, side-swiping over the carousel scrolls the cards instead of changing tabs.
        let over_wp_carousel = rt.state.active_tab == TabId::Wallpaper
            && rt.state.wp_carousel_rect.is_some_and(|car| {
                rt.state
                    .mouse_pos
                    .is_some_and(|(mx, my)| car.contains(mx, my))
            });
        if over_wp_carousel {
            rt.hwheel_gate.reset();
            if rt.state.live.wallpapers.len() > 1 {
                let notches = delta / 120.0;
                let discrete = delta.abs() >= 100.0;
                let step = if discrete {
                    if notches > 0.0 { notches.round().max(1.0) } else { notches.round().min(-1.0) }
                } else {
                    notches * 0.75
                };
                rt.state.scroll_wallpaper_by(step, discrete);
                ensure_anim_timer(rt);
            }
            return;
        }
        if let Some(dir) = rt.hwheel_gate.feed(delta, Instant::now()) {
            let tabs = rt.state.visible_tabs();
            if let Some(pos) = tabs.iter().position(|&t| t == rt.state.active_tab) {
                let next = (pos as isize + dir).clamp(0, tabs.len() as isize - 1) as usize;
                if next != pos {
                    rt.state.select_tab(tabs[next]);
                    set_no_activate(rt.hwnd, true);
                    sync_window_visibility(rt);
                    let _ = rt.worker.tx.send(SystemCommand::RefreshNow);
                    ensure_anim_timer(rt);
                }
            }
        }
    });
    LRESULT(0)
}

unsafe fn msg_lbutton_down(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let mut need_capture = false;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if rt.state.lyrics_fullscreen {
            let now = Instant::now();
            let was_hidden = rt.state.lyrics_fs_hud_alpha < 0.99;
            rt.state.lyrics_fs_hud_last_move = now;
            if was_hidden {
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        let dip_x = if rt.state.lyrics_fullscreen {
            x / rt.dpi_scale
        } else {
            rt.renderer.content_x(x)
        };
        let dip_y = y / rt.dpi_scale;
        let _ = rt.state.update_hover(Some((dip_x, dip_y)));
        if let Some(action) = rt.state.hover_action {
            if rt.state.weather_info_open && action != HitAction::ToggleWeatherInfo {
                rt.state.weather_info_open = false;
                rt.state.dirty = true;
            }
            let keeps_text_focus = matches!(
                action,
                HitAction::FocusTodoInput
                    | HitAction::FocusClipSearch
                    | HitAction::ClearClipSearch
                    | HitAction::FocusAppsSearch
                    | HitAction::ClearAppsSearch
                    | HitAction::OpenCustomHexPrompt
                    | HitAction::FocusCityInput
                    | HitAction::SelectCitySuggestion(_)
                    | HitAction::FocusFeedbackMessage
                    | HitAction::FocusWifiPassword
                    | HitAction::ToggleWifiPasswordVisibility
            );
            if !keeps_text_focus && rt.state.blur_text_inputs() {
                set_no_activate(rt.hwnd, true);
                sync_caret_timer(rt);
                rt.state.dirty = true;
            }
            rt.state.trigger_press(action);
            ensure_anim_timer(rt);
            if !rt.state.expanded && action == HitAction::ExpandPill {
                let mut pt = POINT::default();
                let cursor_mon_x_dip = if GetCursorPos(&mut pt).is_ok() {
                    (pt.x - rt.monitor_rect.left) as f32 / rt.dpi_scale
                } else {
                    rt.state.active_monitor_width_dips * 0.5
                };
                rt.state
                    .notch_drag
                    .begin_charge((dip_x, dip_y), cursor_mon_x_dip, Instant::now());
                need_capture = true;
            } else {
                handle_hit_action(rt, action, dip_x, dip_y);
                sync_caret_timer(rt);
                need_capture = rt.state.active_drag.is_some() || rt.shelf_drag_pending.is_some();
            }
        } else {
            if rt.state.weather_info_open {
                rt.state.weather_info_open = false;
                rt.state.dirty = true;
            }
            if rt.state.blur_text_inputs() {
                set_no_activate(rt.hwnd, true);
                sync_caret_timer(rt);
                rt.state.dirty = true;
            }
        }
    });
    // Call SetCapture outside the RUNTIME borrow to avoid synchronous re-entry panics.
    if need_capture {
        SetCapture(hwnd);
    }
    LRESULT(0)
}

unsafe fn msg_lbutton_up() -> LRESULT {
    let mut release_capture = false;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if rt.shelf_drag_pending.take().is_some() {
            release_capture = true;
        }
        if rt.state.notch_drag.is_charging() {
            rt.state.notch_drag.cancel();
            release_capture = true;
            expand_panel(rt, false);
            return;
        }
        if rt.state.notch_drag.is_dragging() {
            let next_anchor = rt.state.notch_drag.preview_anchor;
            let next_offset = rt.state.notch_drag.preview_offset.clamp(0.0, 1.0);
            rt.state.config.notch_anchor = next_anchor;
            rt.state.config.notch_offset = next_offset;
            rt.state.config.save();
            rt.state.notch_drag.cancel();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
            release_capture = true;
            return;
        }
        if let Some(drag) = rt.state.active_drag.take() {
            release_capture = true;
            match drag {
                ActiveDrag::Frost => rt.state.config.save(),
                ActiveDrag::Volume => {
                    let _ = rt
                        .worker
                        .tx
                        .send(SystemCommand::SetVolume(rt.state.live.audio.volume));
                }
                ActiveDrag::MicVolume => {
                    let _ = rt
                        .worker
                        .tx
                        .send(SystemCommand::SetMicVolume(rt.state.live.audio.mic_volume));
                }
                ActiveDrag::Brightness => {
                    if let Some(b) = rt.state.live.controls.brightness {
                        let _ = rt.worker.tx.send(SystemCommand::SetBrightness(b));
                    }
                }
                ActiveDrag::MediaSeek => {
                    let dur = rt.state.live.media.duration_secs;
                    rt.state.media_seek_has_dragged = false;
                    if let Some(ratio) = rt.state.media_seek_preview_ratio.take() {
                        if rt.state.can_seek_media() && dur > 0.5 {
                            let target_secs = (ratio.clamp(0.0, 1.0) as f64) * dur;
                            rt.state.begin_media_seek(target_secs);
                            ensure_anim_timer(rt);
                            let _ = rt
                                .worker
                                .tx
                                .send(SystemCommand::MediaSeek(target_secs));
                        }
                    }
                }
                ActiveDrag::FocusWheel => {
                    let cur_h = ((rt.state.focus_duration_secs as f32 / 60.0).round() as u32) / 60;
                    let snapped_m = rt.state.focus_wheel_pos.round().clamp(0.0, 59.0) as u32;
                    rt.state.set_focus_hours_mins(cur_h, snapped_m);
                    ensure_anim_timer(rt);
                }
                ActiveDrag::FocusHourWheel => {
                    let cur_m = ((rt.state.focus_duration_secs as f32 / 60.0).round() as u32) % 60;
                    let snapped_h = rt.state.focus_hour_wheel_pos.round().clamp(0.0, 6.0) as u32;
                    rt.state.set_focus_hours_mins(snapped_h, cur_m);
                    ensure_anim_timer(rt);
                }
            }
            rt.state.dirty = true;
        }
    });
    // Call ReleaseCapture outside the RUNTIME borrow so synchronous WM_CAPTURECHANGED cannot panic.
    if release_capture {
        let _ = ReleaseCapture();
    }
    LRESULT(0)
}

unsafe fn msg_char(wparam: WPARAM) -> LRESULT {
    let ch = char::from_u32(wparam.0 as u32);
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if !rt.state.has_text_focus() {
            return;
        }
        rt.state.reset_caret_blink();
        let (field_id, _) = rt.state.sync_text_edit();
        let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 } != 0;
        if ctrl_down {
            return;
        }
        if field_id == 1 {
            let unit = wparam.0 as u16;
            if unit == 13 {
                if rt.state.text_edit.insert_u16(&mut rt.state.feedback_message, &[10], FEEDBACK_LIMIT) {
                    rt.state.feedback_status = FeedbackStatus::Idle;
                    rt.state.dirty = true;
                }
            } else if ch.is_some_and(|c| !c.is_control()) || (0xD800..=0xDFFF).contains(&unit) {
                if rt.state.text_edit.insert_u16(&mut rt.state.feedback_message, &[unit], FEEDBACK_LIMIT) {
                    rt.state.feedback_status = FeedbackStatus::Idle;
                    rt.state.dirty = true;
                }
            }
        } else if let Some(c) = ch {
            if c.is_control() {
                return;
            }
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            match field_id {
                2 if c.is_ascii_hexdigit() => {
                    let upper = c.to_ascii_uppercase().to_string();
                    if rt.state.text_edit.insert_str(&mut rt.state.hex_buffer, &upper, 6) {
                        rt.state.hex_error = false;
                        rt.state.dirty = true;
                    }
                }
                3 => {
                    if rt.state.text_edit.insert_str(&mut rt.state.wifi_password, s, 64) {
                        rt.state.dirty = true;
                    }
                }
                4 => {
                    if rt.state.text_edit.insert_str(&mut rt.state.city_buffer, s, 64) {
                        rt.state.city_highlight_idx = 0;
                        schedule_city_search(rt);
                        rt.state.dirty = true;
                    }
                }
                5 => {
                    if rt.state.text_edit.insert_str(&mut rt.state.clip_search, s, 64) {
                        rt.state.clip_scroll.target = 0.0;
                        rt.state.clip_scroll.anim = 0.0;
                        rt.state.dirty = true;
                    }
                }
                6 => {
                    if rt.state.text_edit.insert_str(&mut rt.state.todo_buffer, s, 96) {
                        rt.state.dirty = true;
                    }
                }
                7 => {
                    if rt.state.text_edit.insert_str(&mut rt.state.apps_search, s, 48) {
                        rt.state.apps_scroll.target = 0.0;
                        rt.state.apps_scroll.anim = 0.0;
                        rt.state.dirty = true;
                    }
                }
                _ => {}
            }
        }
    });
    LRESULT(0)
}

unsafe fn msg_keydown(wparam: WPARAM) -> LRESULT {
    let vk = wparam.0 as u16;
    let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 } != 0;
    let shift = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 } != 0;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        if rt.state.has_text_focus() {
            rt.state.reset_caret_blink();
            let (field_id, len) = rt.state.sync_text_edit();
            if handle_common_text_keydown(rt, field_id, len, vk, ctrl, shift) {
                return;
            }
        }
        if rt.state.feedback_input_active {
            if vk == VK_ESCAPE.0 {
                rt.state.feedback_input_active = false;
                set_no_activate(rt.hwnd, true);
                sync_caret_timer(rt);
                rt.state.dirty = true;
            }
        } else if rt.state.hex_input_active {
            if vk == VK_RETURN.0 {
                if let Some(color) = RgbColor::from_hex(&rt.state.hex_buffer) {
                    rt.state.config.accent = color;
                    rt.state.config.accent_from_wallpaper = false;
                    rt.state.config.save();
                    rt.state.hex_input_active = false;
                    rt.state.hex_error = false;
                    set_no_activate(rt.hwnd, true);
                } else {
                    rt.state.hex_error = true;
                }
                rt.state.dirty = true;
            } else if vk == VK_ESCAPE.0 {
                rt.state.hex_input_active = false;
                rt.state.hex_error = false;
                set_no_activate(rt.hwnd, true);
                rt.state.dirty = true;
            }
        } else if rt.state.wifi_password_active {
            if vk == VK_RETURN.0 {
                rt.state.wifi_password_active = false;
                set_no_activate(rt.hwnd, true);
                handle_hit_action(rt, HitAction::ConnectSelectedWifi, 0.0, 0.0);
            } else if vk == VK_ESCAPE.0 {
                rt.state.wifi_password.clear();
                rt.state.wifi_password_active = false;
                rt.state.wifi_password_visible = false;
                set_no_activate(rt.hwnd, true);
                rt.state.dirty = true;
            }
        } else if rt.state.city_input_active {
            if vk == VK_DOWN.0 {
                let count = rt.state.live.city_search.results.len().min(5);
                if count > 0 {
                    rt.state.city_highlight_idx = (rt.state.city_highlight_idx + 1) % count;
                    rt.state.dirty = true;
                }
            } else if vk == VK_UP.0 {
                let count = rt.state.live.city_search.results.len().min(5);
                if count > 0 {
                    rt.state.city_highlight_idx =
                        (rt.state.city_highlight_idx + count - 1) % count;
                    rt.state.dirty = true;
                }
            } else if vk == VK_RETURN.0 {
                let query = rt.state.city_buffer.trim().to_string();
                let matches = rt
                    .state
                    .live
                    .city_search
                    .query
                    .eq_ignore_ascii_case(&query);
                if query.is_empty() {
                    rt.state.city_input_active = false;
                    rt.state.city_search_due = None;
                    rt.state.city_search_loading = false;
                    set_no_activate(rt.hwnd, true);
                    sync_caret_timer(rt);
                } else if matches && !rt.state.live.city_search.results.is_empty() {
                    let idx = rt
                        .state
                        .city_highlight_idx
                        .min(rt.state.live.city_search.results.len().min(5) - 1);
                    apply_city_suggestion(rt, idx);
                } else if query.chars().count() >= 2 {
                    trigger_city_search_now(rt, query);
                }
                rt.state.dirty = true;
            } else if vk == VK_ESCAPE.0 {
                rt.state.city_input_active = false;
                rt.state.city_search_due = None;
                rt.state.city_search_loading = false;
                set_no_activate(rt.hwnd, true);
                sync_caret_timer(rt);
                rt.state.dirty = true;
            }
        } else if rt.state.clip_search_active {
            if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                rt.state.clip_search_active = false;
                set_no_activate(rt.hwnd, true);
                rt.state.dirty = true;
            }
        } else if rt.state.todo_input_active {
            if vk == VK_RETURN.0 {
                let text = std::mem::take(&mut rt.state.todo_buffer);
                rt.state.text_edit.reset_to(0);
                if !text.trim().is_empty() {
                    rt.state.todo_scroll.target = 0.0;
                    rt.state.todo_scroll.anim = 0.0;
                    let _ = rt.worker.tx.send(SystemCommand::AddTodo(text));
                }
                rt.state.dirty = true;
            } else if vk == VK_ESCAPE.0 {
                rt.state.todo_input_active = false;
                set_no_activate(rt.hwnd, true);
                rt.state.dirty = true;
            }
        } else if rt.state.apps_search_active {
            if vk == VK_RETURN.0 {
                let q = rt.state.apps_search.trim().to_ascii_lowercase();
                let top_id = rt
                    .state
                    .live
                    .apps
                    .iter()
                    .find(|a| q.is_empty() || a.name_lower.contains(&q))
                    .map(|a| a.id);
                if let Some(id) = top_id {
                    collapse_panel(rt);
                    let _ = rt.worker.tx.send(SystemCommand::LaunchApp(id));
                }
            } else if vk == VK_ESCAPE.0 {
                rt.state.apps_search_active = false;
                set_no_activate(rt.hwnd, true);
                rt.state.dirty = true;
            }
        } else if vk == VK_ESCAPE.0 && rt.state.update_confirm_open {
            rt.state.update_confirm_open = false;
            rt.state.dirty = true;
        } else if vk == VK_ESCAPE.0 && rt.state.pending_power.is_some() {
            rt.state.pending_power = None;
            rt.state.dirty = true;
        } else if vk == VK_ESCAPE.0 && rt.state.lyrics_fullscreen {
            rt.state.lyrics_fullscreen = false;
            rt.state.lyrics_fs_hud_alpha = 1.0;
            rt.state.active_tab = TabId::Lyrics;
            rt.state.settings_open = false;
            rt.state.expanded = true;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        } else if vk == VK_ESCAPE.0 && rt.state.expanded {
            collapse_panel(rt);
        }
    });
    LRESULT(0)
}

unsafe fn msg_tray_icon(lparam: LPARAM) -> LRESULT {
    let event = (lparam.0 & 0xFFFF) as u32;
    if event == WM_LBUTTONUP {
        RUNTIME.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(rt) = borrow.as_mut() else {
                return;
            };
            if rt.state.expanded {
                collapse_panel(rt);
            } else {
                expand_panel(rt, false);
            }
        });
    } else if event == WM_RBUTTONUP {
        static TRAY_MENU_OPEN: AtomicBool = AtomicBool::new(false);
        if TRAY_MENU_OPEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let menu_args = RUNTIME.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let rt = borrow.as_mut()?;
                rt.tray.as_ref()?;
                rt.state.monitors = list_monitors();
                Some((
                    rt.hwnd,
                    rt.state.config.visibility_mode,
                    rt.state.expanded,
                    rt.state.config.launch_on_startup,
                    rt.state.config.monitor_mode,
                    rt.state.config.preferred_monitor.clone(),
                    rt.state.monitors.clone(),
                ))
            });
            // Drop the RUNTIME borrow before TrackPopupMenu pumps modal messages.
            let cmd = menu_args.and_then(
                |(hwnd, mode, expanded, startup, mon_mode, pref_mon, monitors)| {
                    TrayIcon::show_context_menu_for_hwnd(
                        hwnd,
                        mode,
                        expanded,
                        startup,
                        mon_mode,
                        pref_mon.as_deref(),
                        &monitors,
                    )
                },
            );
            TRAY_MENU_OPEN.store(false, Ordering::Release);
            if let Some(cmd) = cmd {
                handle_tray_command(cmd);
            }
        }
    }
    LRESULT(0)
}

unsafe fn msg_hotkey(wparam: WPARAM) -> LRESULT {
    let id = wparam.0 as i32;
    if let Some((_, _, kind, delta)) = LEVEL_HOTKEYS.iter().find(|(hotkey_id, _, _, _)| *hotkey_id == id) {
        RUNTIME.with(|cell| {
            let mut borrow = cell.borrow_mut();
            if let Some(rt) = borrow.as_mut().filter(|rt| rt.state.config.adjustment_hotkeys.modifiers().is_some()) {
                adjust_level(rt, *kind, *delta);
            }
        });
    } else if id == HOTKEY_TOGGLE_ID {
        RUNTIME.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(rt) = borrow.as_mut() else {
                return;
            };
            if rt.state.expanded {
                collapse_panel(rt);
            } else {
                if rt.state.config.monitor_mode == MonitorMode::FollowActive {
                    if let Some((hmon, mon, dpi)) =
                        cursor_monitor().or_else(|| foreground_monitor(rt.hwnd))
                    {
                        if hmon != rt.target_hmon {
                            apply_target_monitor(rt, hmon, mon, dpi);
                        }
                    }
                }
                if !rt.window_visible {
                    rt.state.peeking = true;
                    let _ = ShowWindow(rt.hwnd, SW_SHOWNA);
                    rt.window_visible = true;
                    rt.worker.window_visible.store(true, Ordering::Relaxed);
                }
                expand_panel(rt, false);
            }
            ensure_anim_timer(rt);
        });
    } else if id == HOTKEY_CYCLE_MONITOR_ID {
        RUNTIME.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(rt) = borrow.as_mut() else {
                return;
            };
            cycle_to_next_monitor(rt);
        });
    }
    LRESULT(0)
}


unsafe fn set_no_activate(hwnd: HWND, no_activate: bool) {
    let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let next = if no_activate {
        style | WS_EX_NOACTIVATE.0
    } else {
        style & !WS_EX_NOACTIVATE.0
    };
    if next != style {
        SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
    }
    if !no_activate {
        // Reliably acquire keyboard focus for a direct click inside a WS_EX_NOACTIVATE overlay.
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

unsafe fn sync_caret_timer(rt: &mut Runtime) {
    let want = rt.window_visible && rt.state.has_text_focus();
    if want && !rt.caret_timer_active {
        let _ = SetTimer(rt.hwnd, TIMER_CARET, 530, None);
        rt.caret_timer_active = true;
    } else if !want && rt.caret_timer_active {
        let _ = KillTimer(rt.hwnd, TIMER_CARET);
        rt.caret_timer_active = false;
    }
}

unsafe fn ensure_visible(rt: &mut Runtime) {
    if !rt.window_visible {
        let _ = ShowWindow(rt.hwnd, SW_SHOWNA);
        rt.window_visible = true;
    }
}

unsafe fn sync_window_visibility(rt: &mut Runtime) {
    if rt.state.should_hide() && rt.state.hide_progress >= 0.99 {
        if rt.window_visible {
            rt.renderer.hide_backdrop();
            let _ = ShowWindow(rt.hwnd, SW_HIDE);
            rt.window_visible = false;
        }
    } else {
        ensure_visible(rt);
    }
    rt.worker
        .window_visible
        .store(rt.window_visible, Ordering::Relaxed);
    rt.worker
        .active_ui
        .store(rt.state.expanded || rt.state.peeking, Ordering::Relaxed);
    rt.state
        .spectrum
        .set_capture_enabled(needs_ambient_playback_pacing(rt));
    rt.worker.stats_active.store(
        rt.state.expanded && !rt.state.settings_open && rt.state.active_tab == TabId::Stats,
        Ordering::Relaxed,
    );
    rt.worker.apps_active.store(
        rt.state.expanded && !rt.state.settings_open && rt.state.active_tab == TabId::Apps,
        Ordering::Relaxed,
    );
    rt.worker
        .wallpaper_active
        .store(
            rt.state.expanded && !rt.state.settings_open && rt.state.active_tab == TabId::Wallpaper,
            Ordering::Relaxed,
        );
    rt.worker
        .clipboard_active
        .store(
            rt.state.expanded && !rt.state.settings_open && rt.state.active_tab == TabId::Clipboard,
            Ordering::Relaxed,
        );
    sync_caret_timer(rt);
}

fn needs_ambient_playback_pacing(rt: &Runtime) -> bool {
    rt.window_visible
        && rt.state.live.media.playing
        && if rt.state.expanded {
            !rt.state.settings_open && matches!(rt.state.active_tab, TabId::Controls | TabId::Lyrics)
        } else {
            rt.state.compact_page() == CompactPage::Media && rt.state.active_adjustment().is_none()
        }
}

unsafe fn handle_compact_wheel(rt: &mut Runtime, screen_pos: LPARAM, delta: f32) {
    if !rt.window_visible
        || rt.state.expand_progress > 0.0
        || !rt.state.has_compact_pages()
        || rt.state.is_live_event_banner_active()
        || rt.state.is_focus_banner_active()
        || rt.state.is_battery_banner_active()
        || rt.state.is_dev_msg_banner_active()
        || rt.state.active_adjustment().is_some()
    {
        rt.compact_wheel_gate.reset();
        return;
    }

    // Wheel coordinates are signed screen pixels, including on monitors left of the primary.
    let mut point = POINT {
        x: (screen_pos.0 & 0xffff) as i16 as i32,
        y: ((screen_pos.0 >> 16) & 0xffff) as i16 as i32,
    };
    if !ScreenToClient(rt.hwnd, &mut point).as_bool() {
        return;
    }
    let x = rt.renderer.content_x(point.x as f32);
    let y = point.y as f32 / rt.dpi_scale;
    if !rt.state.hit_regions.iter().any(|region| {
        region.action == HitAction::ExpandPill && region.rect.contains(x, y)
    }) {
        rt.compact_wheel_gate.reset();
        return;
    }

    if let Some(direction) = rt.compact_wheel_gate.feed(delta, Instant::now()) {
        if rt.state.cycle_compact_page(direction as i32) {
            ensure_anim_timer(rt);
        }
    }
}

unsafe fn set_ambient_timer(rt: &mut Runtime, interval_ms: Option<u32>) {
    match interval_ms {
        Some(ms) if ms != rt.ambient_timer_ms => {
            if !rt.anim_timer_active {
                rt.state.reset_anim_clock();
                rt.anim_timer_active = true;
            }
            let _ = SetTimer(rt.hwnd, TIMER_ANIM, ms, None);
            rt.ambient_timer_ms = ms;
        }
        None if rt.ambient_timer_ms > 0 => {
            let _ = KillTimer(rt.hwnd, TIMER_ANIM);
            rt.ambient_timer_ms = 0;
        }
        _ => {}
    }
}

unsafe fn ensure_anim_timer(rt: &mut Runtime) {
    if !rt.anim_timer_active {
        rt.state.reset_anim_clock();
        rt.anim_timer_active = true;
    }
}

unsafe fn stop_anim_timer_if_idle(rt: &mut Runtime) {
    let keep_wave = needs_ambient_playback_pacing(rt) || (rt.window_visible && rt.state.has_live_animation());
    if !rt.state.is_animating() && !keep_wave && !rt.state.dirty && rt.anim_timer_active {
        rt.anim_timer_active = false;
    }
}

// Coalesce input, worker and timer updates. Only the display loop presents,
// after draining queued messages, so a burst cannot advance motion twice.
unsafe fn tick_animation(rt: &mut Runtime) {
    rt.renderer.sync_compact_lyric_width(&mut rt.state);
    rt.state.step_animations();
    if rt.state.monitor_switching && rt.state.hide_progress >= 0.985 {
        rt.state.monitor_switching = false;
        if let Some((hmon, mon, dpi)) = rt.pending_monitor.take() {
            rt.state.hide_progress = 1.0;
            rt.state.spring_hide.set(1.0);
            commit_target_monitor(rt, hmon, mon, dpi);
        }
    }
    sync_window_visibility(rt);
    sync_lyrics_fullscreen(rt);
    if rt.window_visible && !rt.fs_visible {
        let ready = rt
            .render_retry_after
            .is_none_or(|deadline| Instant::now() >= deadline);
        if ready {
            match rt.renderer.render_and_present(
                rt.hwnd,
                &mut rt.state,
                rt.monitor_rect,
                rt.dpi_scale,
            ) {
                Ok(()) => {
                    rt.render_retry_after = None;
                }
                Err(_) => {
                    rt.state.dirty = true;
                    rt.render_retry_after = Some(Instant::now() + Duration::from_millis(250));
                }
            }
        }
    }
    stop_anim_timer_if_idle(rt);
}

unsafe extern "system" fn lyrics_fs_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(hwnd, None);
            LRESULT(0)
        }
        WM_MOUSEMOVE => msg_mouse_move(hwnd, lparam),
        WM_LBUTTONDOWN => msg_lbutton_down(hwnd, lparam),
        WM_LBUTTONUP => msg_lbutton_up(),
        WM_MOUSEWHEEL => msg_mouse_wheel(wparam, lparam),
        WM_KEYDOWN => msg_keydown(wparam),
        WM_MOUSELEAVE => {
            RUNTIME.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(rt) = borrow.as_mut() {
                        rt.mouse_tracking = false;
                        if rt.state.update_hover(None) {
                            rt.state.dirty = true;
                            ensure_anim_timer(rt);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut is_interactive = false;
            RUNTIME.with(|cell| {
                if let Ok(borrow) = cell.try_borrow() {
                    if let Some(rt) = borrow.as_ref() {
                        is_interactive = rt.state.hover_action.is_some() || rt.state.active_drag.is_some();
                    }
                }
            });
            let cursor_id = if is_interactive { IDC_HAND } else { IDC_ARROW };
            if let Ok(cursor) = LoadCursorW(None, cursor_id) {
                windows::Win32::UI::WindowsAndMessaging::SetCursor(cursor);
            }
            LRESULT(1)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn ensure_lyrics_fs_hwnd() -> Option<HWND> {
    static FS_CLASS_INIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let hinstance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
    let class_name = w!("KazeLyricsFullscreen");
    if !FS_CLASS_INIT.swap(true, Ordering::AcqRel) {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(lyrics_fs_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            FS_CLASS_INIT.store(false, Ordering::Release);
            return None;
        }
    }
    CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class_name,
        w!("Kaze Lyrics"),
        WS_POPUP,
        0,
        0,
        4,
        4,
        None,
        None,
        hinstance,
        None,
    )
    .ok()
}

unsafe fn set_fs_layered(hwnd: HWND, enabled: bool) {
    let cur = GetWindowLongW(hwnd, GWL_EXSTYLE);
    let bit = WS_EX_LAYERED.0 as i32;
    let next = if enabled { cur | bit } else { cur & !bit };
    if next != cur {
        SetWindowLongW(hwnd, GWL_EXSTYLE, next);
    }
}

unsafe fn sync_lyrics_fullscreen(rt: &mut Runtime) {
    let want = rt.state.lyrics_fullscreen;
    let p = rt.state.lyrics_fs_progress.clamp(0.0, 1.0);
    let mon = rt.monitor_rect;
    let px_w = (mon.right - mon.left).max(4);
    let px_h = (mon.bottom - mon.top).max(4);
    let target_bounds = (mon.left, mon.top, px_w, px_h);

    if want {
        if rt.fs_hwnd.is_none() {
            rt.fs_hwnd = ensure_lyrics_fs_hwnd();
        }
        let Some(fs_hwnd) = rt.fs_hwnd else {
            return;
        };

        let mut just_opened = false;
        if !rt.fs_visible {
            // Ensure layered fade mode starts completely transparent before showing.
            set_fs_layered(fs_hwnd, true);
            let _ = SetLayeredWindowAttributes(
                fs_hwnd,
                windows::Win32::Foundation::COLORREF(0),
                0,
                LWA_ALPHA,
            );
            // Place strictly ABOVE the notch and any maximized app window.
            let _ = SetWindowPos(
                fs_hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                px_w,
                px_h,
                windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS(0),
            );
            rt.fs_bounds = target_bounds;
            rt.fs_alpha = 0;
            let _ = ShowWindow(fs_hwnd, SW_SHOWNA);
            let _ = SetForegroundWindow(fs_hwnd);
            rt.fs_visible = true;
            just_opened = true;
        } else if rt.fs_bounds != target_bounds {
            let _ = SetWindowPos(
                fs_hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                px_w,
                px_h,
                SWP_NOACTIVATE,
            );
            rt.fs_bounds = target_bounds;
        }

        if rt.fs_renderer.is_none() {
            if let Ok(r) = GlassRenderer::new(fs_hwnd, px_w as u32, px_h as u32) {
                rt.fs_renderer = Some(Box::new(r));
            } else {
                // Never leave notch stuck if fullscreen renderer failed to create.
                let _ = ShowWindow(fs_hwnd, SW_HIDE);
                rt.fs_visible = false;
                rt.state.lyrics_fullscreen = false;
                rt.state.lyrics_fs_progress = 0.0;
                return;
            }
        }

        // Paint frame 1 invisibly (alpha = 0) before fading in, then keep updating at full speed.
        if just_opened || rt.state.dirty || rt.fs_alpha == 0 {
            if let Some(fs_r) = rt.fs_renderer.as_mut() {
                let _ = fs_r.render_lyrics_fullscreen_surface(
                    fs_hwnd,
                    &mut rt.state,
                    mon,
                    rt.dpi_scale,
                );
            }
        }

        let target_alpha = (p * p * (3.0 - 2.0 * p) * 255.0).round() as u8;
        if target_alpha != rt.fs_alpha {
            if target_alpha == 255 {
                // Strip WS_EX_LAYERED once fully opaque so D2D uses fast hardware presentation
                // instead of copying the full monitor through a GDI redirection surface!
                set_fs_layered(fs_hwnd, false);
                let _ = ShowWindow(rt.hwnd, SW_HIDE);
            } else {
                set_fs_layered(fs_hwnd, true);
                let _ = SetLayeredWindowAttributes(
                    fs_hwnd,
                    windows::Win32::Foundation::COLORREF(0),
                    target_alpha,
                    LWA_ALPHA,
                );
            }
            rt.fs_alpha = target_alpha;
        }
    } else if rt.fs_visible {
        let Some(fs_hwnd) = rt.fs_hwnd else {
            rt.fs_visible = false;
            rt.fs_renderer = None;
            return;
        };
        if p > 0.002 {
            // Re-enable layered fade mode when starting the fade-out and reveal notch beneath.
            if rt.fs_alpha == 255 {
                let _ = ShowWindow(rt.hwnd, SW_SHOWNA);
                set_fs_layered(fs_hwnd, true);
                let _ = SetWindowPos(
                    fs_hwnd,
                    HWND_TOPMOST,
                    mon.left,
                    mon.top,
                    px_w,
                    px_h,
                    SWP_NOACTIVATE,
                );
            }
            let target_alpha = (p * p * (3.0 - 2.0 * p) * 255.0).round() as u8;
            if target_alpha != rt.fs_alpha {
                let _ = SetLayeredWindowAttributes(
                    fs_hwnd,
                    windows::Win32::Foundation::COLORREF(0),
                    target_alpha,
                    LWA_ALPHA,
                );
                rt.fs_alpha = target_alpha;
            }
        } else {
            let _ = ShowWindow(fs_hwnd, SW_HIDE);
            let _ = ShowWindow(rt.hwnd, SW_SHOWNA);
            rt.fs_visible = false;
            rt.fs_alpha = 0;
            // Drop fullscreen D2D render target immediately so idle RAM stays near zero.
            rt.fs_renderer = None;
            // Guarantee the notch stays expanded on the Lyrics page right underneath.
            rt.state.expanded = true;
            rt.state.active_tab = TabId::Lyrics;
            rt.state.settings_open = false;
            rt.prev_lbutton_down = false;
            rt.state.dirty = true;
        }
    }
}

const FEEDBACK_REPLY_POLL_INTERVAL: Duration = Duration::from_secs(20 * 60);

fn maybe_check_feedback_replies(rt: &mut Runtime, force: bool) {
    if !feedback::configured() || !rt.state.feedback_store.has_reports() {
        return;
    }
    let now = Instant::now();
    let due = match rt.last_reply_check {
        None => true,
        Some(last) => {
            if force {
                now.saturating_duration_since(last) >= Duration::from_secs(5)
            } else {
                now.saturating_duration_since(last) >= FEEDBACK_REPLY_POLL_INTERVAL
            }
        }
    };
    if !due {
        return;
    }
    let pairs = rt.state.feedback_store.query_pairs();
    if pairs.is_empty() {
        return;
    }
    rt.last_reply_check = Some(now);
    let _ = feedback::fetch_replies(
        rt.hwnd,
        pairs,
        Arc::clone(&rt.state.feedback_replies_slot),
    );
}

unsafe fn tick_monitor(rt: &mut Runtime) {
    rt.touchpad.check_release();
    rt.adjustments.flush(&rt.worker.tx, Instant::now(), false);
    let shortcut_expired = rt.state.refresh_adjustment();
    if let Some(refresh_list) = PENDING_DISPLAY_REFRESH.with(|flag| flag.take()) {
        refresh_target_monitor(rt, refresh_list);
    }

    // 0. In FollowActive mode, follow the active foreground monitor cheaply (no full enumeration).
    if rt.state.config.monitor_mode == MonitorMode::FollowActive
        && !rt.state.expanded
        && rt.state.active_drag.is_none()
        && !rt.shelf_dragging_out.load(Ordering::Relaxed)
        && !rt.state.peeking
    {
        if let Some((hmon, mon, dpi_scale)) = foreground_monitor(rt.hwnd) {
            if hmon != rt.target_hmon {
                apply_target_monitor(rt, hmon, mon, dpi_scale);
            }
        }
    }

    let target_hmon = rt.target_hmon;
    let mon = rt.monitor_rect;

    if rt.state.settings_open && rt.state.settings_section == SettingsSection::Feedback {
        let rem = feedback::cooldown_remaining(rt.state.feedback_cooldown_until, Instant::now());
        if rem != rt.last_feedback_cooldown_shown {
            rt.last_feedback_cooldown_shown = rem;
            if rem == 0 {
                rt.state.feedback_cooldown_until = None;
            }
            rt.state.dirty = true;
            if rt.window_visible {
                ensure_anim_timer(rt);
            }
        }
    }

    maybe_check_feedback_replies(rt, false);

    // 1. Update fullscreen state
    let fs = is_fullscreen_app_active(rt.hwnd, target_hmon);
    if fs != rt.state.fullscreen_active {
        rt.state.fullscreen_active = fs;
        rt.state.dirty = true;
        if !rt.state.should_hide() {
            ensure_visible(rt);
        }
        ensure_anim_timer(rt);
    }

    // 1b. Expire temporary lyrics-loading hold, battery event banner, or toast; refresh clock & power
    if rt.last_downloads_check.elapsed() >= Duration::from_secs(3) {
        rt.last_downloads_check = Instant::now();
        if rt.state.expanded && rt.state.active_tab == TabId::Today && rt.state.today_activity_view {
            rt.state.running_agent_apps = crate::sys::integrations::detect_running_agent_apps();
        }
        if let Some(dir) = crate::sys::downloads::downloads_dir() {
            let found = crate::sys::downloads::scan_active_downloads(&dir, std::time::SystemTime::now());
            if rt.state.sync_active_downloads(found) {
                ensure_visible(rt);
                sync_window_visibility(rt);
                ensure_anim_timer(rt);
            }
        }
    }
    if rt.last_seasonal_check.elapsed() >= Duration::from_secs(60) {
        rt.last_seasonal_check = Instant::now();
        let active_window = crate::sys::today::is_christmas_window();
        if active_window != rt.state.is_christmas_window {
            rt.state.is_christmas_window = active_window;
            if let Some(t) = rt.tray.as_mut() {
                t.set_seasonal(active_window);
            }
            rt.state.dirty = true;
            if rt.window_visible {
                ensure_anim_timer(rt);
            }
        }
    }
    if shortcut_expired || rt.state.refresh_lyrics_hold()
        || rt.state.refresh_battery_banner()
        || rt.state.refresh_focus_banner()
        || rt.state.refresh_toast()
        || rt.state.refresh_live_events()
    {
        rt.state.dirty = true;
        ensure_anim_timer(rt);
    }
    sync_live_power(rt);
    if rt.state.refresh_idle_clock()
        && ((!rt.state.expanded && rt.state.compact_page() == CompactPage::Idle)
            || (rt.state.expanded && rt.state.active_tab == TabId::Today))
    {
        rt.state.dirty = true;
    }

    // 2. Top-edge hover peek logic when hidden
    let needs_peek_check = !rt.state.expanded
        && !rt.state.lyrics_fullscreen
        && !rt.state.is_lyrics_sticky()
        && !rt.state.is_battery_banner_active()
        && !rt.state.is_focus_banner_active()
        && rt.state.active_adjustment().is_none()
        && matches!(
            rt.state.config.visibility_mode,
            VisibilityMode::SmartFullscreenHide | VisibilityMode::AutoHideTopHover
        )
        && (rt.state.config.visibility_mode == VisibilityMode::AutoHideTopHover
            || rt.state.fullscreen_active);

    if needs_peek_check {
        let (cw, ch) = rt.state.compact_target_size();
        let center_x_dips = crate::state::notch_center_x(
            rt.state.config.notch_anchor,
            rt.state.config.notch_offset,
            rt.state.active_monitor_width_dips,
            cw,
        );
        // Only peek on the current target (active/pinned) monitor; hovering the top
        // edge of an inactive monitor must not pull Kaze over before focus changes.
        let in_zone = is_cursor_in_top_trigger(
            mon,
            rt.dpi_scale,
            rt.state.config.hover_trigger_width,
            cw,
            ch,
            center_x_dips,
            rt.state.peeking,
        );
        if in_zone {
            rt.state.peek_grace_until = Some(Instant::now() + Duration::from_millis(360));
            if !rt.state.peeking {
                rt.state.peeking = true;
                rt.state.dirty = true;
                ensure_visible(rt);
                ensure_anim_timer(rt);
            }
        } else if rt.state.peeking {
            let expired = rt
                .state
                .peek_grace_until
                .map(|t| Instant::now() >= t)
                .unwrap_or(true);
            if expired {
                rt.state.peeking = false;
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
    } else if rt.state.peeking {
        rt.state.peeking = false;
        rt.state.dirty = true;
        ensure_anim_timer(rt);
    }

    // 3. Click-outside-to-collapse when expanded
    let lbutton_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
    if rt.state.expanded
        && !rt.state.lyrics_fullscreen
        && !rt.fs_visible
        && rt.state.active_drag.is_none()
        && !rt.shelf_dragging_out.load(Ordering::Relaxed)
        && lbutton_down
        && !rt.prev_lbutton_down
    {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let (x, y, w, h) = GlassRenderer::target_screen_bounds(&rt.state, mon, rt.dpi_scale);
            let top = y.max(mon.top);
            let inside = pt.x >= x && pt.x <= x + w && pt.y >= top && pt.y <= y + h;
            if !inside {
                collapse_panel(rt);
            }
        }
    }
    rt.prev_lbutton_down = lbutton_down;

    if rt.state.focus_running && rt.state.step_focus_timer() {
        rt.state.dirty = true;
        if rt.state.is_focus_banner_active()
            || (!rt.state.expanded && rt.window_visible && rt.state.compact_page() == CompactPage::Focus)
            || (rt.state.expanded && !rt.state.settings_open && rt.state.active_tab == TabId::Today)
        {
            ensure_anim_timer(rt);
        }
    }
    if let Some(sound_kind) = rt.state.focus_sound_pending.take() {
        rt.state.save_focus_timer_state();
        if rt.state.config.timer_sound_enabled {
            crate::sys::timer_sound::play_focus_sound(sound_kind);
        }
        sync_window_visibility(rt);
        rt.state.dirty = true;
        ensure_anim_timer(rt);
    }

    if rt.state.city_input_active
        && rt
            .state
            .city_search_due
            .is_some_and(|due| Instant::now() >= due)
    {
        rt.state.city_search_due = None;
        let query = rt.state.city_buffer.trim().to_string();
        if query.chars().count() >= 2 {
            trigger_city_search_now(rt, query);
        }
    }
}

fn schedule_city_search(rt: &mut Runtime) {
    let query = rt.state.city_buffer.trim();
    if query.chars().count() < 2 {
        rt.state.city_search_due = None;
        rt.state.city_search_loading = false;
        rt.state.city_search_query_sent.clear();
        return;
    }
    rt.state.city_search_due = Some(Instant::now() + Duration::from_millis(300));
    rt.state.city_search_loading = true;
}

fn trigger_city_search_now(rt: &mut Runtime, query: String) {
    rt.state.city_search_due = None;
    rt.state.city_search_loading = true;
    rt.state.city_search_query_sent = query.clone();
    let _ = rt.worker.tx.send(SystemCommand::SearchCities(query));
    rt.state.dirty = true;
}

unsafe fn apply_city_suggestion(rt: &mut Runtime, idx: usize) {
    let Some(city) = rt.state.live.city_search.results.get(idx).cloned() else {
        return;
    };
    rt.state.config.weather_city = city.display_label();
    rt.state.config.weather_lat = Some(city.lat);
    rt.state.config.weather_lon = Some(city.lon);
    rt.state.config.weather_auto_location = false;
    rt.state.config.save();
    rt.state.city_input_active = false;
    rt.state.city_search_due = None;
    rt.state.city_search_loading = false;
    set_no_activate(rt.hwnd, true);
    sync_caret_timer(rt);
    let src = WeatherSource::from_config(&rt.state.config);
    let _ = rt.worker.tx.send(SystemCommand::SetWeatherSource(src));
    rt.state.dirty = true;
    ensure_anim_timer(rt);
}

unsafe fn sync_live_power(rt: &mut Runtime) {
    let info = read_power_status();
    let changed = rt.state.sync_power_events(&info);
    rt.state.live.power = info;
    if changed {
        rt.state.dirty = true;
        if !rt.state.should_hide() {
            ensure_visible(rt);
        }
        ensure_anim_timer(rt);
    }
}

fn resolve_initial_monitor(hwnd: HWND, config: &AppConfig) -> (HMONITOR, RECT, f32) {
    match config.monitor_mode {
        MonitorMode::FollowActive => foreground_monitor(hwnd)
            .or_else(cursor_monitor)
            .unwrap_or_else(|| resolve_target_monitor(None)),
        MonitorMode::Primary => resolve_target_monitor(None),
        MonitorMode::Pinned => resolve_target_monitor(config.preferred_monitor.as_deref()),
    }
}

unsafe fn commit_target_monitor(
    rt: &mut Runtime,
    target_hmon: HMONITOR,
    mon: RECT,
    dpi_scale: f32,
) {
    let changed_hmon = rt.target_hmon != target_hmon;
    rt.target_hmon = target_hmon;
    rt.monitor_rect = mon;
    rt.dpi_scale = dpi_scale;
    rt.state.active_monitor_width_dips = ((mon.right - mon.left) as f32 / dpi_scale).max(320.0);
    rt.state.active_monitor_device = device_name_for_hmon(target_hmon).unwrap_or_default();
    if changed_hmon && rt.state.brightness_monitor_override.is_none() {
        rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
        rt.adjustments.forget(AdjustmentKind::Brightness);
        rt.state.live.brightness_target = None;
        let is_primary = rt
            .state
            .monitors
            .iter()
            .find(|m| {
                m.device_name
                    .eq_ignore_ascii_case(&rt.state.active_monitor_device)
            })
            .is_some_and(|m| m.is_primary);
        let _ = rt.worker.tx.send(SystemCommand::SetTargetMonitor {
            hmon_raw: target_hmon.0 as isize,
            is_primary,
        });
    }
    rt.state.fullscreen_active = is_fullscreen_app_active(rt.hwnd, target_hmon);
    rt.renderer.invalidate_surface();
    rt.render_retry_after = None;
    rt.state.dirty = true;
    sync_window_visibility(rt);
    ensure_anim_timer(rt);
}

unsafe fn apply_target_monitor(
    rt: &mut Runtime,
    target_hmon: HMONITOR,
    mon: RECT,
    dpi_scale: f32,
) {
    if target_hmon == rt.target_hmon {
        rt.pending_monitor = None;
        rt.state.monitor_switching = false;
        commit_target_monitor(rt, target_hmon, mon, dpi_scale);
        return;
    }
    if rt.window_visible && rt.state.hide_progress < 0.92 {
        rt.pending_monitor = Some((target_hmon, mon, dpi_scale));
        rt.state.monitor_switching = true;
        rt.state.dirty = true;
        ensure_anim_timer(rt);
    } else {
        rt.pending_monitor = None;
        rt.state.monitor_switching = false;
        commit_target_monitor(rt, target_hmon, mon, dpi_scale);
    }
}

unsafe fn refresh_target_monitor(rt: &mut Runtime, refresh_list: bool) {
    if refresh_list {
        rt.state.monitors = list_monitors();
        let probe_list: Vec<(String, isize, bool)> = rt
            .state
            .monitors
            .iter()
            .filter_map(|m| {
                hmon_for_device(&m.device_name)
                    .map(|h| (m.device_name.clone(), h.0 as isize, m.is_primary))
            })
            .collect();
        let _ = rt
            .worker
            .tx
            .send(SystemCommand::ProbeBrightnessMonitors(probe_list));
    }
    let (target_hmon, mon, dpi_scale) = resolve_initial_monitor(rt.hwnd, &rt.state.config);
    apply_target_monitor(rt, target_hmon, mon, dpi_scale);
}

unsafe fn cycle_to_next_monitor(rt: &mut Runtime) {
    let Some((hmon, mon, dpi_scale, device_name)) = next_monitor_after(rt.target_hmon) else {
        return;
    };
    rt.state.monitors = list_monitors();
    rt.state.config.monitor_mode = MonitorMode::Pinned;
    rt.state.config.preferred_monitor = Some(device_name);
    rt.state.config.save();
    apply_target_monitor(rt, hmon, mon, dpi_scale);
}

unsafe fn sync_global_hotkey(hwnd: HWND, state: &mut AppState) {
    let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
    if let Some((mods, vk)) = state.config.toggle_hotkey.registration() {
        match RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, HOT_KEY_MODIFIERS(mods), vk) {
            Ok(()) => state.hotkey_error = None,
            Err(_) => {
                state.hotkey_error =
                    Some("Already in use by another app".to_string());
            }
        }
    } else {
        state.hotkey_error = None;
    }
    // Register Ctrl+Alt+M to cycle Kaze to the next connected monitor.
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_NOREPEAT: u32 = 0x4000;
    const VK_M: u32 = 0x4D;
    let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_MONITOR_ID);
    let _ = RegisterHotKey(
        hwnd,
        HOTKEY_CYCLE_MONITOR_ID,
        HOT_KEY_MODIFIERS(MOD_CONTROL | MOD_ALT | MOD_NOREPEAT),
        VK_M,
    );
}

unsafe fn sync_adjustment_hotkeys(hwnd: HWND, state: &mut AppState) {
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_HOTKEY_ALREADY_REGISTERED};
    use windows::core::HRESULT;
    state.adjustment_hotkey_error = None;
    for (id, vk, _, _) in LEVEL_HOTKEYS {
        let _ = UnregisterHotKey(hwnd, id);
        if let Some(modifiers) = state.config.adjustment_hotkeys.modifiers() {
            if let Err(error) = RegisterHotKey(hwnd, id, HOT_KEY_MODIFIERS(modifiers), vk) {
                let message = if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0) {
                    "Some keys already in use"
                } else if error.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) {
                    "Windows blocked shortcut registration"
                } else {
                    "Could not register some shortcuts"
                };
                state.adjustment_hotkey_error = Some(message);
            }
        }
    }
}

fn reconcile_shortcut_levels(
    dispatch: &mut AdjustmentDispatch,
    state: &mut AppState,
    next: &mut crate::sys::worker::LiveSnapshot,
) {
    for kind in [AdjustmentKind::Volume, AdjustmentKind::Brightness] {
        let waiting = dispatch.waiting(kind);
        let Some(request) = *waiting else { continue; };
        let result = match kind {
            AdjustmentKind::Volume => next.shortcut_volume,
            AdjustmentKind::Brightness => next.shortcut_brightness,
        };
        if result.sequence < request.sequence {
            match kind {
                AdjustmentKind::Volume => {
                    next.audio.volume = state.live.audio.volume;
                    next.audio.muted = state.live.audio.muted;
                }
                AdjustmentKind::Brightness => next.controls.brightness = state.live.controls.brightness,
            }
        } else {
            *waiting = None;
            if !result.applied && state.active_adjustment().is_none() {
                state.show_adjustment(kind, None);
            } else if let Some(feedback) = state.adjustment_feedback.as_mut().filter(|feedback| feedback.kind == kind) {
                feedback.percent = if result.applied {
                    match kind {
                        AdjustmentKind::Volume => Some(if next.audio.muted { 0 } else { (next.audio.volume * 100.0).round() as u8 }),
                        AdjustmentKind::Brightness => next.controls.brightness,
                    }
                } else { None };
            }
        }
    }
}

fn brightness_shortcut_target(rt: &Runtime) -> Option<(isize, bool)> {
    if let Some(device) = rt.state.brightness_monitor_override.as_deref() {
        let monitor = rt.state.monitors.iter().find(|monitor| monitor.device_name.eq_ignore_ascii_case(device))?;
        let handle = hmon_for_device(device)?;
        Some((handle.0 as isize, monitor.is_primary))
    } else {
        let primary = rt.state.monitors.iter().find(|monitor| monitor.device_name.eq_ignore_ascii_case(&rt.state.active_monitor_device))
            .is_some_and(|monitor| monitor.is_primary);
        Some((rt.target_hmon.0 as isize, primary))
    }
}

unsafe fn adjust_level(rt: &mut Runtime, kind: AdjustmentKind, delta: i32) {
    if rt.state.active_drag.is_some() { return; }
    let (current, monitor) = match kind {
        AdjustmentKind::Volume => (Some(if rt.state.live.audio.muted { 0 } else { (rt.state.live.audio.volume * 100.0).round() as u8 }), None),
        AdjustmentKind::Brightness => {
            let monitor = brightness_shortcut_target(rt);
            (rt.state.live.controls.brightness.filter(|_| monitor.is_some() && monitor == rt.state.live.brightness_target), monitor)
        }
    };
    let percent = current.map(|current| (i32::from(current) + delta).clamp(0, 100) as u8);
    if let Some(value) = percent.filter(|value| Some(*value) != current) {
        match kind {
            AdjustmentKind::Volume => {
                rt.state.live.audio.volume = value as f32 / 100.0;
                if value > 0 { rt.state.live.audio.muted = false; }
            }
            AdjustmentKind::Brightness => rt.state.live.controls.brightness = Some(value),
        }
        rt.adjustments.stage(kind, value, monitor);
        rt.adjustments.flush(&rt.worker.tx, Instant::now(), false);
    }
    rt.state.show_adjustment(kind, percent);
    ensure_visible(rt);
    ensure_anim_timer(rt);
}

fn handle_common_text_keydown(
    rt: &mut Runtime,
    field_id: u8,
    len: usize,
    vk: u16,
    ctrl: bool,
    shift: bool,
) -> bool {
    let mut handled = true;
    let mut changed = false;

    if ctrl {
        const VK_A: u16 = b'A' as u16;
        const VK_C: u16 = b'C' as u16;
        const VK_X: u16 = b'X' as u16;
        const VK_V: u16 = b'V' as u16;
        match vk {
            VK_A => {
                rt.state.text_edit.select_all(len);
                rt.state.dirty = true;
                return true;
            }
            VK_C | VK_X => {
                let is_cut = vk == VK_X;
                // Do not leak hidden Wi-Fi passwords to the clipboard.
                if field_id == 3 && !rt.state.wifi_password_visible {
                    return true;
                }
                let copied = match field_id {
                    1 => rt.state.text_edit.selection().map(|(s, e)| {
                        let s = s.min(rt.state.feedback_message.len());
                        let e = e.min(rt.state.feedback_message.len());
                        String::from_utf16_lossy(&rt.state.feedback_message[s..e])
                    }),
                    2 => rt.state.text_edit.selected_text(&rt.state.hex_buffer).map(str::to_string),
                    3 => rt.state.text_edit.selected_text(&rt.state.wifi_password).map(str::to_string),
                    4 => rt.state.text_edit.selected_text(&rt.state.city_buffer).map(str::to_string),
                    5 => rt.state.text_edit.selected_text(&rt.state.clip_search).map(str::to_string),
                    6 => rt.state.text_edit.selected_text(&rt.state.todo_buffer).map(str::to_string),
                    7 => rt.state.text_edit.selected_text(&rt.state.apps_search).map(str::to_string),
                    _ => None,
                };
                if let Some(text) = copied {
                    let _ = crate::sys::clipboard::write_system_text(&text);
                    if is_cut {
                        changed = match field_id {
                            1 => rt.state.text_edit.delete_selection_u16(&mut rt.state.feedback_message),
                            2 => rt.state.text_edit.delete_selection(&mut rt.state.hex_buffer),
                            3 => rt.state.text_edit.delete_selection(&mut rt.state.wifi_password),
                            4 => rt.state.text_edit.delete_selection(&mut rt.state.city_buffer),
                            5 => rt.state.text_edit.delete_selection(&mut rt.state.clip_search),
                            6 => rt.state.text_edit.delete_selection(&mut rt.state.todo_buffer),
                            7 => rt.state.text_edit.delete_selection(&mut rt.state.apps_search),
                            _ => false,
                        };
                    }
                }
            }
            VK_V => {
                if let Some(raw) = crate::sys::clipboard::read_system_text() {
                    let single_line: String = raw
                        .chars()
                        .filter(|c| !c.is_control() || *c == ' ')
                        .collect();
                    changed = match field_id {
                        1 => {
                            let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
                            let units: Vec<u16> = normalized.encode_utf16().collect();
                            rt.state.text_edit.insert_u16(&mut rt.state.feedback_message, &units, FEEDBACK_LIMIT)
                        }
                        2 => {
                            let hex: String = raw
                                .trim()
                                .trim_start_matches('#')
                                .chars()
                                .filter(|c| c.is_ascii_hexdigit())
                                .map(|c| c.to_ascii_uppercase())
                                .collect();
                            rt.state.text_edit.insert_str(&mut rt.state.hex_buffer, &hex, 6)
                        }
                        3 => rt.state.text_edit.insert_str(&mut rt.state.wifi_password, &single_line, 64),
                        4 => rt.state.text_edit.insert_str(&mut rt.state.city_buffer, &single_line, 64),
                        5 => rt.state.text_edit.insert_str(&mut rt.state.clip_search, &single_line, 64),
                        6 => rt.state.text_edit.insert_str(&mut rt.state.todo_buffer, &single_line, 96),
                        7 => rt.state.text_edit.insert_str(&mut rt.state.apps_search, &single_line, 48),
                        _ => false,
                    };
                }
            }
            _ => handled = false,
        }
    } else if vk == VK_LEFT.0 {
        rt.state.text_edit.move_left(shift);
        rt.state.dirty = true;
    } else if vk == VK_RIGHT.0 {
        rt.state.text_edit.move_right(len, shift);
        rt.state.dirty = true;
    } else if vk == VK_HOME.0 {
        rt.state.text_edit.move_home(shift);
        rt.state.dirty = true;
    } else if vk == VK_END.0 {
        rt.state.text_edit.move_end(len, shift);
        rt.state.dirty = true;
    } else if vk == VK_BACK.0 {
        changed = match field_id {
            1 => rt.state.text_edit.backspace_u16(&mut rt.state.feedback_message),
            2 => rt.state.text_edit.backspace(&mut rt.state.hex_buffer),
            3 => rt.state.text_edit.backspace(&mut rt.state.wifi_password),
            4 => rt.state.text_edit.backspace(&mut rt.state.city_buffer),
            5 => rt.state.text_edit.backspace(&mut rt.state.clip_search),
            6 => rt.state.text_edit.backspace(&mut rt.state.todo_buffer),
            7 => rt.state.text_edit.backspace(&mut rt.state.apps_search),
            _ => false,
        };
    } else if vk == VK_DELETE.0 {
        changed = match field_id {
            1 => rt.state.text_edit.delete_forward_u16(&mut rt.state.feedback_message),
            2 => rt.state.text_edit.delete_forward(&mut rt.state.hex_buffer),
            3 => rt.state.text_edit.delete_forward(&mut rt.state.wifi_password),
            4 => rt.state.text_edit.delete_forward(&mut rt.state.city_buffer),
            5 => rt.state.text_edit.delete_forward(&mut rt.state.clip_search),
            6 => rt.state.text_edit.delete_forward(&mut rt.state.todo_buffer),
            7 => rt.state.text_edit.delete_forward(&mut rt.state.apps_search),
            _ => false,
        };
    } else {
        handled = false;
    }

    if changed {
        rt.state.dirty = true;
        match field_id {
            1 => rt.state.feedback_status = FeedbackStatus::Idle,
            2 => rt.state.hex_error = false,
            4 => {
                rt.state.city_highlight_idx = 0;
                schedule_city_search(rt);
            }
            5 => {
                rt.state.clip_scroll.target = 0.0;
                rt.state.clip_scroll.anim = 0.0;
            }
            7 => {
                rt.state.apps_scroll.target = 0.0;
                rt.state.apps_scroll.anim = 0.0;
            }
            _ => {}
        }
    }
    handled
}

unsafe fn expand_panel(rt: &mut Runtime, settings: bool) {
    let notice_was_pending = rt.state.release_notice_pending;
    rt.state.begin_expansion(settings);
    if notice_was_pending && rt.state.release_notice_active {
        rt.state.config.save();
    }
    ensure_visible(rt);
    sync_window_visibility(rt);
    let _ = rt.worker.tx.send(SystemCommand::RefreshNow);
    ensure_anim_timer(rt);
}

unsafe fn collapse_panel(rt: &mut Runtime) {
    rt.state.begin_collapse();
    rt.state.hex_input_active = false;
    rt.state.clip_search_active = false;
    rt.state.todo_input_active = false;
    rt.state.apps_search_active = false;
    rt.state.city_input_active = false;
    rt.state.city_search_due = None;
    rt.state.city_search_loading = false;
    rt.state.feedback_input_active = false;
    rt.state.wifi_password.clear();
    rt.state.wifi_password_active = false;
    rt.state.hex_error = false;
    let had_drag = rt.state.cancel_active_drag();
    let had_shelf_drag = rt.shelf_drag_pending.take().is_some();
    if had_drag || had_shelf_drag {
        let _ = ReleaseCapture();
    }
    rt.state.shelf_drag_hover = false;
    rt.state.pending_power = None;
    rt.state.peeking = false;
    set_no_activate(rt.hwnd, true);
    rt.state.dirty = true;
    ensure_anim_timer(rt);
}

unsafe fn handle_drag_move(rt: &mut Runtime, drag: ActiveDrag, dip_x: f32, dip_y: f32) {
    match drag {
        ActiveDrag::Frost => {
            if let Some(t) = AppState::slider_ratio(rt.state.frost_slider_rect, dip_x) {
                if (t - rt.state.config.glass_frost).abs() > 0.002 {
                    rt.state.config.glass_frost = t;
                    rt.state.frost_anim = t;
                    rt.state.dirty = true;
                }
            }
        }
        ActiveDrag::Volume => {
            let ratio = if rt.state.controls_view == ControlsSubView::AudioPicker {
                AppState::slider_ratio(rt.state.volume_slider_rect, dip_x)
            } else {
                AppState::vertical_slider_ratio(rt.state.volume_slider_rect, dip_y)
            };
            if let Some(t) = ratio {
                rt.state.live.audio.volume = t;
                rt.state.live.audio.muted = false;
                rt.state.volume_anim = t;
                rt.state.dirty = true;
                if (t - rt.last_volume_sent).abs() >= 0.015 {
                    rt.last_volume_sent = t;
                    let _ = rt.worker.tx.send(SystemCommand::SetVolume(t));
                }
            }
        }
        ActiveDrag::MicVolume => {
            if let Some(t) = AppState::slider_ratio(rt.state.mic_volume_slider_rect, dip_x) {
                rt.state.live.audio.mic_volume = t;
                rt.state.live.audio.mic_muted = false;
                rt.state.mic_volume_anim = t;
                rt.state.dirty = true;
                if (t - rt.last_mic_volume_sent).abs() >= 0.015 {
                    rt.last_mic_volume_sent = t;
                    let _ = rt.worker.tx.send(SystemCommand::SetMicVolume(t));
                }
            }
        }
        ActiveDrag::Brightness => {
            if let Some(t) = AppState::vertical_slider_ratio(rt.state.brightness_slider_rect, dip_y) {
                let pct = (t * 100.0).round() as u8;
                rt.state.live.controls.brightness = Some(pct);
                rt.state.brightness_anim = t;
                rt.state.dirty = true;
                if rt.last_brightness_sent != Some(pct) {
                    rt.last_brightness_sent = Some(pct);
                    let _ = rt.worker.tx.send(SystemCommand::SetBrightness(pct));
                }
            }
        }
        ActiveDrag::MediaSeek => {
            if let Some(t) = AppState::slider_ratio(rt.state.media_seek_rect, dip_x) {
                rt.state.media_seek_has_dragged = true;
                rt.state.media_seek_preview_ratio = Some(t);
                rt.state.media_seek_anim.set(t);
                rt.state.media_seek_anim_init = true;
                rt.state.dirty = true;
            }
        }
        ActiveDrag::FocusWheel => {
            let dy = dip_y - rt.state.focus_wheel_drag_start_y;
            let row_h = crate::render::focus::WHEEL_ROW_HEIGHT;
            let next = (rt.state.focus_wheel_drag_start_val - dy / row_h).clamp(0.0, 59.0);
            rt.state.focus_wheel_pos = next;
            rt.state.focus_wheel_target = next.round().clamp(0.0, 59.0);
            let cur_h = ((rt.state.focus_duration_secs as f32 / 60.0).round() as u32) / 60;
            let mins = rt.state.focus_wheel_target as u32;
            let total_secs = (cur_h * 60 + mins).max(1) * 60;
            if rt.state.focus_duration_secs != total_secs {
                rt.state.focus_duration_secs = total_secs;
                rt.state.focus_remaining_secs = total_secs as f32;
                let seg0 = AppState::focus_segment_secs(
                    rt.state.focus_duration_secs,
                    rt.state.focus_break_count,
                    0,
                );
                rt.state.focus_phase_duration_secs = seg0;
                rt.state.focus_phase_remaining_secs = seg0 as f32;
            }
            rt.state.dirty = true;
        }
        ActiveDrag::FocusHourWheel => {
            let dy = dip_y - rt.state.focus_hour_wheel_drag_start_y;
            let row_h = crate::render::focus::WHEEL_ROW_HEIGHT;
            let next = (rt.state.focus_hour_wheel_drag_start_val - dy / row_h).clamp(0.0, 6.0);
            rt.state.focus_hour_wheel_pos = next;
            rt.state.focus_hour_wheel_target = next.round().clamp(0.0, 6.0);
            let cur_m = ((rt.state.focus_duration_secs as f32 / 60.0).round() as u32) % 60;
            let hours = rt.state.focus_hour_wheel_target as u32;
            let total_secs = (hours * 60 + cur_m).max(1) * 60;
            if rt.state.focus_duration_secs != total_secs {
                rt.state.focus_duration_secs = total_secs;
                rt.state.focus_remaining_secs = total_secs as f32;
                let seg0 = AppState::focus_segment_secs(
                    rt.state.focus_duration_secs,
                    rt.state.focus_break_count,
                    0,
                );
                rt.state.focus_phase_duration_secs = seg0;
                rt.state.focus_phase_remaining_secs = seg0 as f32;
            }
            rt.state.dirty = true;
        }
    }
}

unsafe fn handle_hit_action(rt: &mut Runtime, action: HitAction, dip_x: f32, dip_y: f32) {
    match action {
        HitAction::ExpandPill => expand_panel(rt, false),
        HitAction::ToggleAgentNotchPin => {
            rt.state.toggle_agent_notch_pin();
            rt.state.config.save();
            sync_window_visibility(rt);
            ensure_anim_timer(rt);
        }
        HitAction::DismissLiveEvent => {
            if rt.state.dismiss_active_live_event() {
                ensure_anim_timer(rt);
            }
        }
        HitAction::ToggleTodayActivityView => {
            rt.state.selected_agent_activity = None;
            rt.state.today_activity_view = !rt.state.today_activity_view;
            if rt.state.today_activity_view {
                rt.state.refresh_integration_status();
                rt.state.running_agent_apps = crate::sys::integrations::detect_running_agent_apps();
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::OpenAgentDetails(idx) => {
            rt.state.selected_agent_activity = rt.state.live_activities.get(idx).map(|a| a.session_id().to_string());
            rt.state.agent_timeline = false;
            rt.state.agent_timeline_page = 0;
            rt.state.trigger_agent_details_enter();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::CloseAgentDetails => {
            rt.state.selected_agent_activity = None;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleAgentTimeline => {
            rt.state.agent_timeline = !rt.state.agent_timeline;
            rt.state.agent_timeline_page = 0;
            rt.state.agent_timeline_page_slide.set(0.0);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::AgentSessionPage(step) => {
            let prev = rt.state.agent_session_page;
            let last = rt.state.sorted_working_station_indices().len().saturating_sub(1) / 2;
            let next = rt.state.agent_session_page.saturating_add_signed(step as isize).min(last);
            rt.state.agent_session_page = next;
            if next != prev {
                rt.state.agent_page_slide.set(if step > 0 { 1.0 } else { -1.0 });
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::AgentTimelinePage(step) => {
            let prev = rt.state.agent_timeline_page;
            let next = rt.state.agent_timeline_page.saturating_add_signed(step as isize);
            rt.state.agent_timeline_page = next;
            if next != prev {
                rt.state.agent_timeline_page_slide.set(if step > 0 { 1.0 } else { -1.0 });
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::DismissLiveActivity(idx) => {
            if let Some(id) = rt.state.live_activities.get(idx).map(|a| a.id.clone()) {
                if id.starts_with("hook:") && crate::sys::agents::hook_session_id(&id) == id {
                    rt.ipc.clear_hook_replies(&id);
                } else {
                    rt.ipc.clear_reply(&id);
                }
                if rt.state.remove_live_activity(&id) {
                    ensure_anim_timer(rt);
                }
            }
        }
        HitAction::OpenLiveActivityTarget(idx) => {
            if idx < rt.state.live_activities.len() {
                let act = rt.state.session_activity(idx);
                if !crate::sys::agents::focus_agent_window(
                    act.source,
                    act.target_hwnd,
                    act.target_url.as_deref(),
                ) {
                    rt.state.show_toast(format!("{} window not found", act.source.label()), false);
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                }
            }
        }
        HitAction::TriggerLiveActivityAction(key) => {
            let mut matches = rt.state.live_activities.iter().flat_map(|activity| {
                activity.actions.iter().filter_map(move |action| {
                    (crate::state::live_activity_action_key(&activity.id, &action.id) == key).then(|| (activity.id.clone(), action.id.clone()))
                })
            });
            if let Some((act_id, action_id)) = matches.next().filter(|_| matches.next().is_none()) {
                if action_id == "open_codex" {
                    let target = rt.state.live_activities.iter().find(|a| a.id == act_id).and_then(|a| a.target_hwnd);
                    if !crate::sys::agents::focus_agent_window(crate::state::LiveSource::Codex, target, None) {
                        rt.state.show_toast("Open Codex to review the request", false);
                    }
                    rt.state.dirty = true;
                } else if rt.ipc.send_reply(&act_id, &action_id) {
                    if let Some(activity) = rt.state.live_activities.iter_mut().find(|a| a.id == act_id) {
                        activity.actions.clear();
                        activity.detail = Some("Sending decision…".into());
                    }
                    rt.state.dirty = true;
                } else {
                    if act_id.contains(":approval:") {
                        rt.state.resolve_approval_notice(&act_id, Some(&action_id), false);
                    }
                    rt.state.remove_live_activity(&act_id);
                    rt.state.show_toast("Approval is no longer pending. Use the agent's permission prompt.", true);
                }
                ensure_anim_timer(rt);
            }
        }
        HitAction::ClearRecentLiveEvents => {
            rt.state.recent_live_events.clear();
            rt.state.live_recent_alpha.clear();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::FocusAgentSource(agent) => {
            let fallback = rt
                .state
                .live_activities
                .iter()
                .find(|a| a.source == agent)
                .and_then(|a| a.target_hwnd);
            if !crate::sys::agents::focus_agent_window(agent, fallback, None) {
                rt.state.show_toast(format!("{} isn't open right now", agent.label()), false);
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::OpenIntegrationsSettings => {
            rt.state.settings_open = true;
            rt.state.settings_section = SettingsSection::Integrations;
            rt.state.refresh_integration_status();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SelectIntegrationAgent(agent) => {
            if rt.state.selected_integration_agent != agent {
                rt.state.selected_integration_agent = agent;
                rt.state.trigger_integration_switch();
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ConnectIntegration(agent) => {
            match crate::sys::integrations::connect_agent(agent) {
                Ok(msg) => {
                    if !rt.state.config.live_agents_enabled {
                        rt.state.config.live_agents_enabled = true;
                        rt.state.config.save();
                        let _ = rt.worker.tx.send(SystemCommand::SetLiveAgentsEnabled(true));
                    }
                    rt.state.show_toast(msg, false);
                }
                Err(err) => rt.state.show_toast(err, true),
            }
            rt.state.refresh_integration_status();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::DisconnectIntegration(agent) => {
            match crate::sys::integrations::disconnect_agent(agent) {
                Ok(msg) => {
                    rt.state.last_agent_hook.remove(&agent);
                    rt.state.show_toast(msg, false);
                }
                Err(err) => rt.state.show_toast(err, true),
            }
            rt.state.refresh_integration_status();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::CopyIntegrationSnippet(agent) => {
            let snippet = crate::sys::integrations::snippet_for(agent);
            if crate::sys::integrations::copy_text_to_clipboard(&snippet) {
                rt.state.show_toast(format!("Copied {} snippet", agent.label()), false);
            } else {
                rt.state.show_toast("Failed to copy snippet", true);
            }
            ensure_anim_timer(rt);
        }
        HitAction::TestIntegrationPing(agent) => {
            let now = Instant::now();
            rt.state.push_live_event(crate::state::LiveEvent {
                id: format!("preview-ping-{}", agent.label().to_ascii_lowercase()),
                source: agent,
                state: crate::state::LiveItemState::Info,
                title: agent.label().to_string(),
                detail: Some("Sample preview notification".into()),
                progress: None,
                priority: 6,
                started: now,
                until: Some(now + Duration::from_millis(4000)),
                sticky: false,
                paused_remaining: None,
                actions: Vec::new(),
                target_hwnd: None,
                target_url: None,
                system_icon: None,
            });
            ensure_visible(rt);
            sync_window_visibility(rt);
            ensure_anim_timer(rt);
        }
        HitAction::OpenCodexHookReview => {
            if let Err(err) = crate::sys::integrations::open_codex_review_terminal() {
                rt.state.show_toast(err, true);
                ensure_anim_timer(rt);
            }
        }
        HitAction::Collapse => collapse_panel(rt),
        HitAction::SelectTab(tab) => {
            rt.state.select_tab(tab);
            set_no_activate(rt.hwnd, true);
            sync_window_visibility(rt);
            let _ = rt.worker.tx.send(SystemCommand::RefreshNow);
            ensure_anim_timer(rt);
        }
        HitAction::ToggleSettings => {
            rt.state.begin_view_change();
            if !rt.state.settings_open {
                rt.state.select_settings_section(SettingsSection::Appearance);
                maybe_check_feedback_replies(rt, true);
            }
            rt.state.settings_open = !rt.state.settings_open;
            rt.state.tab_dir = if rt.state.settings_open { 1.0 } else { -1.0 };
            if !rt.state.settings_open {
                rt.state.hex_input_active = false;
                rt.state.hex_error = false;
                rt.state.city_input_active = false;
                rt.state.feedback_input_active = false;
            } else {
                rt.state.clip_search_active = false;
                rt.state.todo_input_active = false;
                rt.state.apps_search_active = false;
            }
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SelectSettingsSection(section) => {
            rt.state.select_settings_section(section);
            if section == SettingsSection::Feedback {
                rt.state.feedback_scroll.target = 0.0;
                rt.state.feedback_scroll.anim = 0.0;
                maybe_check_feedback_replies(rt, true);
            } else if section == SettingsSection::Integrations {
                rt.state.refresh_integration_status();
            }
            set_no_activate(rt.hwnd, true);
            ensure_anim_timer(rt);
        }
        HitAction::SetFeedbackKind(kind) => {
            if rt.state.feedback_status == FeedbackStatus::Sending {
                return;
            }
            rt.state.feedback_kind = kind;
            rt.state.feedback_status = FeedbackStatus::Idle;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::FocusFeedbackMessage => {
            if rt.state.feedback_status == FeedbackStatus::Sending {
                return;
            }
            rt.state.blur_text_inputs();
            rt.state.feedback_input_active = true;
            rt.state.reset_caret_blink();
            set_no_activate(rt.hwnd, false);
            sync_caret_timer(rt);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::DismissFeedbackReply(key) => {
            if rt.state.feedback_store.mark_reply_seen(key) {
                rt.state.feedback_store.save();
            }
            rt.state.feedback_scroll.target = 0.0;
            rt.state.feedback_scroll.anim = 0.0;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleSaveFeedbackReport(index) => {
            if rt.state.feedback_store.toggle_save_at(index) {
                rt.state.feedback_store.save();
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::SendFeedback => {
            if !feedback::configured() || rt.state.feedback_status == FeedbackStatus::Sending {
                return;
            }
            if feedback::cooldown_remaining(rt.state.feedback_cooldown_until, Instant::now()) > 0 {
                return;
            }
            let message = String::from_utf16_lossy(&rt.state.feedback_message);
            let message = message.trim();
            if message.is_empty() {
                return;
            }
            rt.state.feedback_input_active = false;
            set_no_activate(rt.hwnd, true);
            sync_caret_timer(rt);
            rt.state.feedback_last_sent_text = message.to_owned();
            rt.state.feedback_status = FeedbackStatus::Sending;
            if feedback::submit(
                rt.hwnd,
                rt.state.feedback_kind,
                message.to_owned(),
                Arc::clone(&rt.state.feedback_submit_slot),
            )
            .is_err()
            {
                rt.state.feedback_status = FeedbackStatus::Failed;
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::CheckForUpdates => {
            #[cfg(feature = "store")]
            {
                let _ = open_store_listing();
                rt.state.dirty = true;
            }
            #[cfg(not(feature = "store"))]
            {
                rt.state.update_confirm_open = false;
                rt.updater.request_check();
                rt.state.update_status = rt
                    .updater
                    .status()
                    .unwrap_or_else(UpdateStatus::Failed);
                rt.state.dirty = true;
            }
        }
        HitAction::InstallUpdate => {
            if matches!(rt.state.update_status, UpdateStatus::Available(_)) {
                rt.state.update_confirm_open = true;
                rt.state.dirty = true;
            }
        }
        HitAction::ConfirmInstallUpdate => {
            let was_prompt = rt.state.update_prompt_active;
            if was_prompt {
                rt.state.begin_view_change();
            }
            rt.state.update_confirm_open = false;
            rt.state.update_prompt_pending = false;
            rt.state.update_prompt_active = false;
            rt.updater.install_from_settings();
            rt.state.update_status = rt
                .updater
                .status()
                .unwrap_or_else(UpdateStatus::Failed);
            if was_prompt {
                rt.state.settings_open = true;
                rt.state.select_settings_section(SettingsSection::Updates);
                ensure_anim_timer(rt);
            }
            rt.state.dirty = true;
        }
        HitAction::CancelInstallUpdate => {
            rt.state.update_confirm_open = false;
            rt.state.dirty = true;
        }
        HitAction::OpenReleaseNotice => {
            rt.state.settings_open = false;
            rt.state.release_notice_active = true;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::OpenSponsor => {
            open_sponsor();
        }
        #[cfg(feature = "store")]
        HitAction::OpenStoreReview => {
            open_store_review();
        }
        HitAction::DismissReleaseNotice | HitAction::ReleaseNoticeFeedback => {
            let feedback = action == HitAction::ReleaseNoticeFeedback;
            rt.state.dismiss_release_notice(feedback);
            if feedback {
                maybe_check_feedback_replies(rt, true);
            }
            set_no_activate(rt.hwnd, true);
            ensure_anim_timer(rt);
        }
        HitAction::DismissUpdate => {
            let was_prompt = rt.state.update_prompt_active;
            if was_prompt {
                rt.state.begin_view_change();
            }
            rt.state.update_confirm_open = false;
            rt.state.update_prompt_pending = false;
            rt.state.update_prompt_active = false;
            rt.updater.dismiss_update();
            rt.state.update_status = rt
                .updater
                .status()
                .unwrap_or_else(UpdateStatus::Failed);
            if was_prompt {
                ensure_anim_timer(rt);
            }
            rt.state.dirty = true;
        }
        HitAction::SetVisibility(mode) => {
            rt.state.config.visibility_mode = mode;
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetToggleHotkey(hk) => {
            rt.state.config.toggle_hotkey = hk;
            rt.state.config.save();
            sync_global_hotkey(rt.hwnd, &mut rt.state);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetAdjustmentHotkeys(hotkeys) => {
            rt.state.config.adjustment_hotkeys = hotkeys;
            sync_adjustment_hotkeys(rt.hwnd, &mut rt.state);
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleTrackpadEdgeShortcuts => {
            let enabled = !rt.state.config.trackpad_edge_shortcuts;
            rt.state.config.trackpad_edge_shortcuts = enabled;
            rt.state.trackpad_registration_error = !TouchpadInput::register(rt.hwnd, enabled) && enabled;
            rt.touchpad = TouchpadInput::default();
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetPreferredMonitor(idx) => {
            // Use the snapshot shown when the row was clicked (avoids index mismatch on hot-plug).
            match idx {
                0 => {
                    rt.state.config.monitor_mode = MonitorMode::FollowActive;
                    rt.state.config.preferred_monitor = None;
                }
                1 => {
                    rt.state.config.monitor_mode = MonitorMode::Primary;
                    rt.state.config.preferred_monitor = None;
                }
                _ => {
                    if let Some(m) = rt.state.monitors.get(idx - 2) {
                        rt.state.config.monitor_mode = MonitorMode::Pinned;
                        rt.state.config.preferred_monitor = Some(m.device_name.clone());
                    } else {
                        return;
                    }
                }
            }
            rt.state.config.save();
            refresh_target_monitor(rt, true);
        }
        HitAction::SetPosture(posture) => {
            rt.state.config.posture = posture;
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetAppearanceMode(mode) => {
            rt.state.config.appearance_mode = mode;
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetLyricsBackdrop(style) => {
            rt.state.config.lyrics_backdrop = style;
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleLaunchOnStartup => {
            toggle_launch_on_startup(rt);
        }
        HitAction::FrostSlider => {
            rt.state.active_drag = Some(ActiveDrag::Frost);
            // Set target without snapping frost_anim so clicking empty track smoothly glides.
            // Subsequent mouse drags snap frost_anim 1:1 inside handle_drag_move.
            if let Some(t) = AppState::slider_ratio(rt.state.frost_slider_rect, dip_x) {
                rt.state.config.glass_frost = t;
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::VolumeSlider => {
            rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
            rt.adjustments.forget(AdjustmentKind::Volume);
            rt.state.active_drag = Some(ActiveDrag::Volume);
            // Set target without snapping volume_anim so clicking empty track animates smoothly;
            // dragging snaps 1:1 in handle_drag_move.
            let ratio = if rt.state.controls_view == ControlsSubView::AudioPicker {
                AppState::slider_ratio(rt.state.volume_slider_rect, dip_x)
            } else {
                AppState::vertical_slider_ratio(rt.state.volume_slider_rect, dip_y)
            };
            if let Some(t) = ratio {
                rt.state.live.audio.volume = t;
                rt.state.live.audio.muted = false;
                rt.last_volume_sent = t;
                let _ = rt.worker.tx.send(SystemCommand::SetVolume(t));
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::MicVolumeSlider => {
            rt.state.active_drag = Some(ActiveDrag::MicVolume);
            if let Some(t) = AppState::slider_ratio(rt.state.mic_volume_slider_rect, dip_x) {
                rt.state.live.audio.mic_volume = t;
                rt.state.live.audio.mic_muted = false;
                rt.last_mic_volume_sent = t;
                let _ = rt.worker.tx.send(SystemCommand::SetMicVolume(t));
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::BrightnessSlider => {
            rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
            rt.adjustments.forget(AdjustmentKind::Brightness);
            rt.state.active_drag = Some(ActiveDrag::Brightness);
            if let Some(t) = AppState::vertical_slider_ratio(rt.state.brightness_slider_rect, dip_y) {
                let pct = (t * 100.0).round() as u8;
                rt.state.live.controls.brightness = Some(pct);
                rt.last_brightness_sent = Some(pct);
                let _ = rt.worker.tx.send(SystemCommand::SetBrightness(pct));
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::CycleBrightnessMonitor(dir) => {
            let caps: Vec<(String, bool)> = rt
                .state
                .brightness_monitors()
                .into_iter()
                .map(|m| (m.device_name.clone(), m.is_primary))
                .collect();
            let count = caps.len();
            if count > 1 {
                let cur = rt.state.brightness_monitor_index();
                let next = (cur as isize + dir as isize).rem_euclid(count as isize) as usize;
                let (dev, is_primary) = caps[next].clone();
                if dev.eq_ignore_ascii_case(&rt.state.active_monitor_device) {
                    rt.state.brightness_monitor_override = None;
                } else {
                    rt.state.brightness_monitor_override = Some(dev.clone());
                }
                if let Some(hmon) = hmon_for_device(&dev) {
                    rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
                    rt.adjustments.forget(AdjustmentKind::Brightness);
                    rt.state.live.brightness_target = None;
                    let _ = rt.worker.tx.send(SystemCommand::SetTargetMonitor {
                        hmon_raw: hmon.0 as isize,
                        is_primary,
                    });
                }
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::SelectAccent(color) => {
            rt.state.config.accent = color;
            rt.state.config.accent_from_wallpaper = false;
            rt.state.config.save();
            rt.state.hex_input_active = false;
            rt.state.hex_error = false;
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::UseWallpaperAccent => {
            rt.state.config.accent_from_wallpaper = true;
            rt.state.config.save();
            rt.state.hex_input_active = false;
            rt.state.hex_error = false;
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::OpenCustomHexPrompt => {
            rt.state.city_input_active = false;
            rt.state.hex_input_active = true;
            rt.state.hex_buffer = rt
                .state
                .default_accent_rgb()
                .to_hex()
                .trim_start_matches('#')
                .to_string();
            rt.state.hex_error = false;
            set_no_activate(rt.hwnd, false);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleWeatherEnabled => {
            rt.state.config.weather_enabled = !rt.state.config.weather_enabled;
            rt.state.config.save();
            let src = WeatherSource::from_config(&rt.state.config);
            let _ = rt.worker.tx.send(SystemCommand::SetWeatherSource(src));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleWeatherAutoLocation => {
            rt.state.config.weather_auto_location = !rt.state.config.weather_auto_location;
            rt.state.config.save();
            let src = WeatherSource::from_config(&rt.state.config);
            let _ = rt.worker.tx.send(SystemCommand::SetWeatherSource(src));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::FocusCityInput => {
            rt.state.blur_text_inputs();
            rt.state.city_input_active = true;
            rt.state.city_buffer = rt
                .state
                .config
                .weather_city
                .split(',')
                .next()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            rt.state.city_highlight_idx = 0;
            rt.state.reset_caret_blink();
            set_no_activate(rt.hwnd, false);
            sync_caret_timer(rt);
            if rt.state.city_buffer.trim().chars().count() >= 2
                && !rt
                    .state
                    .live
                    .city_search
                    .query
                    .eq_ignore_ascii_case(rt.state.city_buffer.trim())
            {
                let q = rt.state.city_buffer.trim().to_string();
                trigger_city_search_now(rt, q);
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SelectCitySuggestion(idx) => {
            apply_city_suggestion(rt, idx);
        }
        HitAction::ClearManualCity => {
            rt.state.config.weather_city.clear();
            rt.state.config.weather_lat = None;
            rt.state.config.weather_lon = None;
            rt.state.city_buffer.clear();
            rt.state.city_input_active = false;
            rt.state.city_search_due = None;
            rt.state.city_search_loading = false;
            rt.state.config.save();
            set_no_activate(rt.hwnd, true);
            sync_caret_timer(rt);
            let src = WeatherSource::from_config(&rt.state.config);
            let _ = rt.worker.tx.send(SystemCommand::SetWeatherSource(src));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::OpenWeatherSettings => {
            rt.state.begin_view_change();
            rt.state.select_settings_section(SettingsSection::Privacy);
            rt.state.settings_open = true;
            rt.state.tab_dir = 1.0;
            rt.state.clip_search_active = false;
            rt.state.todo_input_active = false;
            rt.state.apps_search_active = false;
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleClipboardEnabled => {
            let next = !rt.state.config.clipboard_enabled;
            rt.state.config.clipboard_enabled = next;
            rt.state.config.clipboard_prompt_dismissed = true;
            rt.state.config.save();
            let _ = rt.worker.tx.send(SystemCommand::SetClipboardEnabled(next));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleLiveAgentsEnabled => {
            let next = !rt.state.config.live_agents_enabled;
            rt.state.config.live_agents_enabled = next;
            rt.state.config.save();
            if !next {
                rt.state.today_activity_view = false;
                rt.state.selected_agent_activity = None;
                rt.state.live_activities.retain(|a| !a.source.is_agent());
                rt.state.live_events.retain(|e| !e.source.is_agent());
                rt.state.recent_live_events.retain(|e| !e.source.is_agent());
                rt.state.pending_agent_prompts.clear();
                rt.state.compact_activity_id = None;
                rt.ipc.clear_orphan_hook_replies(&rt.state.live_activities);
                rt.state.sync_compact_pages();
            } else {
                rt.state.refresh_integration_status();
            }
            let _ = rt.worker.tx.send(SystemCommand::SetLiveAgentsEnabled(next));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleLyricsEnabled => {
            let next = !rt.state.config.lyrics_enabled;
            rt.state.config.lyrics_enabled = next;
            rt.state.config.save();
            let _ = rt.worker.tx.send(SystemCommand::SetLyricsEnabled(next));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleAutoUpdateChecks => {
            #[cfg(not(feature = "store"))]
            {
                let next = !rt.state.config.auto_update_checks;
                rt.state.config.auto_update_checks = next;
                rt.state.config.save();
                rt.updater.set_auto_checks(next);
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::ToggleTimerSound => {
            rt.state.config.timer_sound_enabled = !rt.state.config.timer_sound_enabled;
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::EnableClipboardFromPrompt => {
            rt.state.config.clipboard_enabled = true;
            rt.state.config.clipboard_prompt_dismissed = true;
            rt.state.config.save();
            let _ = rt.worker.tx.send(SystemCommand::SetClipboardEnabled(true));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::DismissClipboardPrompt => {
            rt.state.config.clipboard_enabled = false;
            rt.state.config.clipboard_prompt_dismissed = true;
            rt.state.config.save();
            let _ = rt.worker.tx.send(SystemCommand::SetClipboardEnabled(false));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleWifi => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleWifi);
        }
        HitAction::ToggleBluetooth => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleBluetooth);
        }
        HitAction::OpenWifiPicker => {
            if rt.state.controls_view != ControlsSubView::WifiPicker {
                rt.state.tab_dir = 1.0;
                rt.state.begin_view_change();
                rt.state.controls_view = ControlsSubView::WifiPicker;
            }
            rt.state.picker_scroll.target = 0.0;
            rt.state.picker_scroll.anim = 0.0;
            rt.state.selected_wifi_ssid = None;
            rt.state.wifi_password.clear();
            rt.state.wifi_password_active = false;
            rt.state.wifi_password_visible = false;
            rt.state.spring_picker_detail.set(0.0);
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            set_no_activate(rt.hwnd, true);
            let _ = rt.worker.tx.send(SystemCommand::ScanWifi(true));
            ensure_anim_timer(rt);
        }
        HitAction::OpenBluetoothPicker => {
            if rt.state.controls_view != ControlsSubView::BluetoothPicker {
                rt.state.tab_dir = 1.0;
                rt.state.begin_view_change();
                rt.state.controls_view = ControlsSubView::BluetoothPicker;
            }
            rt.state.picker_scroll.target = 0.0;
            rt.state.picker_scroll.anim = 0.0;
            rt.state.selected_bluetooth_address = None;
            rt.state.spring_picker_detail.set(0.0);
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::ScanBluetooth(false));
            ensure_anim_timer(rt);
        }
        HitAction::OpenAudioPicker => {
            if rt.state.controls_view != ControlsSubView::AudioPicker {
                rt.state.tab_dir = 1.0;
                rt.state.begin_view_change();
                rt.state.controls_view = ControlsSubView::AudioPicker;
            }
            rt.state.picker_scroll.target = 0.0;
            rt.state.picker_scroll.anim = 0.0;
            rt.state.audio_out_scroll.target = 0.0;
            rt.state.audio_out_scroll.anim = 0.0;
            rt.state.audio_in_scroll.target = 0.0;
            rt.state.audio_in_scroll.anim = 0.0;
            rt.state.audio_out_pill_init = false;
            rt.state.audio_in_pill_init = false;
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::RefreshAudioDevices);
            ensure_anim_timer(rt);
        }
        HitAction::CloseControlsSubView => {
            if rt.state.controls_view != ControlsSubView::Main {
                rt.state.tab_dir = -1.0;
                rt.state.begin_view_change();
                rt.state.controls_view = ControlsSubView::Main;
            }
            rt.state.picker_scroll.target = 0.0;
            rt.state.audio_out_scroll.target = 0.0;
            rt.state.audio_in_scroll.target = 0.0;
            rt.state.wifi_password.clear();
            rt.state.wifi_password_active = false;
            rt.state.wifi_password_visible = false;
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::RefreshWifi => {
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::ScanWifi(true));
            ensure_anim_timer(rt);
        }
        HitAction::RefreshBluetooth => {
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::ScanBluetooth(true));
            ensure_anim_timer(rt);
        }
        HitAction::RefreshAudioDevices => {
            rt.state.live.picker_scanning = true;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::RefreshAudioDevices);
            ensure_anim_timer(rt);
        }
        HitAction::OpenSoundSettings => {
            let _ = rt.worker.tx.send(SystemCommand::OpenSoundSettings);
        }
        HitAction::SelectWifiIdx(idx) => {
            if let Some(ssid) = rt
                .state
                .live
                .wifi_networks
                .get(idx)
                .map(|network| network.ssid.clone())
            {
                if rt.state.selected_wifi_ssid.as_deref() != Some(ssid.as_str()) {
                    rt.state.selected_wifi_ssid = Some(ssid);
                    rt.state.wifi_password.clear();
                    rt.state.wifi_password_active = false;
                    rt.state.wifi_password_visible = false;
                    rt.state.spring_picker_detail.set(0.0);
                    set_no_activate(rt.hwnd, true);
                }
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::SelectBluetoothIdx(idx) => {
            if let Some(address) = rt
                .state
                .live
                .bt_devices
                .get(idx)
                .map(|device| device.address)
            {
                if rt.state.selected_bluetooth_address != Some(address) {
                    rt.state.selected_bluetooth_address = Some(address);
                    rt.state.spring_picker_detail.set(0.0);
                }
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
        }
        HitAction::FocusWifiPassword => {
            rt.state.wifi_password_active = true;
            set_no_activate(rt.hwnd, false);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleWifiPasswordVisibility => {
            rt.state.wifi_password_visible = !rt.state.wifi_password_visible;
            rt.state.wifi_password_active = true;
            set_no_activate(rt.hwnd, false);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ConnectSelectedWifi => {
            let Some(ssid) = rt.state.selected_wifi_ssid.clone() else {
                return;
            };
            let Some(network) = rt
                .state
                .live
                .wifi_networks
                .iter()
                .find(|network| network.ssid == ssid)
                .cloned()
            else {
                return;
            };
            let target = format!("wifi:{ssid}");
            if !network.has_profile && !network.security_supported_by_kaze() {
                rt.state.live.picker_feedback = Some(PickerFeedback {
                    target,
                    message: format!(
                        "{} networks need Windows network settings to connect.",
                        network.security_label()
                    ),
                    status: PickerFeedbackStatus::Error,
                    allow_settings_fallback: true,
                });
            } else if network.security_requires_password()
                && !network.has_profile
                && rt.state.wifi_password.is_empty()
            {
                rt.state.live.picker_feedback = Some(PickerFeedback {
                    target,
                    message: "Enter the network password to connect.".to_string(),
                    status: PickerFeedbackStatus::Error,
                    allow_settings_fallback: false,
                });
            } else {
                let password = SecretString::new(std::mem::take(&mut rt.state.wifi_password));
                rt.state.live.picker_feedback = Some(PickerFeedback {
                    target,
                    message: format!("Connecting to {ssid}..."),
                    status: PickerFeedbackStatus::Working,
                    allow_settings_fallback: false,
                });
                rt.state.wifi_password_active = false;
                rt.state.wifi_password_visible = false;
                set_no_activate(rt.hwnd, true);
                let sent = rt.worker.tx.send(SystemCommand::ConnectWifi {
                    ssid,
                    profile: network.profile_name,
                    has_profile: network.has_profile,
                    auth_algorithm: network.auth_algorithm,
                    cipher_algorithm: network.cipher_algorithm,
                    password,
                });
                if sent.is_err() {
                    rt.state.live.picker_feedback = Some(PickerFeedback {
                        target: format!("wifi:{}", network.ssid),
                        message: "The Wi-Fi worker is unavailable.".to_string(),
                        status: PickerFeedbackStatus::Error,
                        allow_settings_fallback: false,
                    });
                }
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ActOnSelectedBluetooth => {
            let Some(address) = rt.state.selected_bluetooth_address else {
                return;
            };
            let Some(device) = rt
                .state
                .live
                .bt_devices
                .iter()
                .find(|device| device.address == address)
                .cloned()
            else {
                return;
            };
            let target = format!("bluetooth:{address:016X}");
            let command = if device.paired {
                rt.worker.tx.send(SystemCommand::ToggleBluetoothDevice {
                    address,
                    connected: device.connected,
                })
            } else {
                rt.worker
                    .tx
                    .send(SystemCommand::PairBluetoothDevice { address })
            };
            rt.state.live.picker_feedback = Some(PickerFeedback {
                target,
                message: if !device.paired {
                    "Pairing device...".to_string()
                } else if device.connected {
                    "Disconnecting device...".to_string()
                } else {
                    "Connecting device...".to_string()
                },
                status: PickerFeedbackStatus::Working,
                allow_settings_fallback: false,
            });
            if command.is_err() {
                rt.state.live.picker_feedback = Some(PickerFeedback {
                    target: format!("bluetooth:{address:016X}"),
                    message: "The Bluetooth worker is unavailable.".to_string(),
                    status: PickerFeedbackStatus::Error,
                    allow_settings_fallback: !device.paired,
                });
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::OpenWifiSettings => {
            let _ = rt.worker.tx.send(SystemCommand::OpenWifiSettings);
        }
        HitAction::OpenBluetoothSettings => {
            let _ = rt.worker.tx.send(SystemCommand::OpenBluetoothSettings);
        }
        HitAction::SelectAudioOutput(idx) => {
            if let Some(dev) = rt.state.live.audio.outputs.get(idx).cloned() {
                if !dev.is_default {
                    for item in &mut rt.state.live.audio.outputs {
                        item.is_default = item.id == dev.id;
                    }
                    rt.state.live.audio.device_name = dev.name.clone();
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                    let _ = rt
                        .worker
                        .tx
                        .send(SystemCommand::SetDefaultAudioOutput(dev.id));
                }
            }
        }
        HitAction::SelectAudioInput(idx) => {
            if let Some(dev) = rt.state.live.audio.inputs.get(idx).cloned() {
                if !dev.is_default {
                    for item in &mut rt.state.live.audio.inputs {
                        item.is_default = item.id == dev.id;
                    }
                    rt.state.live.audio.mic_device_name = dev.name.clone();
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                    let _ = rt
                        .worker
                        .tx
                        .send(SystemCommand::SetDefaultAudioInput(dev.id));
                }
            }
        }
        HitAction::ToggleMute => {
            rt.adjustments.flush(&rt.worker.tx, Instant::now(), true);
            rt.adjustments.forget(AdjustmentKind::Volume);
            // Optimistically flip mute so the volume bar starts gliding smoothly on frame 0.
            rt.state.live.audio.muted = !rt.state.live.audio.muted;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
            let _ = rt.worker.tx.send(SystemCommand::ToggleMute);
        }
        HitAction::ToggleMicMute => {
            rt.state.live.audio.mic_muted = !rt.state.live.audio.mic_muted;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
            let _ = rt.worker.tx.send(SystemCommand::ToggleMicMute);
        }
        HitAction::ToggleNightLight => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleNightLight);
        }
        HitAction::ToggleDarkMode => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleDarkMode);
        }
        HitAction::ToggleKeepAwake => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleKeepAwake);
        }
        HitAction::ToggleKeepScreenOn => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleKeepScreenOn);
        }
        HitAction::MediaPlayPause => {
            let _ = rt.worker.tx.send(SystemCommand::MediaPlayPause);
        }
        HitAction::MediaNext => {
            if rt.state.lyrics_mode {
                rt.state.arm_lyrics_hold();
            }
            let _ = rt.worker.tx.send(SystemCommand::MediaNext);
        }
        HitAction::MediaPrev => {
            if rt.state.lyrics_mode {
                rt.state.arm_lyrics_hold();
            }
            let _ = rt.worker.tx.send(SystemCommand::MediaPrev);
        }
        HitAction::MediaSeekBar => {
            if rt.state.can_seek_media() {
                if let Some(t) = AppState::slider_ratio(rt.state.media_seek_rect, dip_x) {
                    rt.state.active_drag = Some(ActiveDrag::MediaSeek);
                    rt.state.media_seek_has_dragged = false;
                    rt.state.media_seek_preview_ratio = Some(t);
                    rt.state.dirty = true;
                    ensure_anim_timer(rt);
                }
            }
        }
        HitAction::SeekLyricLine(idx) => {
            if rt.state.can_seek_media() {
                if let Some(line) = rt.state.live.lyrics.lines.get(idx) {
                    let target_secs = (line.time_secs - rt.state.lyric_offset_secs)
                        .clamp(0.0, rt.state.live.media.duration_secs);
                    rt.state.lyric_manual_scroll = None;
                    rt.state.lyric_returning = true;
                    rt.state.begin_media_seek(target_secs);
                    let _ = rt
                        .worker
                        .tx
                        .send(SystemCommand::MediaSeek(target_secs));
                }
            }
        }
        HitAction::ToggleLyrics => {
            rt.state.lyrics_mode = !rt.state.lyrics_mode;
            rt.state.active_lyric_idx = None;
            rt.state.spring_lyric.set(0.0);
            if rt.state.lyrics_mode {
                rt.state.lyric_scroll_pos = rt.state.active_lyric_target_pos();
                if !rt.state.has_synced_lyrics() {
                    rt.state.arm_lyrics_hold();
                }
            } else {
                rt.state.lyrics_hold_until = None;
            }
            rt.state.dirty = true;
            if !rt.state.should_hide() {
                ensure_visible(rt);
            }
            ensure_anim_timer(rt);
        }
        HitAction::ToggleLyricsLayout => {
            rt.state.begin_view_change();
            rt.state.tab_dir = if rt.state.config.lyrics_layout == LyricsLayout::Stacked { 1.0 } else { -1.0 };
            rt.state.config.lyrics_layout = match rt.state.config.lyrics_layout {
                LyricsLayout::Stacked => LyricsLayout::Split,
                LyricsLayout::Split => LyricsLayout::Stacked,
            };
            rt.state.config.save();
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleLyricsFullscreen => {
            let enter = !rt.state.lyrics_fullscreen;
            rt.state.lyrics_fullscreen = enter;
            rt.state.lyrics_fs_hud_last_move = Instant::now();
            rt.state.lyrics_fs_hud_alpha = 1.0;
            if !enter {
                rt.state.active_tab = TabId::Lyrics;
                rt.state.settings_open = false;
                rt.state.expanded = true;
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::EnableLyrics => {
            rt.state.config.lyrics_enabled = true;
            rt.state.config.save();
            let _ = rt.worker.tx.send(SystemCommand::SetLyricsEnabled(true));
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::NudgeLyrics(dir) => {
            rt.state.nudge_lyric_offset(dir);
            rt.state.active_lyric_idx = None;
            rt.state.spring_lyric.set(0.0);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::RequestPower(action) => {
            rt.state.pending_power = if rt.state.pending_power == Some(action) {
                None
            } else {
                Some(action)
            };
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::CancelPower => {
            rt.state.pending_power = None;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ConfirmPower => {
            if let Some(action) = rt.state.pending_power.take() {
                collapse_panel(rt);
                let _ = rt.worker.tx.send(SystemCommand::ExecutePower(action));
            }
        }
        HitAction::SetStatsSort(sort) => {
            rt.state.stats_sort = sort;
            rt.state.dirty = true;
            let _ = rt.worker.tx.send(SystemCommand::SetStatsSort(sort));
            let _ = rt.worker.tx.send(SystemCommand::RefreshNow);
            rt.state.dirty = true;
        }
        HitAction::ToggleSpeedTest => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleSpeedTest);
        }
        HitAction::FocusClipSearch => {
            rt.state.blur_text_inputs();
            rt.state.clip_search_active = true;
            rt.state.reset_caret_blink();
            set_no_activate(rt.hwnd, false);
            sync_caret_timer(rt);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ClearClipSearch => {
            rt.state.clip_search.clear();
            rt.state.clip_scroll.target = 0.0;
            rt.state.clip_scroll.anim = 0.0;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::SetClipFilter(filter) => {
            rt.state.clip_filter = filter;
            rt.state.clip_search_active = false;
            rt.state.clip_scroll.target = 0.0;
            rt.state.clip_scroll.anim = 0.0;
            set_no_activate(rt.hwnd, true);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ClearUnpinnedClips => {
            rt.state.clip_search_active = false;
            rt.state.clip_scroll.target = 0.0;
            rt.state.clip_scroll.anim = 0.0;
            set_no_activate(rt.hwnd, true);
            let _ = rt.worker.tx.send(SystemCommand::ClearUnpinnedClips);
        }
        HitAction::CopyClip(id) => {
            rt.state.clip_search_active = false;
            set_no_activate(rt.hwnd, true);
            rt.state.clip_copied_flash = None;
            if rt.worker.tx.send(SystemCommand::CopyClip(id)).is_err() {
                rt.state.show_toast("Could not copy this item.".to_string(), true);
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::TogglePinClip(id) => {
            let _ = rt.worker.tx.send(SystemCommand::TogglePinClip(id));
        }
        HitAction::DeleteClip(id) => {
            let _ = rt.worker.tx.send(SystemCommand::DeleteClip(id));
        }
        HitAction::ToggleTempUnit => {
            let _ = rt.worker.tx.send(SystemCommand::ToggleTempUnit);
        }
        HitAction::RefreshWeather => {
            let _ = rt.worker.tx.send(SystemCommand::RefreshWeather);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleWeatherInfo => {
            rt.state.weather_info_open = !rt.state.weather_info_open;
            rt.state.dirty = true;
        }
        HitAction::SetFocusPreset(secs) => {
            rt.state.set_focus_duration_secs(secs);
            ensure_anim_timer(rt);
        }
        HitAction::ToggleFocusTimer => {
            if rt.state.focus_running {
                let _ = rt.state.step_focus_timer();
            }
            rt.state.toggle_focus_timer();
            ensure_anim_timer(rt);
        }
        HitAction::ResetFocusTimer => {
            rt.state.reset_focus_timer();
            ensure_anim_timer(rt);
        }
        HitAction::OpenFocusSubView => {
            let was_on_today = rt.state.active_tab == TabId::Today && !rt.state.settings_open;
            if !was_on_today {
                rt.state.select_tab(TabId::Today);
            }
            if rt.state.today_view != TodaySubView::FocusTimer {
                rt.state.tab_dir = 1.0;
                if was_on_today {
                    rt.state.begin_view_change();
                }
                rt.state.today_view = TodaySubView::FocusTimer;
            }
            rt.state.focus_banner = None;
            rt.state.focus_banner_started = None;
            rt.state.focus_banner_until = None;
            rt.state.sync_focus_wheels_instant();
            rt.state.focus_wheel_accum = 0.0;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::CloseFocusSubView => {
            if rt.state.today_view != TodaySubView::Main {
                rt.state.tab_dir = -1.0;
                rt.state.begin_view_change();
                rt.state.today_view = TodaySubView::Main;
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::FocusBreakCountDelta(delta) => {
            let next = (rt.state.focus_break_count as i32 + delta).clamp(0, 6) as u32;
            rt.state.set_focus_break_count(next);
            ensure_anim_timer(rt);
        }
        HitAction::FocusBreakMinsDelta(delta) => {
            let cur = (rt.state.focus_break_duration_secs / 60) as i32;
            let next = (cur + delta).clamp(1, 30) as u32;
            rt.state.set_focus_break_mins(next);
            ensure_anim_timer(rt);
        }
        HitAction::SkipFocusPhase => {
            rt.state.skip_focus_phase();
            ensure_anim_timer(rt);
        }
        HitAction::FocusWheelStep(delta) => {
            let total_mins = (rt.state.focus_duration_secs as f32 / 60.0).round() as i32;
            let cur_h = (total_mins / 60) as u32;
            let next_m = ((total_mins % 60) + delta).clamp(0, 59) as u32;
            rt.state.set_focus_hours_mins(cur_h, next_m);
            ensure_anim_timer(rt);
        }
        HitAction::FocusWheelDrag => {
            rt.state.active_drag = Some(ActiveDrag::FocusWheel);
            rt.state.focus_wheel_drag_start_y = dip_y;
            rt.state.focus_wheel_drag_start_val = rt.state.focus_wheel_pos;
            let _ = SetCapture(rt.hwnd);
        }
        HitAction::FocusHourWheelStep(delta) => {
            let total_mins = (rt.state.focus_duration_secs as f32 / 60.0).round() as i32;
            let next_h = ((total_mins / 60) + delta).clamp(0, 6) as u32;
            let cur_m = (total_mins % 60) as u32;
            rt.state.set_focus_hours_mins(next_h, cur_m);
            ensure_anim_timer(rt);
        }
        HitAction::FocusHourWheelDrag => {
            rt.state.active_drag = Some(ActiveDrag::FocusHourWheel);
            rt.state.focus_hour_wheel_drag_start_y = dip_y;
            rt.state.focus_hour_wheel_drag_start_val = rt.state.focus_hour_wheel_pos;
            let _ = SetCapture(rt.hwnd);
        }
        HitAction::FocusTodoInput => {
            rt.state.blur_text_inputs();
            rt.state.todo_input_active = true;
            rt.state.reset_caret_blink();
            set_no_activate(rt.hwnd, false);
            sync_caret_timer(rt);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ToggleTodo(id) => {
            rt.state.todo_input_active = false;
            set_no_activate(rt.hwnd, true);
            let _ = rt.worker.tx.send(SystemCommand::ToggleTodo(id));
        }
        HitAction::DeleteTodo(id) => {
            let _ = rt.worker.tx.send(SystemCommand::DeleteTodo(id));
        }
        HitAction::ClearDoneTodos => {
            rt.state.todo_scroll.target = 0.0;
            rt.state.todo_scroll.anim = 0.0;
            let _ = rt.worker.tx.send(SystemCommand::ClearDoneTodos);
        }
        HitAction::FocusAppsSearch => {
            rt.state.blur_text_inputs();
            rt.state.apps_search_active = true;
            rt.state.reset_caret_blink();
            set_no_activate(rt.hwnd, false);
            sync_caret_timer(rt);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::ClearAppsSearch => {
            rt.state.apps_search.clear();
            rt.state.apps_scroll.target = 0.0;
            rt.state.apps_scroll.anim = 0.0;
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::RefreshApps => {
            let _ = rt.worker.tx.send(SystemCommand::RefreshApps);
        }
        HitAction::LaunchApp(id) => {
            collapse_panel(rt);
            let _ = rt.worker.tx.send(SystemCommand::LaunchApp(id));
        }
        HitAction::SelectWallpaper(id) => {
            if rt.state.wp_delete_mode {
                if !rt.state.wp_selected_for_delete.remove(&id) {
                    rt.state.wp_selected_for_delete.insert(id);
                }
                rt.state.dirty = true;
                ensure_anim_timer(rt);
                return;
            }
            let clicked_idx = rt.state.live.wallpapers.iter().position(|w| w.id == id);
            let is_centered = clicked_idx.is_some()
                && rt.state.wp_centered_index() == clicked_idx
                && (rt.state.wp_scroll_anim - rt.state.wp_scroll_target).abs() < 0.15;
            rt.state.wp_selected_id = Some(id);
            if is_centered {
                // Middle card is already selected; clicking it applies the wallpaper.
                let is_active = rt
                    .state
                    .live
                    .wallpapers
                    .iter()
                    .find(|w| w.id == id)
                    .is_some_and(|w| w.is_active);
                if !is_active {
                    let _ = rt.worker.tx.send(SystemCommand::SetWallpaper(id));
                }
            } else {
                // Side card: smoothly bring it to the middle (and auto-select it).
                rt.state.center_wallpaper_id(id);
                ensure_anim_timer(rt);
            }
        }
        HitAction::ToggleWallpaperAddMode => {
            let next = !rt.state.wp_add_mode;
            rt.state.wp_add_mode = next;
            rt.state.wp_add_drag_hover = false;
            if next {
                rt.state.wp_delete_mode = false;
                rt.state.wp_selected_for_delete.clear();
            }
            rt.wp_add_drop_active.store(next, Ordering::Release);
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::PickWallpaperFiles => {
            let _ = rt.worker.tx.send(SystemCommand::PickWallpaperFiles);
        }
        HitAction::ToggleWallpaperDeleteMode => {
            let next = !rt.state.wp_delete_mode;
            rt.state.wp_delete_mode = next;
            rt.state.wp_selected_for_delete.clear();
            if next {
                rt.state.wp_add_mode = false;
                rt.state.wp_add_drag_hover = false;
                rt.wp_add_drop_active.store(false, Ordering::Release);
            }
            rt.state.dirty = true;
            ensure_anim_timer(rt);
        }
        HitAction::DeleteSelectedWallpapers => {
            let ids: Vec<u64> = rt.state.wp_selected_for_delete.iter().copied().collect();
            if !ids.is_empty() {
                let _ = rt.worker.tx.send(SystemCommand::DeleteWallpapers(ids));
            }
            rt.state.wp_selected_for_delete.clear();
            rt.state.wp_delete_mode = false;
            rt.state.dirty = true;
        }
        HitAction::ApplyWallpaper => {
            let target = rt
                .state
                .wp_centered_index()
                .and_then(|idx| rt.state.live.wallpapers.get(idx).map(|w| w.id))
                .or(rt.state.wp_selected_id)
                .or_else(|| rt.state.live.wallpapers.first().map(|w| w.id));
            if let Some(id) = target {
                let _ = rt.worker.tx.send(SystemCommand::SetWallpaper(id));
            }
        }
        HitAction::RefreshWallpapers => {
            let _ = rt.worker.tx.send(SystemCommand::RefreshWallpapers);
        }
        HitAction::PickWallpaperFolder => {
            let _ = rt.worker.tx.send(SystemCommand::PickWallpaperFolder);
        }
        HitAction::ScrollWallpapers(step) => {
            if rt.state.live.wallpapers.len() > 1 {
                rt.state.scroll_wallpaper_by(step as f32, true);
                ensure_anim_timer(rt);
            }
        }
        HitAction::ToggleSelectShelfItem(id) => {
            if !rt.state.shelf_selected.remove(&id) {
                rt.state.shelf_selected.insert(id);
            }
            rt.state.dirty = true;
        }
        HitAction::ShelfItemDrag(id) => {
            if rt.state.shelf_selected.contains(&id) && !rt.state.shelf_selected.is_empty() {
                let paths: Vec<String> = rt
                    .state
                    .live
                    .shelf
                    .iter()
                    .filter(|i| rt.state.shelf_selected.contains(&i.id))
                    .map(|i| i.path.clone())
                    .collect();
                if !paths.is_empty() {
                    rt.shelf_drag_pending = Some((paths, (dip_x, dip_y)));
                }
            } else if let Some(item) = rt.state.live.shelf.iter().find(|i| i.id == id) {
                rt.shelf_drag_pending = Some((vec![item.path.clone()], (dip_x, dip_y)));
            }
        }
        HitAction::DragAllShelf => {
            let has_selection = !rt.state.shelf_selected.is_empty();
            let paths: Vec<String> = rt
                .state
                .live
                .shelf
                .iter()
                .filter(|i| !has_selection || rt.state.shelf_selected.contains(&i.id))
                .map(|i| i.path.clone())
                .collect();
            if !paths.is_empty() {
                rt.shelf_drag_pending = Some((paths, (dip_x, dip_y)));
            }
        }
        HitAction::RemoveShelfItem(id) => {
            rt.shelf_drag_pending = None;
            rt.state.shelf_selected.remove(&id);
            let _ = rt.worker.tx.send(SystemCommand::RemoveShelfItem(id));
        }
        HitAction::AddShelfFiles => {
            let _ = rt.worker.tx.send(SystemCommand::PickShelfFiles);
        }
        HitAction::ClearShelf => {
            rt.shelf_drag_pending = None;
            rt.state.shelf_selected.clear();
            rt.state.shelf_scroll.target = 0.0;
            rt.state.shelf_scroll.anim = 0.0;
            let _ = rt.worker.tx.send(SystemCommand::ClearShelf);
        }
    }
}

fn open_url(url: &'static str) {
    // Never call ShellExecuteW inside a RUNTIME borrow or synchronously on the UI thread:
    // launching a browser can pump messages back into WndProc and trigger a BorrowMutError
    // abort, and shell handlers can briefly block.
    std::thread::spawn(move || {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let _ = ShellExecuteW(
                None,
                windows::core::w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            );
            if hr.is_ok() {
                CoUninitialize();
            }
        }
    });
}

fn open_sponsor() {
    open_url("https://github.com/sponsors/andrews257");
}

#[cfg(feature = "store")]
fn open_store_listing() {
    open_url("ms-windows-store://pdp/?productid=9MWZGCNFKLJJ");
}

#[cfg(feature = "store")]
fn open_store_review() {
    open_url("ms-windows-store://review/?productid=9MWZGCNFKLJJ");
}

unsafe fn toggle_launch_on_startup(rt: &mut Runtime) {
    let next = !rt.state.config.launch_on_startup;
    if sync_startup_registration(next) {
        rt.state.config.launch_on_startup = next;
        rt.state.config.save();
    } else {
        rt.state
            .show_toast("Could not update Windows startup setting.", true);
    }
    rt.state.dirty = true;
    ensure_anim_timer(rt);
}

unsafe fn handle_tray_command(cmd: u32) {
    let mut quit_hwnd: Option<HWND> = None;
    RUNTIME.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(rt) = borrow.as_mut() else {
            return;
        };
        match cmd {
            CMD_TOGGLE_EXPAND => {
                if rt.state.expanded {
                    collapse_panel(rt);
                } else {
                    expand_panel(rt, false);
                }
            }
            CMD_OPEN_SETTINGS => expand_panel(rt, true),
            CMD_VIS_SMART => {
                rt.state.config.visibility_mode = VisibilityMode::SmartFullscreenHide;
                rt.state.config.save();
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
            CMD_VIS_ALWAYS => {
                rt.state.config.visibility_mode = VisibilityMode::AlwaysVisible;
                rt.state.config.save();
                rt.state.dirty = true;
                ensure_visible(rt);
                ensure_anim_timer(rt);
            }
            CMD_VIS_AUTOHIDE => {
                rt.state.config.visibility_mode = VisibilityMode::AutoHideTopHover;
                rt.state.config.save();
                rt.state.dirty = true;
                ensure_anim_timer(rt);
            }
            CMD_MON_FOLLOW => {
                rt.state.config.monitor_mode = MonitorMode::FollowActive;
                rt.state.config.preferred_monitor = None;
                rt.state.config.save();
                refresh_target_monitor(rt, true);
            }
            CMD_MON_PRIMARY => {
                rt.state.config.monitor_mode = MonitorMode::Primary;
                rt.state.config.preferred_monitor = None;
                rt.state.config.save();
                refresh_target_monitor(rt, true);
            }
            cmd if cmd >= CMD_MON_PIN_BASE && cmd < CMD_MON_PIN_BASE + 32 => {
                let idx = (cmd - CMD_MON_PIN_BASE) as usize;
                if let Some(m) = rt.state.monitors.get(idx) {
                    rt.state.config.monitor_mode = MonitorMode::Pinned;
                    rt.state.config.preferred_monitor = Some(m.device_name.clone());
                    rt.state.config.save();
                    refresh_target_monitor(rt, true);
                }
            }
            CMD_RESET_POSITION => {
                rt.state.reset_notch_position();
                rt.state.config.save();
                ensure_visible(rt);
                ensure_anim_timer(rt);
            }
            CMD_TOGGLE_STARTUP => {
                toggle_launch_on_startup(rt);
            }
            CMD_QUIT => {
                quit_hwnd = Some(rt.hwnd);
            }
            _ => {}
        }
    });
    if let Some(hwnd) = quit_hwnd {
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(test)]
mod swipe_tests {
    use super::WheelSwipeGate;
    use std::time::{Duration, Instant};

    #[test]
    fn swipe_gate_fires_once_per_gesture_even_with_long_inertia() {
        let mut gate = WheelSwipeGate::new();
        let mut now = Instant::now();
        let mut steps = Vec::new();
        // Long continuous right swipe + 1.5s inertia tail at 20ms intervals.
        for _ in 0..75 {
            if let Some(dir) = gate.feed(60.0, now) {
                steps.push(dir);
            }
            now += Duration::from_millis(20);
        }
        assert_eq!(steps, vec![1], "single continuous swipe must change only one page");

        // Tiny touchpad bounce-back during lock must not unlock.
        now += Duration::from_millis(16);
        assert_eq!(gate.feed(-8.0, now), None);
        now += Duration::from_millis(16);
        assert_eq!(gate.feed(120.0, now), None);

        // Lift fingers (>160ms pause), then swipe right again -> exactly one more page.
        now += Duration::from_millis(220);
        assert_eq!(gate.feed(80.0, now), None);
        now += Duration::from_millis(16);
        assert_eq!(gate.feed(80.0, now), Some(1));
        now += Duration::from_millis(16);
        assert_eq!(gate.feed(200.0, now), None);

        // Deliberate opposite-direction swipe unlocks cleanly.
        now += Duration::from_millis(16);
        assert_eq!(gate.feed(-140.0, now), Some(-1));
    }
}
