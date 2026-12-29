use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible,
    IsZoomed,
};

const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

/// Metadata for a connected Windows display monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorEntry {
    pub device_name: String,
    pub label: String,
    pub rect: RECT,
    pub is_primary: bool,
}

#[derive(Clone)]
struct RawMonitor {
    hmon: HMONITOR,
    device_name: String,
    rect: RECT,
    is_primary: bool,
}

unsafe extern "system" fn enum_monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<RawMonitor>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, (&mut info.monitorInfo as *mut MONITORINFO).cast()).as_bool() {
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..len]);
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
        list.push(RawMonitor {
            hmon,
            device_name,
            rect: info.monitorInfo.rcMonitor,
            is_primary,
        });
    }
    BOOL(1)
}

fn enumerate_raw_monitors() -> Vec<RawMonitor> {
    let mut raw: Vec<RawMonitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_monitor_proc),
            LPARAM((&mut raw as *mut Vec<RawMonitor>) as isize),
        );
    }
    raw.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.rect.left.cmp(&b.rect.left))
            .then_with(|| a.rect.top.cmp(&b.rect.top))
            .then_with(|| a.device_name.cmp(&b.device_name))
    });
    raw
}

/// Lists connected monitors ordered with Primary first, then left-to-right.
pub fn list_monitors() -> Vec<MonitorEntry> {
    enumerate_raw_monitors()
        .into_iter()
        .enumerate()
        .map(|(idx, m)| {
            let w = m.rect.right - m.rect.left;
            let h = m.rect.bottom - m.rect.top;
            let label = if m.is_primary {
                format!("Display {} (Primary · {}×{})", idx + 1, w, h)
            } else {
                format!("Display {} ({}×{})", idx + 1, w, h)
            };
            MonitorEntry {
                device_name: m.device_name,
                label,
                rect: m.rect,
                is_primary: m.is_primary,
            }
        })
        .collect()
}

/// Resolves the index of the preferred monitor by device name, falling back to Primary.
pub fn resolve_monitor_index(monitors: &[MonitorEntry], preferred: Option<&str>) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    if let Some(pref) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(idx) = monitors
            .iter()
            .position(|m| m.device_name.eq_ignore_ascii_case(pref))
        {
            return Some(idx);
        }
    }
    monitors.iter().position(|m| m.is_primary).or(Some(0))
}

/// Resolves `(HMONITOR, rcMonitor, dpi_scale)` for a known monitor handle.
pub fn resolve_monitor_by_hmon(hmon: HMONITOR) -> Option<(HMONITOR, RECT, f32)> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            Some((hmon, info.rcMonitor, monitor_dpi_scale(hmon)))
        } else {
            None
        }
    }
}

/// Returns the monitor currently containing the mouse cursor, without full enumeration.
pub fn cursor_monitor() -> Option<(HMONITOR, RECT, f32)> {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        resolve_monitor_by_hmon(hmon)
    }
}

/// Returns the monitor hosting the current foreground window (ignoring Kaze itself).
pub fn foreground_monitor(self_hwnd: HWND) -> Option<(HMONITOR, RECT, f32)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == self_hwnd {
            return None;
        }
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        resolve_monitor_by_hmon(hmon)
    }
}

/// Resolves the monitor handle for a Win32 device name (e.g. `\\.\DISPLAY2`).
pub fn hmon_for_device(device_name: &str) -> Option<HMONITOR> {
    enumerate_raw_monitors()
        .into_iter()
        .find(|m| m.device_name.eq_ignore_ascii_case(device_name))
        .map(|m| m.hmon)
}

/// Returns the Win32 device name (e.g. `\\.\DISPLAY1`) for a monitor handle.
pub fn device_name_for_hmon(hmon: HMONITOR) -> Option<String> {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, (&mut info.monitorInfo as *mut MONITORINFO).cast()).as_bool() {
            let len = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            Some(String::from_utf16_lossy(&info.szDevice[..len]))
        } else {
            None
        }
    }
}

/// Returns the next connected monitor after `current` in left-to-right (primary-first) order.
pub fn next_monitor_after(current: HMONITOR) -> Option<(HMONITOR, RECT, f32, String)> {
    let raw = enumerate_raw_monitors();
    if raw.is_empty() {
        return None;
    }
    let idx = raw
        .iter()
        .position(|m| m.hmon == current)
        .map(|i| (i + 1) % raw.len())
        .unwrap_or(0);
    let m = &raw[idx];
    Some((m.hmon, m.rect, monitor_dpi_scale(m.hmon), m.device_name.clone()))
}

/// Resolves the target monitor handle, bounds (`rcMonitor`), and effective DPI scale.
/// Falls back to the primary monitor if `preferred` is `None` or unplugged.
pub fn resolve_target_monitor(preferred: Option<&str>) -> (HMONITOR, RECT, f32) {
    let raw = enumerate_raw_monitors();
    let entries: Vec<MonitorEntry> = raw
        .iter()
        .enumerate()
        .map(|(idx, m)| MonitorEntry {
            device_name: m.device_name.clone(),
            label: format!("Display {}", idx + 1),
            rect: m.rect,
            is_primary: m.is_primary,
        })
        .collect();
    if let Some(idx) = resolve_monitor_index(&entries, preferred) {
        let m = &raw[idx];
        let dpi_scale = monitor_dpi_scale(m.hmon);
        return (m.hmon, m.rect, dpi_scale);
    }
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let rect = primary_monitor_rect();
        (hmon, rect, monitor_dpi_scale(hmon))
    }
}

