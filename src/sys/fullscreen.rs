use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible,
    IsZoomed,
};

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

/// Detects whether a fullscreen or maximized application is active on screen.
/// Desktop/home screen and floating/snapped windows return false.
pub fn is_fullscreen_app_active(self_hwnd: HWND) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_BUSY
                || state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
            {
                return true;
            }
        }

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

        let primary_hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);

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

        if covers_monitor {
            return true;
        }

        // Also treat maximized / work-area-filling windows on Athena's monitor as obscured.
        if hmon == primary_hmon {
            if IsZoomed(fg).as_bool() {
                return true;
            }
            let covers_work_area = ext_rect.left <= wr.left + 4
                && ext_rect.top <= wr.top + 4
                && ext_rect.right >= wr.right - 4
                && ext_rect.bottom >= wr.bottom - 4;
            if covers_work_area {
                return true;
            }
        }

        false
    }
}

/// Checks if the cursor is in the top-center trigger strip (to slide down Athena)
/// or inside the visible peeking notch bounds.
pub fn is_cursor_in_top_trigger(
    monitor_rect: RECT,
    dpi_scale: f32,
    trigger_width_dips: f32,
    notch_width_dips: f32,
    notch_height_dips: f32,
    currently_peeking: bool,
) -> bool {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }

        let mon_cx = (monitor_rect.left + monitor_rect.right) as f32 * 0.5;
        let top = monitor_rect.top as f32;

        if currently_peeking {
            let half_w = ((notch_width_dips * dpi_scale) * 0.5) + 28.0 * dpi_scale;
            let h = (notch_height_dips + 22.0) * dpi_scale;
            pt.x as f32 >= mon_cx - half_w
                && pt.x as f32 <= mon_cx + half_w
                && pt.y as f32 >= top
                && pt.y as f32 <= top + h
        } else {
            let half_trigger = ((trigger_width_dips * dpi_scale) * 0.5).max(140.0);
            pt.x as f32 >= mon_cx - half_trigger
                && pt.x as f32 <= mon_cx + half_trigger
                && pt.y as f32 >= top
                && pt.y as f32 <= top + (6.0 * dpi_scale).max(4.0)
        }
    }
}
