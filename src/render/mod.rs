pub mod apps;
pub mod clipboard;
pub mod controls;
pub mod icons;
pub mod power;
pub mod settings;
pub mod shell;
pub mod shelf;
pub mod stats;
pub mod today;
pub mod wallpaper;

use crate::config::Posture;
use crate::state::{AppState, RectF};
use crate::sys::media::{DecodedThumb, MediaState};
use crate::theme::{metrics, ThemeTokens};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::Win32::Foundation::{BOOL, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_1_0, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOREDRAW, SWP_NOZORDER,
};
use windows::core::{s, w, Result};

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

/// Hardware-accelerated Direct2D + DirectWrite renderer layered over always-on DWM Acrylic blur.
pub struct GlassRenderer {
    #[allow(dead_code)]
    pub d2d_factory: ID2D1Factory,
    pub rt: ID2D1HwndRenderTarget,

    pub font_title: IDWriteTextFormat,
    pub font_big: IDWriteTextFormat,
    pub font_body: IDWriteTextFormat,
    pub font_label: IDWriteTextFormat,
    pub font_small: IDWriteTextFormat,
    pub font_mono: IDWriteTextFormat,

    set_wca: Option<SetWindowCompositionAttributeFn>,
    cached_solid: ID2D1SolidColorBrush,
    last_gradient_color: u32,
    last_bounds: (i32, i32, i32, i32),
    last_px_size: (u32, u32),
    topmost_applied: bool,

    cached_art_key: String,
    cached_art_bmp: Option<ID2D1Bitmap>,
    cached_clip_bmps: RefCell<HashMap<u64, ID2D1Bitmap>>,
}