fn monitor_dpi_scale(hmon: HMONITOR) -> f32 {
    unsafe {
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok() {
            (dpi_x.max(96) as f32) / 96.0
        } else {
            1.0
        }
    }
}

/// Returns the primary monitor bounds (rcMonitor).
pub fn primary_monitor_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        }
    }
}

/// Detects whether a fullscreen or maximized application is active on `target_hmon`.
/// Desktop/home screen and floating/snapped windows return false.
pub fn is_fullscreen_app_active(self_hwnd: HWND, target_hmon: HMONITOR) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == self_hwnd {
            return false;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }

        // Ignore desktop, taskbar, and shell flyouts.
        let mut class_buf = [0u16; 96];
        let len = GetClassNameW(fg, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if matches!(
                class_name.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
                    | "TaskListThumbnailWnd"
            ) {
                return false;
            }
        }

        // Only consider fullscreen/busy state when the foreground app is on Kaze's target monitor.
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if hmon != target_hmon {
            return false;
        }

        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_BUSY
                || state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
            {
                return true;
            }
        }

        let mut win_rect = RECT::default();
        if GetWindowRect(fg, &mut win_rect).is_err() {
            return false;
        }

        let mut ext_rect = win_rect;
        let _ = DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut ext_rect as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        );

        let mut mon_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mon_info).as_bool() {
            return false;
        }

        let mr = mon_info.rcMonitor;
        let wr = mon_info.rcWork;

        // 2px tolerance for apps that leave 1px on bottom/right in borderless fullscreen.
        let covers_monitor = ext_rect.left <= mr.left + 2
            && ext_rect.top <= mr.top + 2
            && ext_rect.right >= mr.right - 2
            && ext_rect.bottom >= mr.bottom - 2;

        if covers_monitor || IsZoomed(fg).as_bool() {
            return true;
        }

        let covers_work_area = ext_rect.left <= wr.left + 4
            && ext_rect.top <= wr.top + 4
            && ext_rect.right >= wr.right - 4
            && ext_rect.bottom >= wr.bottom - 4;
        covers_work_area
    }
}

/// Checks if the cursor is in the top-edge trigger strip around `center_x_dips`
/// (relative to `monitor_rect.left`) or inside the visible peeking notch bounds.
pub fn is_cursor_in_top_trigger(
    monitor_rect: RECT,
    dpi_scale: f32,
    trigger_width_dips: f32,
    notch_width_dips: f32,
    notch_height_dips: f32,
    center_x_dips: f32,
    currently_peeking: bool,
) -> bool {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }

        let mon_cx = monitor_rect.left as f32 + center_x_dips * dpi_scale;
        let top = monitor_rect.top as f32;

        if currently_peeking {
            let half_w = ((notch_width_dips * dpi_scale) * 0.5) + 28.0 * dpi_scale;
            let h = (notch_height_dips + 22.0) * dpi_scale;
            pt.x as f32 >= mon_cx - half_w
                && pt.x as f32 <= mon_cx + half_w
                && pt.y as f32 >= top
                && pt.y as f32 <= top + h
        } else {
            let half_trigger = ((trigger_width_dips * 0.5).max(notch_width_dips * 0.65).max(96.0)) * dpi_scale;
            pt.x as f32 >= mon_cx - half_trigger
                && pt.x as f32 <= mon_cx + half_trigger
                && pt.y as f32 >= top
                && pt.y as f32 <= top + (6.0 * dpi_scale).max(4.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{resolve_monitor_index, MonitorEntry};
    use windows::Win32::Foundation::RECT;

    fn entry(device_name: &str, left: i32, is_primary: bool) -> MonitorEntry {
        MonitorEntry {
            device_name: device_name.to_string(),
            label: device_name.to_string(),
            rect: RECT {
                left,
                top: 0,
                right: left + 1920,
                bottom: 1080,
            },
            is_primary,
        }
    }

    #[test]
    fn resolve_monitor_index_matches_preferred_and_falls_back_to_primary() {
        let monitors = vec![
            entry(r"\\.\DISPLAY2", -1920, false),
            entry(r"\\.\DISPLAY1", 0, true),
        ];
        // None -> primary
        assert_eq!(resolve_monitor_index(&monitors, None), Some(1));
        // Empty string -> primary
        assert_eq!(resolve_monitor_index(&monitors, Some("  ")), Some(1));
        // Exact & case-insensitive match
        assert_eq!(
            resolve_monitor_index(&monitors, Some(r"\\.\DISPLAY2")),
            Some(0)
        );
        assert_eq!(
            resolve_monitor_index(&monitors, Some(r"\\.\display2")),
            Some(0)
        );
        // Unplugged monitor -> fallback to primary
        assert_eq!(
            resolve_monitor_index(&monitors, Some(r"\\.\DISPLAY9")),
            Some(1)
        );
        // Empty list -> None
        assert_eq!(resolve_monitor_index(&[], Some(r"\\.\DISPLAY1")), None);
    }
}
