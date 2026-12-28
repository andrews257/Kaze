use std::ffi::c_void;
use windows::core::{w, Result};
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SetWindowPos, ShowWindow,
    HTTRANSPARENT, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_SHOWWINDOW, SW_HIDE,
    WM_NCHITTEST, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
#[repr(C)]
pub(super) struct AccentPolicy {
    pub(super) accent_state: u32,
    pub(super) accent_flags: u32,
    pub(super) gradient_color: u32,
    pub(super) animation_id: u32,
}

#[repr(C)]
pub(super) struct WindowCompositionAttribData {
    pub(super) attrib: u32,
    pub(super) pv_data: *mut c_void,
    pub(super) cb_data: usize,
}

pub(super) type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

pub(super) const WCA_ACCENT_POLICY: u32 = 19;
pub(super) const ACCENT_DISABLED: u32 = 0;
pub(super) const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

// Acrylic is composed across the entire HWND, even outside a SetWindowRgn
// clip. Give only the blur a shell-sized window behind the fixed D2D surface.
pub(super) struct GlassBackdrop {
    pub(super) hwnd: HWND,
    pub(super) bounds: Option<(i32, i32, i32, i32)>,
}

unsafe extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    DefWindowProcW(hwnd, msg, w, l)
}

impl GlassBackdrop {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let class = w!("KazeGlassBackdrop");
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let _ = RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                hInstance: instance,
                lpfnWndProc: Some(backdrop_proc),
                lpszClassName: class,
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class, None, WS_POPUP, 0, 0, 1, 1, None, None, instance, None,
            )?;
            Ok(Self { hwnd, bounds: None })
        }
    }

    pub(super) fn sync(&mut self, foreground: HWND, bounds: (i32, i32, i32, i32)) -> Result<()> {
        if self.bounds != Some(bounds) {
            let (x, y, width, height) = bounds;
            unsafe {
                SetWindowPos(self.hwnd, foreground, x, y, width, height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOCOPYBITS)?;
            }
            self.bounds = Some(bounds);
        }
        Ok(())
    }

    pub(super) fn hide(&mut self) {
        if self.bounds.take().is_some() {
            unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
        }
    }
}

impl Drop for GlassBackdrop {
    fn drop(&mut self) {
        unsafe { let _ = DestroyWindow(self.hwnd); }
    }
}
