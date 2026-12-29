use crate::config::{MonitorMode, VisibilityMode};
use crate::sys::fullscreen::MonitorEntry;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    PostMessageW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, HICON,
    ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};
use windows::core::{w, PCWSTR};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;

pub const CMD_TOGGLE_EXPAND: u32 = 1001;
pub const CMD_OPEN_SETTINGS: u32 = 1002;
pub const CMD_VIS_SMART: u32 = 1003;
pub const CMD_VIS_ALWAYS: u32 = 1004;
pub const CMD_VIS_AUTOHIDE: u32 = 1005;
pub const CMD_TOGGLE_STARTUP: u32 = 1006;
pub const CMD_RESET_POSITION: u32 = 1007;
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
    christmas_hicon: Option<HICON>,
    seasonal: bool,
    light_taskbar: bool,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let light_taskbar = is_windows_taskbar_light();
        let hicon = create_kaze_tray_icon(light_taskbar);
        let nid = Self::build_nid(hwnd, hicon);
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Self {
            hwnd,
            hicon,
            christmas_hicon: None,
            seasonal: false,
            light_taskbar,
            added,
        }
    }

    fn current_hicon(&self) -> HICON {
        if self.seasonal {
            self.christmas_hicon.unwrap_or(self.hicon)
        } else {
            self.hicon
        }
    }

    /// Re-reads the Windows taskbar light/dark theme and updates the transparent tray glyph live.
    pub fn refresh_theme(&mut self) {
        let light = is_windows_taskbar_light();
        if light == self.light_taskbar {
            return;
        }
        self.light_taskbar = light;
        let old_std = self.hicon;
        self.hicon = create_kaze_tray_icon(light);
        let old_xmas = self.christmas_hicon.take();
        if self.seasonal {
            let icon = create_kaze_christmas_tray_icon(light);
            if !icon.0.is_null() {
                self.christmas_hicon = Some(icon);
            }
        }
        self.push_icon();
        unsafe {
            if !old_std.0.is_null() {
                let _ = DestroyIcon(old_std);
            }
            if let Some(icon) = old_xmas {
                if !icon.0.is_null() {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }

    fn push_icon(&self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_ICON,
                hIcon: self.current_hicon(),
                ..Default::default()
            };
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        }
    }

    /// Swaps between the standard Kaze tray icon and the transparent 32x32 Christmas icon live.
    /// The Christmas icon is created lazily and destroyed as soon as seasonal mode turns off.
    pub fn set_seasonal(&mut self, active: bool) {
        if self.seasonal == active {
            return;
        }
        self.seasonal = active;
        if active && self.christmas_hicon.is_none() {
            let icon = create_kaze_christmas_tray_icon(self.light_taskbar);
            if !icon.0.is_null() {
                self.christmas_hicon = Some(icon);
            }
        }
        self.push_icon();
        if !active {
            if let Some(icon) = self.christmas_hicon.take() {
                unsafe {
                    if !icon.0.is_null() {
                        let _ = DestroyIcon(icon);
                    }
                }
            }
        }
    }

    /// Re-registers the tray icon after Explorer restarts and broadcasts `TaskbarCreated`.
    pub fn re_add(&mut self) {
        let nid = Self::build_nid(self.hwnd, self.current_hicon());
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

            let reset_pos_label: Vec<u16> = "Reset notch to top center\0".encode_utf16().collect();
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_RESET_POSITION as usize,
                PCWSTR(reset_pos_label.as_ptr()),
            );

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
            if let Some(icon) = self.christmas_hicon.take() {
                if !icon.0.is_null() {
                    let _ = DestroyIcon(icon);
                }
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

/// Returns true when the Windows taskbar/system shell uses Light mode (`SystemUsesLightTheme == 1`).
pub fn is_windows_taskbar_light() -> bool {
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    status.is_ok() && val != 0
}

fn build_hicon_from_argb(pixels: &[u32; 32 * 32]) -> HICON {
    const SIZE: i32 = 32;
    unsafe {
        let color_bmp = CreateBitmap(SIZE, SIZE, 1, 32, Some(pixels.as_ptr() as *const _));
        let mask_bits = [0u8; ((SIZE * SIZE) / 8) as usize];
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

/// Transparent 32x32 ARGB Kaze tray glyph: white on dark taskbar, black on light taskbar.
fn create_kaze_tray_icon(light_taskbar: bool) -> HICON {
    let mut pixels = [0u32; 32 * 32];
    let fg: f32 = if light_taskbar { 14.0 } else { 250.0 };
    for (i, &alpha) in crate::sys::tray_glyphs::KAZE_GLYPH_ALPHA.iter().enumerate() {
        if alpha == 0 {
            continue;
        }
        let a = alpha as f32 / 255.0;
        let ch = (fg * a).round() as u32;
        pixels[i] = ((alpha as u32) << 24) | (ch << 16) | (ch << 8) | ch;
    }
    build_hicon_from_argb(&pixels)
}

/// Lazily builds a transparent 32x32 ARGB Christmas tray icon matching `assets/kaze-christmas.png`.
/// Body flips white/black with Windows taskbar theme while Santa hat, brim, and lights stay vivid.
fn create_kaze_christmas_tray_icon(light_taskbar: bool) -> HICON {
    let mut pixels = [0u32; 32 * 32];
    for (i, &(mut r, mut g, mut b, alpha, flip)) in
        crate::sys::tray_glyphs::KAZE_XMAS_GLYPH.iter().enumerate()
    {
        if alpha == 0 {
            continue;
        }
        if flip {
            let fg = if light_taskbar { 14 } else { 248 };
            r = fg;
            g = fg;
            b = fg;
        }
        let a = alpha as f32 / 255.0;
        let pr = (r as f32 * a).round() as u32;
        let pg = (g as f32 * a).round() as u32;
        let pb = (b as f32 * a).round() as u32;
        pixels[i] = ((alpha as u32) << 24) | (pr << 16) | (pg << 8) | pb;
    }
    build_hicon_from_argb(&pixels)
}