impl GlassRenderer {
    pub fn new(hwnd: HWND, initial_w: u32, initial_h: u32) -> Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: initial_w.max(4),
                    height: initial_h.max(4),
                },
                presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
            };
            let rt = d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props)?;
            let cached_solid = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;

            let font_title = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Display"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.5,
                false,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    14.5,
                    false,
                )
            })?;

            let font_big = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Display"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                22.0,
                true,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    22.0,
                    true,
                )
            })?;

            let font_body = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_REGULAR,
                12.5,
                false,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_REGULAR,
                    12.5,
                    false,
                )
            })?;

            let font_label = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_MEDIUM,
                12.0,
                true,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    12.0,
                    true,
                )
            })?;

            let font_small = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_REGULAR,
                11.0,
                true,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_REGULAR,
                    11.0,
                    true,
                )
            })?;

            let font_mono = create_text_format(
                &dwrite_factory,
                w!("Consolas"),
                DWRITE_FONT_WEIGHT_MEDIUM,
                11.5,
                true,
            )?;

            // Extend frame into full client area and let DWM round corners cleanly.
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const i32).cast(),
                4,
            );
            let corner = DWMWCP_ROUND.0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const i32).cast(),
                4,
            );
            let border_none = DWMWA_COLOR_NONE;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&border_none as *const u32).cast(),
                4,
            );
            let force_disable_transitions: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&force_disable_transitions as *const i32).cast(),
                4,
            );

            let set_wca = GetModuleHandleW(w!("user32.dll"))
                .ok()
                .and_then(|h| GetProcAddress(h, s!("SetWindowCompositionAttribute")))
                .map(|proc| std::mem::transmute::<_, SetWindowCompositionAttributeFn>(proc));

            Ok(Self {
                d2d_factory,
                rt,
                font_title,
                font_big,
                font_body,
                font_label,
                font_small,
                font_mono,
                set_wca,
                cached_solid,
                last_gradient_color: 0,
                last_bounds: (0, 0, 0, 0),
                last_px_size: (initial_w.max(4), initial_h.max(4)),
                topmost_applied: false,
                cached_art_key: String::new(),
                cached_art_bmp: None,
                cached_clip_bmps: RefCell::new(HashMap::new()),
            })
        }
    }

    /// Applies always-on Windows Acrylic blur behind the window (even when unfocused / WS_EX_NOACTIVATE).
    pub fn sync_frosted_glass(&mut self, hwnd: HWND, glass_frost: f32) {
        let frost = glass_frost.clamp(0.0, 1.0);
        // ABGR format: deep obsidian dark base (10, 12, 16) and alpha ~38%..86% for rich iOS/macOS smoked glass.
        let alpha = (96.0 + frost * 124.0).round() as u32;
        let gradient_color = (alpha << 24) | (16 << 16) | (12 << 8) | 10;

        if gradient_color == self.last_gradient_color {
            return;
        }
        if let Some(set_wca) = self.set_wca {
            let mut policy = AccentPolicy {
                accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                accent_flags: 0,
                gradient_color,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttribData {
                attrib: WCA_ACCENT_POLICY,
                pv_data: (&mut policy as *mut AccentPolicy).cast(),
                cb_data: std::mem::size_of::<AccentPolicy>(),
            };
            unsafe {
                let _ = set_wca(hwnd, &mut data);
            }
        }
        self.last_gradient_color = gradient_color;
    }

    /// Logical DIP dimensions of the HWND client canvas.
    pub fn canvas_size_dips(state: &AppState) -> (f32, f32) {
        let top_bleed = match state.config.posture {
            Posture::Notch => metrics::NOTCH_TOP_BLEED,
            Posture::FloatingPill => 0.0,
        };
        (state.anim_w, state.anim_h + top_bleed)
    }

    /// Screen pixel bounds `(x, y, w, h)` for the HWND centered at top of `monitor_rect`.
    pub fn target_screen_bounds(
        state: &AppState,
        monitor_rect: RECT,
        dpi_scale: f32,
    ) -> (i32, i32, i32, i32) {
        let (cw, ch) = Self::canvas_size_dips(state);
        let px_w = (cw * dpi_scale).ceil().max(4.0) as i32;
        let px_h = (ch * dpi_scale).ceil().max(4.0) as i32;

        let mon_cx = (monitor_rect.left + monitor_rect.right) / 2;
        let dst_x = mon_cx - px_w / 2;

        let base_y = match state.config.posture {
            Posture::Notch => {
                monitor_rect.top - (metrics::NOTCH_TOP_BLEED * dpi_scale).round() as i32
            }
            Posture::FloatingPill => {
                monitor_rect.top + (metrics::FLOATING_TOP_GAP * dpi_scale).round() as i32
            }
        };
        let slide_px = (state.hide_progress * (px_h as f32 + 16.0 * dpi_scale)).round() as i32;
        (dst_x, base_y - slide_px, px_w, px_h)
    }

    /// Renders and presents Athena cleanly at `monitor_rect` top-center.
    pub fn render_and_present(
        &mut self,
        hwnd: HWND,
        state: &mut AppState,
        monitor_rect: RECT,
        dpi_scale: f32,
    ) -> Result<()> {
        self.sync_frosted_glass(hwnd, state.config.glass_frost);
        self.sync_album_art(&state.live.media);

        let (dst_x, dst_y, px_w, px_h) = Self::target_screen_bounds(state, monitor_rect, dpi_scale);
        let bounds = (dst_x, dst_y, px_w, px_h);

        unsafe {
            if bounds != self.last_bounds {
                let mut flags = SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW;
                let z_after = if self.topmost_applied {
                    flags |= SWP_NOZORDER;
                    HWND::default()
                } else {
                    self.topmost_applied = true;
                    HWND_TOPMOST
                };
                let _ = SetWindowPos(hwnd, z_after, dst_x, dst_y, px_w, px_h, flags);
                self.last_bounds = bounds;
            }

            let new_px = (px_w as u32, px_h as u32);
            if new_px != self.last_px_size {
                self.rt.Resize(&D2D_SIZE_U {
                    width: new_px.0,
                    height: new_px.1,
                })?;
                self.last_px_size = new_px;
            }
        }

        let (cw, ch) = Self::canvas_size_dips(state);
        let top_offset = match state.config.posture {
            Posture::Notch => metrics::NOTCH_TOP_BLEED,
            Posture::FloatingPill => 0.0,
        };
        let body_rect = RectF::new(0.0, top_offset, state.anim_w, state.anim_h);

        let tokens = ThemeTokens::from_config(&state.config);
        state.hit_regions.clear();
        state.frost_slider_rect = None;
        state.volume_slider_rect = None;
        state.mic_volume_slider_rect = None;
        state.brightness_slider_rect = None;

        unsafe {
            self.rt.BeginDraw();
            let clear = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            self.rt.Clear(Some(&clear));

            let scale_mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: dpi_scale,
                M12: 0.0,
                M21: 0.0,
                M22: dpi_scale,
                M31: 0.0,
                M32: 0.0,
            };
            self.rt.SetTransform(&scale_mtx);

            self.draw_shell_glass_sheen(&tokens, cw, ch, body_rect)?;

            if state.expand_progress < 0.28 {
                shell::draw_compact_notch(self, state, &tokens, body_rect)?;
            } else {
                shell::draw_expanded_shell(self, state, &tokens, body_rect)?;
            }

            self.rt.EndDraw(None, None)?;
            let _ = ValidateRect(hwnd, None);
        }

        state.dirty = false;
        Ok(())
    }

    fn draw_shell_glass_sheen(
        &self,
        tokens: &ThemeTokens,
        cw: f32,
        ch: f32,
        body: RectF,
    ) -> Result<()> {
        unsafe {
            let full = RectF::new(0.0, 0.0, cw, ch);
            let sheen_brush = self.vertical_gradient_brush(
                0.0,
                ch,
                tokens.shell_sheen_top,
                tokens.shell_sheen_bottom,
            )?;
            self.rt.FillRectangle(&to_d2d_rect(full), &sheen_brush);

            // Crisp 1px top-lit specular glass rim around the shell
            let rim = self.vertical_gradient_brush(
                body.y,
                body.y + body.h,
                tokens.rim_top,
                tokens.rim_outer,
            )?;
            let rim_rect = RectF::new(0.5, 0.5, cw - 1.0, ch - 1.0);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rim_rect),
                radiusX: 8.0,
                radiusY: 8.0,
            };
            self.rt.DrawRoundedRectangle(&rr, &rim, 1.0, None);
        }
        Ok(())
    }

    /// Draws a glassmorphism card/button with a vertical translucent fill and top-lit 1px rim.
    pub fn draw_glass_card(
        &self,
        rect: RectF,
        radius: f32,
        fill_top: D2D1_COLOR_F,
        fill_bottom: D2D1_COLOR_F,
        rim_top: D2D1_COLOR_F,
        rim_bottom: D2D1_COLOR_F,
    ) -> Result<()> {
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };
            let fill = self.vertical_gradient_brush(rect.y, rect.y + rect.h, fill_top, fill_bottom)?;
            self.rt.FillRoundedRectangle(&rr, &fill);

            let stroke =
                self.vertical_gradient_brush(rect.y, rect.y + rect.h, rim_top, rim_bottom)?;
            let inset = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(RectF::new(
                    rect.x + 0.5,
                    rect.y + 0.5,
                    rect.w - 1.0,
                    rect.h - 1.0,
                )),
                radiusX: (radius - 0.5).max(1.0),
                radiusY: (radius - 0.5).max(1.0),
            };
            self.rt.DrawRoundedRectangle(&inset, &stroke, 1.0, None);
        }
        Ok(())
    }

    pub fn sync_album_art(&mut self, media: &MediaState) {
        if !media.active {
            if self.cached_art_bmp.is_some() {
                self.cached_art_bmp = None;
                self.cached_art_key.clear();
            }
            return;
        }
        if media.art_key == self.cached_art_key {
            return;
        }
        self.cached_art_key = media.art_key.clone();
        self.cached_art_bmp = media.art.as_ref().and_then(|thumb| unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: thumb.width,
                        height: thumb.height,
                    },
                    Some(thumb.bgra.as_ptr().cast()),
                    thumb.width * 4,
                    &props,
                )
                .ok()
        });
    }

    /// Draws cached album art inside a rounded rectangle. Returns false if no art is available.
    pub fn draw_album_art(&self, rect: RectF, radius: f32) -> Result<bool> {
        let Some(ref bmp) = self.cached_art_bmp else {
            return Ok(false);
        };
        unsafe {
            let sz = bmp.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return Ok(false);
            }
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let brush = self.rt.CreateBitmapBrush(bmp, Some(&props), None)?;
            let mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: rect.w / sz.width,
                M12: 0.0,
                M21: 0.0,
                M22: rect.h / sz.height,
                M31: rect.x,
                M32: rect.y,
            };
            brush.SetTransform(&mtx);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
        Ok(true)
    }

    /// Draws a cached `DecodedThumb` (e.g. clipboard image) inside `rect`, creating its D2D bitmap once.
    pub fn draw_decoded_thumb(
        &self,
        key: u64,
        thumb: &DecodedThumb,
        rect: RectF,
        radius: f32,
    ) -> Result<bool> {
        let mut map = self.cached_clip_bmps.borrow_mut();
        if map.len() > 160 {
            map.clear();
        }
        let bmp = if let Some(existing) = map.get(&key) {
            existing.clone()
        } else {
            unsafe {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let Ok(created) = self.rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: thumb.width,
                        height: thumb.height,
                    },
                    Some(thumb.bgra.as_ptr().cast()),
                    thumb.width * 4,
                    &props,
                ) else {
                    return Ok(false);
                };
                map.insert(key, created.clone());
                created
            }
        };

        unsafe {
            let sz = bmp.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return Ok(false);
            }
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let brush = self.rt.CreateBitmapBrush(&bmp, Some(&props), None)?;
            let mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: rect.w / sz.width,
                M12: 0.0,
                M21: 0.0,
                M22: rect.h / sz.height,
                M31: rect.x,
                M32: rect.y,
            };
            brush.SetTransform(&mtx);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
        Ok(true)
    }

    pub fn push_clip(&self, rect: RectF) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&to_d2d_rect(rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    pub fn solid_brush(&self, color: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
        unsafe {
            self.cached_solid.SetColor(&color);
            Ok(self.cached_solid.clone())
        }
    }

    pub fn vertical_gradient_brush(
        &self,
        y0: f32,
        y1: f32,
        top: D2D1_COLOR_F,
        bottom: D2D1_COLOR_F,
    ) -> Result<ID2D1LinearGradientBrush> {
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: top,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: bottom,
                },
            ];
            let collection = self.rt.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_1_0,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: y0 },
                endPoint: D2D_POINT_2F { x: 0.0, y: y1 },
            };
            self.rt.CreateLinearGradientBrush(&props, None, &collection)
        }
    }

    pub fn draw_rounded_card(
        &self,
        rect: RectF,
        radius: f32,
        fill: D2D1_COLOR_F,
        stroke: Option<D2D1_COLOR_F>,
    ) -> Result<()> {
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };
            let brush = self.solid_brush(fill)?;
            self.rt.FillRoundedRectangle(&rr, &brush);
            if let Some(sc) = stroke {
                let sbrush = self.solid_brush(sc)?;
                self.rt.DrawRoundedRectangle(&rr, &sbrush, 1.0, None);
            }
        }
        Ok(())
    }

    pub fn draw_text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: RectF,
        color: D2D1_COLOR_F,
        align: TextAlign,
    ) -> Result<()> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            match align {
                TextAlign::LeftCenter => {
                    let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                }
                TextAlign::Center => {
                    let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                    let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                }
                TextAlign::RightCenter => {
                    let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                    let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                }
                TextAlign::LeftTop => {
                    let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                }
            }
            let brush = self.solid_brush(color)?;
            let d2d_rect = to_d2d_rect(rect);
            self.rt.DrawText(
                &wide,
                format,
                &d2d_rect,
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TextAlign {
    LeftCenter,
    Center,
    RightCenter,
    LeftTop,
}

#[inline]
pub fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

unsafe fn create_text_format(
    factory: &IDWriteFactory,
    family: windows::core::PCWSTR,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    size: f32,
    no_wrap: bool,
) -> Result<IDWriteTextFormat> {
    let fmt = factory.CreateTextFormat(
        family,
        None,
        weight,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!("en-US"),
    )?;
    if no_wrap {
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    }
    Ok(fmt)
}

pub fn draw_gear_icon(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    radius: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let ellipse = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: radius * 0.62,
            radiusY: radius * 0.62,
        };
        renderer.rt.DrawEllipse(&ellipse, &brush, 1.5, None);

        let inner = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: radius * 0.2,
            radiusY: radius * 0.2,
        };
        renderer.rt.FillEllipse(&inner, &brush);

        for i in 0..6 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_3;
            let (s, c) = a.sin_cos();
            let p0 = D2D_POINT_2F {
                x: cx + c * (radius * 0.72),
                y: cy + s * (radius * 0.72),
            };
            let p1 = D2D_POINT_2F {
                x: cx + c * (radius * 1.02),
                y: cy + s * (radius * 1.02),
            };
            renderer.rt.DrawLine(p0, p1, &brush, 1.6, None);
        }
    }
    Ok(())
}

pub fn draw_chevron_up(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let left = D2D_POINT_2F {
            x: cx - size,
            y: cy + size * 0.45,
        };
        let mid = D2D_POINT_2F {
            x: cx,
            y: cy - size * 0.45,
        };
        let right = D2D_POINT_2F {
            x: cx + size,
            y: cy + size * 0.45,
        };
        renderer.rt.DrawLine(left, mid, &brush, 1.6, None);
        renderer.rt.DrawLine(mid, right, &brush, 1.6, None);
    }
    Ok(())
}
