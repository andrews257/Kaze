use crate::config::{MonitorMode, VisibilityMode};
use crate::sys::fullscreen::MonitorEntry;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    LoadImageW, PostMessageW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, HICON,
    ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};
use windows::core::{w, PCWSTR};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;

pub const CMD_TOGGLE_EXPAND: u32 = 1001;
pub const CMD_OPEN_SETTINGS: u32 = 1002;
pub const CMD_VIS_SMART: u32 = 1003;
pub const CMD_VIS_ALWAYS: u32 = 1004;
pub const CMD_VIS_AUTOHIDE: u32 = 1005;
pub const CMD_TOGGLE_STARTUP: u32 = 1006;
pub const CMD_MON_FOLLOW: u32 = 1020;
pub const CMD_MON_PRIMARY: u32 = 1021;
pub const CMD_MON_PIN_BASE: u32 = 1030;
pub const CMD_QUIT: u32 = 1099;

pub fn taskbar_created_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let hicon = load_embedded_tray_icon().unwrap_or_else(create_kaze_tray_icon);
        let nid = Self::build_nid(hwnd, hicon);
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Self { hwnd, hicon, added }
    }

    /// Re-registers the tray icon after Explorer restarts and broadcasts `TaskbarCreated`.
    pub fn re_add(&mut self) {
        let nid = Self::build_nid(self.hwnd, self.hicon);
        self.added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
    }

    fn build_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };

        let tip: Vec<u16> = "Kaze — Glass Control Hub".encode_utf16().collect();
        let copy_len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
        nid
    }

    /// Displays the tray context menu for `hwnd` without holding any borrow on app state,
    /// since `TrackPopupMenu` pumps a modal message loop that re-enters `wnd_proc`.
    pub fn show_context_menu_for_hwnd(
        hwnd: HWND,
        current_mode: VisibilityMode,
        expanded: bool,
        launch_on_startup: bool,
        monitor_mode: MonitorMode,
        preferred_monitor: Option<&str>,
        monitors: &[MonitorEntry],
    ) -> Option<u32> {
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return None;
            };

            let toggle_label: Vec<u16> = if expanded {
                "Collapse Kaze\0".encode_utf16().collect()
            } else {
                "Expand Kaze\0".encode_utf16().collect()
            };
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_TOGGLE_EXPAND as usize,
                PCWSTR(toggle_label.as_ptr()),
            );

            let settings_label: Vec<u16> = "Customize & Settings...\0".encode_utf16().collect();
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_OPEN_SETTINGS as usize,
                PCWSTR(settings_label.as_ptr()),
            );

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            append_check_item(
                hmenu,
                CMD_VIS_SMART,
                "Smart (hide in fullscreen / max)\0",
                current_mode == VisibilityMode::SmartFullscreenHide,
            );
            append_check_item(
                hmenu,
                CMD_VIS_ALWAYS,
                "Always visible\0",
                current_mode == VisibilityMode::AlwaysVisible,
            );
            append_check_item(
                hmenu,
                CMD_VIS_AUTOHIDE,
                "Auto-hide (top-edge hover)\0",
                current_mode == VisibilityMode::AutoHideTopHover,
            );

            if let Ok(mon_menu) = CreatePopupMenu() {
                append_check_item(
                    mon_menu,
                    CMD_MON_FOLLOW,
                    "Follow cursor & active monitor\0",
                    monitor_mode == MonitorMode::FollowActive,
                );
                append_check_item(
                    mon_menu,
                    CMD_MON_PRIMARY,
                    "Primary display\0",
                    monitor_mode == MonitorMode::Primary,
                );
                if !monitors.is_empty() {
                    let _ = AppendMenuW(mon_menu, MF_SEPARATOR, 0, PCWSTR::null());
                    for (idx, m) in monitors.iter().enumerate() {
                        let checked = monitor_mode == MonitorMode::Pinned
                            && preferred_monitor
                                .is_some_and(|p| m.device_name.eq_ignore_ascii_case(p));
                        let label = format!("{}\0", m.label);
                        append_check_item(mon_menu, CMD_MON_PIN_BASE + idx as u32, &label, checked);
                    }
                }
                let mon_title: Vec<u16> = "Monitor\0".encode_utf16().collect();
                let _ = AppendMenuW(
                    hmenu,
                    MF_POPUP,
                    mon_menu.0 as usize,
                    PCWSTR(mon_title.as_ptr()),
                );
            }

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            append_check_item(
                hmenu,
                CMD_TOGGLE_STARTUP,
                "Launch on Windows startup\0",
                launch_on_startup,
            );

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            let quit_label: Vec<u16> = "Quit Kaze\0".encode_utf16().collect();
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_QUIT as usize, PCWSTR(quit_label.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);

            if cmd.0 > 0 {
                Some(cmd.0 as u32)
            } else {
                None
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: 1,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.hicon.0.is_null() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

unsafe fn append_check_item(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: u32,
    text_nul: &str,
    checked: bool,
) {
    let wide: Vec<u16> = text_nul.encode_utf16().collect();
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    let _ = AppendMenuW(hmenu, flags, id as usize, PCWSTR(wide.as_ptr()));
}

fn load_embedded_tray_icon() -> Option<HICON> {
    unsafe {
        let hmod = GetModuleHandleW(None).ok()?;
        let handle = LoadImageW(
            hmod,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            32,
            32,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        if handle.0.is_null() {
            None
        } else {
            Some(HICON(handle.0))
        }
    }
}

/// Fallback: generates a crisp 32x32 ARGB tray icon for Kaze.
fn create_kaze_tray_icon() -> HICON {
    const SIZE: i32 = 32;
    let mut pixels = vec![0u32; (SIZE * SIZE) as usize];

    let cx = 15.5f32;
    let cy = 15.5f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt();

            // Dark circular badge with subtle mint ring
            let bg_alpha = (14.5 - d).clamp(0.0, 1.0);
            let ring = (1.0 - (d - 9.2).abs() / 1.4).clamp(0.0, 1.0);
            let inner_dot = (3.4 - d).clamp(0.0, 1.0);

            if bg_alpha > 0.0 {
                let mut r = 16.0f32;
                let mut g = 20.0f32;
                let mut b = 27.0f32;

                let highlight = ring.max(inner_dot * 0.9);
                r += (92.0 - r) * highlight;
                g += (224.0 - g) * highlight;
                b += (168.0 - b) * highlight;

                let a = (bg_alpha * 245.0).round() as u32;
                let pr = ((r * bg_alpha).round() as u32).min(255);
                let pg = ((g * bg_alpha).round() as u32).min(255);
                let pb = ((b * bg_alpha).round() as u32).min(255);

                pixels[(y * SIZE + x) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
            }
        }
    }

    unsafe {
        let color_bmp = CreateBitmap(SIZE, SIZE, 1, 32, Some(pixels.as_ptr() as *const _));
        let mask_bits = vec![0u8; ((SIZE * SIZE) / 8) as usize];
        let mask_bmp = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr() as *const _));

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        if !color_bmp.0.is_null() {
            let _ = DeleteObject(color_bmp);
        }
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp);
        }
        icon
    }
}
