pub mod apps;
pub mod clipboard;
pub mod controls;
pub mod focus;
pub mod icons;
pub mod lyrics;
pub mod power;
pub mod settings;
pub mod shell;
pub mod shelf;
pub mod stats;
pub mod today;
pub mod wallpaper;

use crate::config::{AppearanceMode, LyricsBackdrop, RgbColor};
use crate::state::{AppState, CompactPage, HitAction, PanelView, RectF};
use crate::sys::media::{DecodedThumb, MediaState};
use crate::theme::{metrics, ThemeTokens};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Instant;
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_LAYER_PARAMETERS, D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Brush,
    ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    ID2D1LinearGradientBrush, ID2D1RadialGradientBrush, ID2D1RoundedRectangleGeometry,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID,
    D2D1_EXTEND_MODE_CLAMP, D2D1_EXTEND_MODE_WRAP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_1_0,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_HIT_TEST_METRICS, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_TRIMMING_GRANULARITY_NONE,
    DWRITE_WORD_WRAPPING_EMERGENCY_BREAK, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMNCRP_USEWINDOWSTYLE,
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, ValidateRect,
    HGDIOBJ, RGN_AND,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOREDRAW,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, RegisterClassExW, ShowWindow, SW_HIDE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WM_NCHITTEST, HTTRANSPARENT,
};
use windows::core::{s, w, Interface, Result};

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
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

// Acrylic is composed across the entire HWND, even outside a SetWindowRgn
// clip. Give only the blur a shell-sized window behind the fixed D2D surface.
struct GlassBackdrop {
    hwnd: HWND,
    bounds: Option<(i32, i32, i32, i32)>,
}

unsafe extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    DefWindowProcW(hwnd, msg, w, l)
}

impl GlassBackdrop {
    fn new() -> Result<Self> {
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

    fn sync(&mut self, foreground: HWND, bounds: (i32, i32, i32, i32)) -> Result<()> {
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

    fn hide(&mut self) {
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

struct LyricLayout {
    text: String,
    format: IDWriteTextFormat,
    width: f32,
    natural_width: f32,
    height: f32,
    layout: IDWriteTextLayout,
    spans: Vec<(u32, u32)>,
}

#[derive(Clone)]
pub(super) struct FeedbackTextLayout {
    layout: IDWriteTextLayout,
    pub height: f32,
}

struct CachedFeedbackTextLayout {
    text: String,
    format: IDWriteTextFormat,
    width: f32,
    measured: FeedbackTextLayout,
}

const SILK_WIDTH: usize = 192;
const SILK_HEIGHT: usize = 112;

#[derive(Clone, Copy, PartialEq)]
struct SilkJob {
    width: f32,
    height: f32,
    body_y: f32,
    oled: bool,
    palette: ArtLiquidPalette,
    phase: f32,
    pulse: f32,
}

#[derive(Default)]
struct SilkMesh {
    request: Option<mpsc::Sender<SilkJob>>,
    result: Option<mpsc::Receiver<Vec<u8>>>,
    submitted: Option<SilkJob>,
    pending: bool,
    pixels: Option<Vec<u8>>,
    fade_started: Option<Instant>,
}

impl SilkMesh {
    fn update(&mut self, job: SilkJob) {
        if self.request.is_none() {
            let (request, jobs) = mpsc::channel::<SilkJob>();
            let (results, result) = mpsc::channel();
            if std::thread::Builder::new().name("kaze-silk".into()).spawn(move || {
                let mut scratch = Vec::new();
                while let Ok(job) = jobs.recv() {
                    let pixels = GlassRenderer::compute_silk_mesh(job, &mut scratch);
                    if results.send(pixels).is_err() {
                        break;
                    }
                }
            }).is_err() {
                return;
            }
            self.request = Some(request);
            self.result = Some(result);
        }
        if self.pending {
            match self.result.as_ref().unwrap().try_recv() {
                Ok(pixels) => {
                    self.pixels = Some(pixels);
                    self.pending = false;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.request = None;
                    self.result = None;
                    self.submitted = None;
                    self.pending = false;
                    return;
                }
            }
        }
        if !self.pending && self.submitted != Some(job) {
            if self.request.as_ref().unwrap().send(job).is_ok() {
                self.submitted = Some(job);
                self.pending = true;
            }
        }
    }
}

/// Hardware-accelerated Direct2D + DirectWrite renderer layered over always-on DWM Acrylic blur.
pub struct GlassRenderer {
    #[allow(dead_code)]
    pub d2d_factory: ID2D1Factory,
    pub dwrite_factory: IDWriteFactory,
    pub rt: ID2D1RenderTarget,
    hwnd_rt: Option<ID2D1HwndRenderTarget>,

    pub font_title: IDWriteTextFormat,
    pub font_big: IDWriteTextFormat,
    pub font_lyric_active: IDWriteTextFormat,
    pub font_lyric_split: IDWriteTextFormat,
    pub font_body: IDWriteTextFormat,
    pub font_label: IDWriteTextFormat,
    pub font_small: IDWriteTextFormat,
    pub font_micro: IDWriteTextFormat,
    pub font_mono: IDWriteTextFormat,

    backdrop: Option<GlassBackdrop>,
    set_wca: Option<SetWindowCompositionAttributeFn>,
    cached_solid: ID2D1SolidColorBrush,
    love_rose_brush: ID2D1SolidColorBrush,
    pub round_stroke: ID2D1StrokeStyle,
    noise_brush: Option<ID2D1BitmapBrush>,
    frost_noise_brush: Option<ID2D1BitmapBrush>,
    last_composition_policy: (u32, u32),
    last_rgn_state: Option<(i32, i32, i32, i32, i32)>,
    content_left_px: f32,
    last_bounds: (i32, i32, i32, i32),
    last_px_size: (u32, u32),
    last_dpi_scale: f32,
    topmost_applied: bool,

    previous_art: Option<(ID2D1Bitmap, ID2D1BitmapBrush)>,
    art_opacity: f32,
    cached_art_key: String,
    cached_art_rev: u64,
    cached_art_bmp: Option<ID2D1Bitmap>,
    cached_art_brush: Option<ID2D1BitmapBrush>,
    pub cached_art_glow: Option<D2D1_COLOR_F>,
    pub cached_art_palette: Option<ArtLiquidPalette>,
    previous_palette: Option<ArtLiquidPalette>,
    cached_art_avg: Option<RgbColor>,
    cached_clip_bmps: RefCell<HashMap<u64, (ID2D1Bitmap, ID2D1BitmapBrush, u64)>>,
    cached_clip_tick: Cell<u64>,
    cached_lin2_brushes: RefCell<HashMap<[u32; 8], ID2D1LinearGradientBrush>>,
    cached_lin3_brushes: RefCell<HashMap<[u32; 12], ID2D1LinearGradientBrush>>,
    cached_rad2_brushes: RefCell<HashMap<[u32; 8], ID2D1RadialGradientBrush>>,
    lyrics_mesh_bmp: RefCell<Option<ID2D1Bitmap>>,
    lyrics_mesh_buf: RefCell<Vec<u8>>,
    silk_meshes: [RefCell<SilkMesh>; 2],
    silk_bitmaps: [RefCell<Option<ID2D1Bitmap>>; 2],
    silk_needs_frame: Cell<bool>,
    silk_track: String,
    cached_rr_geoms: RefCell<HashMap<[u32; 5], ID2D1RoundedRectangleGeometry>>,
    lyric_layouts: RefCell<std::collections::VecDeque<LyricLayout>>,
    feedback_layouts: RefCell<std::collections::VecDeque<CachedFeedbackTextLayout>>,
    idle_caches_trimmed: bool,
    last_measured_lyric: String,
    last_measured_lyric_w: f32,
    utf16_scratch: RefCell<Vec<u16>>,
}

pub(super) fn smooth(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const D2DERR_RECREATE_TARGET_HR: windows::core::HRESULT =
    windows::core::HRESULT(0x8899_000Cu32 as i32);

unsafe fn create_rt_resources(
    d2d_factory: &ID2D1Factory,
    hwnd: HWND,
    initial_w: u32,
    initial_h: u32,
) -> Result<(
    ID2D1RenderTarget,
    ID2D1SolidColorBrush,
    ID2D1SolidColorBrush,
    Option<ID2D1BitmapBrush>,
    Option<ID2D1BitmapBrush>,
)> {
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
    let rt: ID2D1RenderTarget = d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props)?.cast()?;
    let cached_solid = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        },
        None,
    )?;
    let love_rose_brush = rt.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 0.68,
            b: 0.80,
            a: 1.0,
        },
        None,
    )?;
    let noise_brush = create_glass_grain_bitmap(&rt).and_then(|grain| {
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        rt.CreateBitmapBrush(&grain, Some(&props), None).ok()
    });
    let frost_noise_brush = create_frost_grain_bitmap(&rt).and_then(|grain| {
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        rt.CreateBitmapBrush(&grain, Some(&props), None).ok()
    });
    Ok((rt, cached_solid, love_rose_brush, noise_brush, frost_noise_brush))
}

impl GlassRenderer {
    pub fn new(hwnd: HWND, initial_w: u32, initial_h: u32) -> Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let (rt, cached_solid, love_rose_brush, noise_brush, frost_noise_brush) =
                create_rt_resources(&d2d_factory, hwnd, initial_w, initial_h)?;
            let round_stroke = d2d_factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;

            let font_title = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Display"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.5,
                true,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    14.5,
                    true,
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

            let font_lyric_active = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Display"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                18.5,
                false,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    18.5,
                    false,
                )
            })?;

            let font_lyric_split = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Display"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                22.5,
                false,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    22.5,
                    false,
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

            let font_micro = create_text_format(
                &dwrite_factory,
                w!("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_MEDIUM,
                9.5,
                true,
            )
            .or_else(|_| {
                create_text_format(
                    &dwrite_factory,
                    w!("Segoe UI"),
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    9.5,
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

            let backdrop = GlassBackdrop::new()?;
            // The foreground must be transparent with no rectangular DWM shadow.
            let corner = DWMWCP_DONOTROUND.0;
            let _ = DwmSetWindowAttribute(
                hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&corner as *const i32).cast(), 4,
            );
            let margins = MARGINS {
                cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let hwnd = backdrop.hwnd;
            // Native DWM corners belong to the visible backdrop only.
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

            let hwnd_rt = rt.cast::<ID2D1HwndRenderTarget>().ok();
            Ok(Self {
                d2d_factory,
                dwrite_factory,
                rt,
                hwnd_rt,
                font_title,
                font_big,
                font_lyric_active,
                font_lyric_split,
                font_body,
                font_label,
                font_small,
                font_micro,
                font_mono,
                backdrop: Some(backdrop),
                set_wca,
                cached_solid,
                love_rose_brush,
                round_stroke,
                noise_brush,
                frost_noise_brush,
                last_composition_policy: (u32::MAX, 0),
                last_rgn_state: None,
                content_left_px: 0.0,
                last_bounds: (0, 0, 0, 0),
                last_px_size: (initial_w.max(4), initial_h.max(4)),
                last_dpi_scale: 1.0,
                topmost_applied: false,
                previous_art: None,
                art_opacity: 1.0,
                cached_art_key: String::new(),
                cached_art_rev: 0,
                cached_art_bmp: None,
                cached_art_brush: None,
                cached_art_glow: None,
                cached_art_palette: None,
                previous_palette: None,
                cached_art_avg: None,
                cached_clip_bmps: RefCell::new(HashMap::new()),
                cached_clip_tick: Cell::new(0),
                cached_lin2_brushes: RefCell::new(HashMap::with_capacity(64)),
                cached_lin3_brushes: RefCell::new(HashMap::with_capacity(32)),
                cached_rad2_brushes: RefCell::new(HashMap::with_capacity(32)),
                lyrics_mesh_bmp: RefCell::new(None),
                lyrics_mesh_buf: RefCell::new(Vec::new()),
                silk_meshes: Default::default(),
                silk_bitmaps: Default::default(),
                silk_needs_frame: Cell::new(false),
                silk_track: String::new(),
                cached_rr_geoms: RefCell::new(HashMap::with_capacity(16)),
                lyric_layouts: RefCell::default(),
                feedback_layouts: RefCell::default(),
                idle_caches_trimmed: true,
                last_measured_lyric: String::new(),
                last_measured_lyric_w: 136.0,
                utf16_scratch: RefCell::new(Vec::with_capacity(128)),
            })
        }
    }

    #[cfg(any(test, feature = "motion-preview"))]
    pub fn backdrop_window(&self) -> HWND {
        self.backdrop.as_ref().unwrap().hwnd
    }

    /// Releases expanded-panel GPU and CPU scratch caches once the shell settles back to compact.
    fn trim_idle_caches(&mut self) {
        self.lyrics_mesh_bmp.borrow_mut().take();
        *self.lyrics_mesh_buf.borrow_mut() = Vec::new();
        self.feedback_layouts.borrow_mut().clear();
        self.reset_silk();
        {
            let mut m = self.cached_clip_bmps.borrow_mut();
            m.clear();
            m.shrink_to_fit();
        }
        self.cached_clip_tick.set(0);
        self.cached_lin2_brushes.borrow_mut().clear();
        self.cached_lin3_brushes.borrow_mut().clear();
        self.cached_rad2_brushes.borrow_mut().clear();
        self.cached_rr_geoms.borrow_mut().clear();
    }

    fn reset_silk(&mut self) {
        self.silk_meshes = Default::default();
        self.silk_bitmaps = Default::default();
        self.silk_track.clear();
    }

    pub fn hide_backdrop(&mut self) {
        if let Some(backdrop) = self.backdrop.as_mut() {
            backdrop.hide();
        }
    }

    /// Forces window bounds, region, DWM acrylic policy, topmost z-order, and
    /// backdrop sync to be re-applied on the next frame (e.g. after sleep/resume,
    /// monitor/DPI change, or device-loss recovery).
    pub fn invalidate_surface(&mut self) {
        self.last_composition_policy = (u32::MAX, 0);
        self.last_rgn_state = None;
        self.last_bounds = (0, 0, 0, 0);
        self.topmost_applied = false;
        if let Some(backdrop) = self.backdrop.as_mut() {
            backdrop.bounds = None;
        }
    }

    /// Recreates the Direct2D HWND render target and all RT-dependent brushes,
    /// bitmaps, and text layouts referencing them while preserving AppState,
    /// DirectWrite formats, factories, and the backdrop window.
    pub fn recreate_target(&mut self, hwnd: HWND, width: u32, height: u32) -> Result<()> {
        let w = width.max(4);
        let h = height.max(4);
        let (rt, cached_solid, love_rose_brush, noise_brush, frost_noise_brush) =
            unsafe { create_rt_resources(&self.d2d_factory, hwnd, w, h)? };

        self.hwnd_rt = rt.cast::<ID2D1HwndRenderTarget>().ok();
        self.rt = rt;
        self.cached_solid = cached_solid;
        self.love_rose_brush = love_rose_brush;
        self.noise_brush = noise_brush;
        self.frost_noise_brush = frost_noise_brush;

        self.previous_art = None;
        self.cached_art_bmp = None;
        self.cached_art_brush = None;
        self.cached_art_key.clear();
        self.cached_art_rev = 0;

        self.cached_clip_bmps.borrow_mut().clear();
        self.cached_lin2_brushes.borrow_mut().clear();
        self.cached_lin3_brushes.borrow_mut().clear();
        self.cached_rad2_brushes.borrow_mut().clear();
        self.lyrics_mesh_bmp.borrow_mut().take();
        self.reset_silk();
        // Lyric layouts hold drawing-effect references to the previous love_rose_brush.
        self.lyric_layouts.borrow_mut().clear();
        self.feedback_layouts.borrow_mut().clear();
        self.last_measured_lyric.clear();
        self.last_measured_lyric_w = 136.0;

        self.last_px_size = (w, h);
        self.invalidate_surface();
        Ok(())
    }

    fn sync_frosted_glass(&mut self, glass_frost: f32, appearance_mode: AppearanceMode) {
        let Some(backdrop) = self.backdrop.as_ref() else {
            return;
        };
        let hwnd = backdrop.hwnd;
        let (accent_state, gradient_color) = match appearance_mode {
            AppearanceMode::OledBlack => (ACCENT_DISABLED, 0),
            AppearanceMode::LiquidGlass => {
                let frost = glass_frost.clamp(0.0, 1.0);
                // ABGR format: deep obsidian dark base (10, 12, 16) and alpha ~38%..86% for rich iOS/macOS smoked glass.
                let alpha = (96.0 + frost * 124.0).round() as u32;
                (
                    ACCENT_ENABLE_ACRYLICBLURBEHIND,
                    (alpha << 24) | (16 << 16) | (12 << 8) | 10,
                )
            }
        };

        let next_policy = (accent_state, gradient_color);
        if next_policy == self.last_composition_policy {
            return;
        }
        let prev_is_oled = self.last_composition_policy.0 == ACCENT_DISABLED;
        let next_is_oled = appearance_mode == AppearanceMode::OledBlack;
        if self.last_composition_policy.0 == u32::MAX || prev_is_oled != next_is_oled {
            unsafe {
                let (nc_policy, corner, margins) = if next_is_oled {
                    (
                        DWMNCRP_DISABLED.0,
                        DWMWCP_DONOTROUND.0,
                        MARGINS {
                            cxLeftWidth: 0,
                            cxRightWidth: 0,
                            cyTopHeight: 0,
                            cyBottomHeight: 0,
                        },
                    )
                } else {
                    (
                        DWMNCRP_USEWINDOWSTYLE.0,
                        DWMWCP_ROUND.0,
                        MARGINS {
                            cxLeftWidth: -1,
                            cxRightWidth: -1,
                            cyTopHeight: -1,
                            cyBottomHeight: -1,
                        },
                    )
                };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    (&nc_policy as *const i32).cast(),
                    4,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&corner as *const i32).cast(),
                    4,
                );
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            }
        }
        if let Some(set_wca) = self.set_wca {
            let mut policy = AccentPolicy {
                accent_state,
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
        self.last_composition_policy = next_policy;
    }

    // Keep the HWND and its backing store stationary throughout the animation.
    // Allow four DIPs for spring overshoot and use an even width for centering.
    pub fn surface_size(scale: f32) -> (u32, u32) {
        let w = ((metrics::SPLIT_SIZE.0 + 4.0) * scale).ceil() as u32;
        let h = ((metrics::SETTINGS_SIZE.1 + metrics::NOTCH_TOP_BLEED + 6.0) * scale).ceil();
        ((w + 1) & !1, h as u32)
    }

    pub fn content_x(&self, client_x: f32) -> f32 {
        (client_x - self.content_left_px) / self.last_dpi_scale
    }

    // The region clips both acrylic and input. Windows owns the HRGN on success.
    fn sync_window_region(&mut self, hwnd: HWND, rect: (i32, i32, i32, i32, i32)) -> Result<()> {
        if self.last_rgn_state == Some(rect) {
            return Ok(());
        }
        let (left, right, height, diameter, clip_top) = rect;
        unsafe {
            let region = if clip_top >= height {
                CreateRectRgn(0, 0, 0, 0)
            } else {
                let rgn = CreateRoundRectRgn(left, 0, right + 1, height + 1, diameter, diameter);
                if !rgn.is_invalid() && clip_top > 0 {
                    let clip = CreateRectRgn(left, clip_top, right + 1, height + 1);
                    if clip.is_invalid() {
                        let error = windows::core::Error::from_win32();
                        let _ = DeleteObject(HGDIOBJ(rgn.0));
                        return Err(error);
                    }
                    let combined = CombineRgn(rgn, rgn, clip, RGN_AND);
                    let _ = DeleteObject(HGDIOBJ(clip.0));
                    if combined.0 == 0 {
                        let error = windows::core::Error::from_win32();
                        let _ = DeleteObject(HGDIOBJ(rgn.0));
                        return Err(error);
                    }
                }
                rgn
            };
            if region.is_invalid() {
                return Err(windows::core::Error::from_win32());
            }
            if SetWindowRgn(hwnd, region, false) == 0 {
                let error = windows::core::Error::from_win32();
                let _ = DeleteObject(HGDIOBJ(region.0));
                return Err(error);
            }
        }
        self.last_rgn_state = Some(rect);
        Ok(())
    }

    fn posture_top_bleed(state: &AppState) -> f32 {
        (metrics::NOTCH_TOP_BLEED * (1.0 - state.posture_anim)).max(0.0)
    }

    /// Visible shell size, including the portion above the monitor.
    pub fn canvas_size_dips(state: &AppState) -> (f32, f32) {
        (state.anim_w, state.anim_h + Self::posture_top_bleed(state))
    }

    /// Visible bounds used for outside clicks, independent of the larger backing surface.
    pub fn target_screen_bounds(
        state: &AppState,
        monitor_rect: RECT,
        dpi_scale: f32,
    ) -> (i32, i32, i32, i32) {
        let (cw, ch) = Self::canvas_size_dips(state);
        let px_w = 2 * (cw * dpi_scale * 0.5).ceil().max(2.0) as i32;
        let px_h = (ch * dpi_scale).ceil().max(4.0) as i32;

        let mon_cx = (monitor_rect.left + monitor_rect.right) / 2;
        let dst_x = mon_cx - px_w / 2;

        let top_y_dips = -metrics::NOTCH_TOP_BLEED
            + (metrics::NOTCH_TOP_BLEED + metrics::FLOATING_TOP_GAP) * state.posture_anim;
        let base_y = monitor_rect.top + (top_y_dips * dpi_scale).round() as i32;
        let slide_px = (state.hide_progress * (px_h as f32 + 16.0 * dpi_scale)).round() as i32;
        (dst_x, base_y - slide_px, px_w, px_h)
    }

    /// Updates the compact lyric pill target width from the current lyric line,
    /// reusing the cached `NO_WRAP` DirectWrite layout (including Segoe Script "love" spans).
    pub fn sync_compact_lyric_width(&mut self, state: &mut AppState) {
        if state.expanded || !state.lyrics_mode || !state.has_synced_lyrics() {
            return;
        }
        let line = state.active_lyric_text().1;
        let measured = if line.is_empty() {
            136.0
        } else if line == self.last_measured_lyric {
            self.last_measured_lyric_w
        } else {
            let w = self
                .lyric_layout(line, &self.font_label, 1200.0)
                .map(|layout| layout.natural_width)
                .unwrap_or_else(|| self.measure_text_width(line, &self.font_label));
            self.last_measured_lyric.clear();
            self.last_measured_lyric.push_str(line);
            self.last_measured_lyric_w = w;
            w
        };
        state.fit_lyric_width(measured);
    }

    /// Renders and presents Kaze cleanly at `monitor_rect` top-center.
    pub fn render_and_present(
        &mut self,
        hwnd: HWND,
        state: &mut AppState,
        monitor_rect: RECT,
        dpi_scale: f32,
    ) -> Result<()> {
        for attempt in 0..2 {
            match self.render_and_present_once(hwnd, state, monitor_rect, dpi_scale) {
                Ok(()) => return Ok(()),
                Err(err) if attempt == 0 && err.code() == D2DERR_RECREATE_TARGET_HR => {
                    let (sw, sh) = Self::surface_size(dpi_scale);
                    self.recreate_target(hwnd, sw, sh)?;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn render_and_present_once(
        &mut self,
        hwnd: HWND,
        state: &mut AppState,
        monitor_rect: RECT,
        dpi_scale: f32,
    ) -> Result<()> {
        self.last_dpi_scale = dpi_scale;
        let effective_mode = if state.appearance_oled_anim >= 0.995 {
            AppearanceMode::OledBlack
        } else {
            AppearanceMode::LiquidGlass
        };
        self.sync_frosted_glass(state.frost_anim, effective_mode);
        let media = &state.live.media;
        if media.active && (media.art_rev != self.cached_art_rev || media.art_key != self.cached_art_key) {
            if let Some(pair) = self.cached_art_bmp.take().zip(self.cached_art_brush.take()) {
                self.previous_art = Some(pair);
                self.previous_palette = self.cached_art_palette;
            }
            if self.previous_art.is_some() || media.art.is_some() {
                state.artwork_mix = 0.0;
            }
        }
        self.sync_album_art(media);
        self.art_opacity = smooth(0.0, 1.0, state.artwork_mix);
        if self.art_opacity >= 1.0 || !media.active {
            self.previous_art = None;
            self.previous_palette = None;
        }
        if state.expanded || state.expand_progress > 0.005 {
            self.idle_caches_trimmed = false;
        } else if !self.idle_caches_trimmed {
            self.trim_idle_caches();
            self.idle_caches_trimmed = true;
        }
        if state.media_avg_accent != self.cached_art_avg {
            state.media_avg_accent = self.cached_art_avg;
        }
        self.sync_compact_lyric_width(state);

        let (x, dst_y, width, height) = Self::target_screen_bounds(state, monitor_rect, dpi_scale);
        let (surface_w, surface_h) = Self::surface_size(dpi_scale);
        let px_w = (surface_w as i32).max(width);
        let px_h = (surface_h as i32).max(height);
        let left = (px_w - width) / 2;
        let dst_x = x - left;
        let bounds = (dst_x, dst_y, px_w, px_h);
        let diameter = (16.0 * dpi_scale).round().max(4.0) as i32;
        // Never let Top Notch bleed or the auto-hide slide poke into a monitor stacked above.
        let clip_top = (monitor_rect.top - dst_y).max(0);
        let region = (left, left + width, height, diameter, clip_top);
        // Clip before changing window bounds or drawing a smaller shell.
        if self.last_bounds != bounds || self.last_rgn_state.is_some_and(
            |(l, r, h, _, ct)| left >= l && left + width <= r && height <= h && clip_top >= ct,
        ) {
            self.sync_window_region(hwnd, region)?;
        }

        unsafe {
            if bounds != self.last_bounds {
                let mut flags = SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW;
                if self.last_bounds.2 == px_w && self.last_bounds.3 == px_h {
                    flags |= SWP_NOSIZE;
                }
                if self.last_bounds.0 == dst_x && self.last_bounds.1 == dst_y {
                    flags |= SWP_NOMOVE;
                }
                let z_after = if self.topmost_applied {
                    flags |= SWP_NOZORDER;
                    HWND::default()
                } else {
                    self.topmost_applied = true;
                    HWND_TOPMOST
                };
                SetWindowPos(hwnd, z_after, dst_x, dst_y, px_w, px_h, flags)?;
                self.last_bounds = bounds;
            }

            let new_px = (px_w as u32, px_h as u32);
            if new_px != self.last_px_size {
                if let Some(hwnd_rt) = self.hwnd_rt.as_ref() {
                    hwnd_rt.Resize(&D2D_SIZE_U {
                        width: new_px.0,
                        height: new_px.1,
                    })?;
                }
                self.last_px_size = new_px;
            }
        }

        self.silk_needs_frame.set(false);
        let silk_visible = state.config.lyrics_backdrop == LyricsBackdrop::Silk
            && state.expand_progress > 0.0
            && (matches!(state.panel_view(), PanelView::Lyrics(_))
                || matches!(state.previous_view, Some(PanelView::Lyrics(_))));
        if !silk_visible || self.silk_track != state.live.media.art_key {
            self.reset_silk();
            if silk_visible {
                self.silk_track.clone_from(&state.live.media.art_key);
            }
        }
        let (cw, ch) = Self::canvas_size_dips(state);
        // Keep the fractional center independent of the rounded Win32 region.
        self.content_left_px = (px_w as f32 - cw * dpi_scale) * 0.5;
        let top_offset = Self::posture_top_bleed(state);
        let body_rect = RectF::new(0.0, top_offset, state.anim_w, state.anim_h);

        let tokens =
            ThemeTokens::with_transition(&state.config, state.current_accent(), state.appearance_oled_anim);
        state.hit_regions.clear();
        state.frost_slider_rect = None;
        state.volume_slider_rect = None;
        state.mic_volume_slider_rect = None;
        state.brightness_slider_rect = None;
        state.media_seek_rect = None;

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
                M31: self.content_left_px,
                M32: 0.0,
            };
            self.rt.SetTransform(&scale_mtx);

            let result = self.with_clip(RectF::new(0.0, 0.0, cw, ch), || {
                self.draw_shell_glass_sheen(state, &tokens, cw, ch, body_rect)
                    .and_then(|_| self.draw_panel(state, &tokens, body_rect))
            });
            // Direct2D draws to an offscreen buffer, but EndDraw presents into
            // the current window region. Finish the draw before revealing a
            // growing region, then immediately present the completed frame.
            let region_result = if result.is_ok() && self.last_rgn_state != Some(region) {
                self.rt.Flush(None, None).and_then(|_| self.sync_window_region(hwnd, region))
            } else {
                Ok(())
            };
            let end_res = self.rt.EndDraw(None, None);
            if let Err(err) = end_res {
                if err.code() == D2DERR_RECREATE_TARGET_HR {
                    return Err(err);
                }
                state.dirty = true;
                return Err(err);
            }
            result?;
            region_result?;
            let bd_top = dst_y.max(monitor_rect.top);
            let bd_h = (dst_y + height) - bd_top;
            if effective_mode == AppearanceMode::LiquidGlass && bd_h > 0 {
                if let Some(backdrop) = self.backdrop.as_mut() {
                    backdrop.sync(hwnd, (x, bd_top, width, bd_h))?;
                }
            } else {
                self.hide_backdrop();
            }
            let _ = ValidateRect(hwnd, None);
        }

        state.dirty = self.silk_needs_frame.get();
        Ok(())
    }

    #[cfg(feature = "demo-render")]
    pub fn new_offscreen(
        wic_bitmap: &windows::Win32::Graphics::Imaging::IWICBitmap,
    ) -> Result<Self> {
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
            let rt: ID2D1RenderTarget = d2d_factory.CreateWicBitmapRenderTarget(wic_bitmap, &rt_props)?;
            let cached_solid = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
                None,
            )?;
            let love_rose_brush = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 1.0, g: 0.68, b: 0.80, a: 1.0 },
                None,
            )?;
            let noise_brush = create_glass_grain_bitmap(&rt).and_then(|grain| {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                };
                rt.CreateBitmapBrush(&grain, Some(&props), None).ok()
            });
            let frost_noise_brush = create_frost_grain_bitmap(&rt).and_then(|grain| {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                };
                rt.CreateBitmapBrush(&grain, Some(&props), None).ok()
            });
            let round_stroke = d2d_factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let mk = |family: windows::core::PCWSTR, fallback: windows::core::PCWSTR, weight, size, nowrap| {
                create_text_format(&dwrite_factory, family, weight, size, nowrap)
                    .or_else(|_| create_text_format(&dwrite_factory, fallback, weight, size, nowrap))
            };
            let font_title = mk(w!("Segoe UI Variable Display"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.5, true)?;
            let font_big = mk(w!("Segoe UI Variable Display"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 22.0, true)?;
            let font_lyric_active = mk(w!("Segoe UI Variable Display"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 18.5, false)?;
            let font_lyric_split = mk(w!("Segoe UI Variable Display"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 22.5, false)?;
            let font_body = mk(w!("Segoe UI Variable Text"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_REGULAR, 12.5, false)?;
            let font_label = mk(w!("Segoe UI Variable Text"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_MEDIUM, 12.0, true)?;
            let font_small = mk(w!("Segoe UI Variable Text"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_REGULAR, 11.0, true)?;
            let font_micro = mk(w!("Segoe UI Variable Text"), w!("Segoe UI"), DWRITE_FONT_WEIGHT_MEDIUM, 9.5, true)?;
            let font_mono = create_text_format(&dwrite_factory, w!("Consolas"), DWRITE_FONT_WEIGHT_MEDIUM, 11.5, true)?;

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                rt,
                hwnd_rt: None,
                font_title,
                font_big,
                font_lyric_active,
                font_lyric_split,
                font_body,
                font_label,
                font_small,
                font_micro,
                font_mono,
                backdrop: None,
                set_wca: None,
                cached_solid,
                love_rose_brush,
                round_stroke,
                noise_brush,
                frost_noise_brush,
                last_composition_policy: (u32::MAX, 0),
                last_rgn_state: None,
                content_left_px: 0.0,
                last_bounds: (0, 0, 0, 0),
                last_px_size: (1920, 1080),
                last_dpi_scale: 1.0,
                topmost_applied: false,
                previous_art: None,
                art_opacity: 1.0,
                cached_art_key: String::new(),
                cached_art_rev: 0,
                cached_art_bmp: None,
                cached_art_brush: None,
                cached_art_glow: None,
                cached_art_palette: None,
                previous_palette: None,
                cached_art_avg: None,
                cached_clip_bmps: RefCell::new(HashMap::new()),
                cached_clip_tick: Cell::new(0),
                cached_lin2_brushes: RefCell::new(HashMap::with_capacity(64)),
                cached_lin3_brushes: RefCell::new(HashMap::with_capacity(32)),
                cached_rad2_brushes: RefCell::new(HashMap::with_capacity(32)),
                lyrics_mesh_bmp: RefCell::new(None),
                lyrics_mesh_buf: RefCell::new(Vec::new()),
                silk_meshes: Default::default(),
                silk_bitmaps: Default::default(),
                silk_needs_frame: Cell::new(false),
                silk_track: String::new(),
                cached_rr_geoms: RefCell::new(HashMap::with_capacity(16)),
                lyric_layouts: RefCell::default(),
                feedback_layouts: RefCell::default(),
                idle_caches_trimmed: true,
                last_measured_lyric: String::new(),
                last_measured_lyric_w: 136.0,
                utf16_scratch: RefCell::new(Vec::with_capacity(128)),
            })
        }
    }

    /// Renders Kaze into a full-screen offscreen WIC bitmap and returns
    /// `(shell_x_px, shell_y_px, shell_w_px, shell_h_px, corner_radius_px)`
    /// plus the `top_offset` in DIPs used for positioning.
    #[cfg(feature = "demo-render")]
    pub fn render_offscreen(
        &mut self,
        state: &mut AppState,
        screen_w: u32,
        screen_h: u32,
        dpi_scale: f32,
    ) -> Result<(f32, f32, f32, f32, f32)> {
        self.last_dpi_scale = dpi_scale;
        let media = &state.live.media;
        if media.active && (media.art_rev != self.cached_art_rev || media.art_key != self.cached_art_key) {
            if let Some(pair) = self.cached_art_bmp.take().zip(self.cached_art_brush.take()) {
                self.previous_art = Some(pair);
                self.previous_palette = self.cached_art_palette;
            }
            if self.previous_art.is_some() || media.art.is_some() {
                state.artwork_mix = 0.0;
            }
        }
        self.sync_album_art(media);
        self.art_opacity = smooth(0.0, 1.0, state.artwork_mix);
        if self.art_opacity >= 1.0 || !media.active {
            self.previous_art = None;
            self.previous_palette = None;
        }
        if state.media_avg_accent != self.cached_art_avg {
            state.media_avg_accent = self.cached_art_avg;
        }
        self.sync_compact_lyric_width(state);
        self.silk_needs_frame.set(false);
        let silk_visible = state.config.lyrics_backdrop == LyricsBackdrop::Silk
            && state.expand_progress > 0.0
            && (matches!(state.panel_view(), PanelView::Lyrics(_))
                || matches!(state.previous_view, Some(PanelView::Lyrics(_))));
        if !silk_visible || self.silk_track != state.live.media.art_key {
            self.reset_silk();
            if silk_visible {
                self.silk_track.clone_from(&state.live.media.art_key);
            }
        }
        let (cw, ch) = Self::canvas_size_dips(state);
        let top_offset = Self::posture_top_bleed(state);
        let body_rect = RectF::new(0.0, top_offset, state.anim_w, state.anim_h);
        let radius = 8.0_f32.min(cw * 0.5).min(ch * 0.5);

        let top_y_dips = -metrics::NOTCH_TOP_BLEED
            + (metrics::NOTCH_TOP_BLEED + metrics::FLOATING_TOP_GAP) * state.posture_anim;
        let dst_x_px = (screen_w as f32 - cw * dpi_scale) * 0.5;
        let dst_y_px = top_y_dips * dpi_scale;
        let _ = screen_h;

        let tokens = ThemeTokens::with_transition(
            &state.config,
            state.current_accent(),
            state.appearance_oled_anim,
        );
        state.hit_regions.clear();
        state.frost_slider_rect = None;
        state.volume_slider_rect = None;
        state.mic_volume_slider_rect = None;
        state.brightness_slider_rect = None;
        state.media_seek_rect = None;

        unsafe {
            self.rt.BeginDraw();
            self.rt.SetTransform(&windows::Foundation::Numerics::Matrix3x2::identity());
            self.rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

            let mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: dpi_scale,
                M12: 0.0,
                M21: 0.0,
                M22: dpi_scale,
                M31: dst_x_px,
                M32: dst_y_px,
            };
            self.rt.SetTransform(&mtx);

            let clip_res = if let Ok(geom) = self.d2d_factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: 0.0, top: 0.0, right: cw, bottom: ch },
                radiusX: radius,
                radiusY: radius,
            }) {
                self.rt.PushLayer(
                    &D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: cw, bottom: ch },
                        geometricMask: std::mem::ManuallyDrop::new(Some(geom.cast()?)),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                    },
                    None,
                );
                let r = self.draw_shell_glass_sheen(state, &tokens, cw, ch, body_rect)
                    .and_then(|_| self.draw_panel(state, &tokens, body_rect));
                self.rt.PopLayer();
                r
            } else {
                Ok(())
            };
            let end_res = self.rt.EndDraw(None, None);
            clip_res?;
            end_res?;
        }
        let visible_y_px = (dst_y_px + top_offset * dpi_scale).max(0.0);
        let shell_x_px = dst_x_px;
        let shell_y_px = if state.posture_anim > 0.5 { dst_y_px } else { visible_y_px };
        let shell_w_px = cw * dpi_scale;
        let shell_h_px = (dst_y_px + ch * dpi_scale) - shell_y_px;
        Ok((shell_x_px, shell_y_px, shell_w_px, shell_h_px, radius * dpi_scale))
    }

    fn lyrics_palette(&self, ambient: D2D1_COLOR_F) -> ArtLiquidPalette {
        let end = self.cached_art_palette.unwrap_or_else(|| palette_from_seed(ambient));
        let Some(start) = self.previous_palette else { return end };
        let mix = self.art_opacity;
        ArtLiquidPalette {
            light_a: lerp_color(start.light_a, end.light_a, mix),
            light_b: lerp_color(start.light_b, end.light_b, mix),
            mid: lerp_color(start.mid, end.mid, mix),
            dark_a: lerp_color(start.dark_a, end.dark_a, mix),
            dark_b: lerp_color(start.dark_b, end.dark_b, mix),
        }
    }

    // Composite the whole subtree once. Bitmaps, custom glows and text then
    // share the same fade, without multiplying foreground alpha twice.
    pub fn fade(&self, rect: RectF, opacity: f32, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        if opacity <= 0.001 { return Ok(()); }
        if opacity >= 0.999 { return draw(); }
        unsafe {
            self.rt.PushLayer(&D2D1_LAYER_PARAMETERS {
                contentBounds: to_d2d_rect(rect),
                opacity,
                ..Default::default()
            }, None);
        }
        let result = draw();
        unsafe { self.rt.PopLayer(); }
        result
    }

    /// Clips `draw` to `rect` and softly fades top/bottom edges to transparent
    /// whenever content is scrolled past them. Uses a real D2D alpha mask layer
    /// so it blends seamlessly over both Liquid Glass and OLED Black.
    pub fn scroll_fade_v(
        &self,
        rect: RectF,
        scroll: f32,
        max_scroll: f32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.scroll_fade_axis(rect, false, scroll, max_scroll, draw)
    }

    /// Horizontal counterpart of `scroll_fade_v` for carousels like Wallpaper.
    pub fn scroll_fade_h(
        &self,
        rect: RectF,
        scroll: f32,
        max_scroll: f32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.scroll_fade_axis(rect, true, scroll, max_scroll, draw)
    }

    fn scroll_fade_axis(
        &self,
        rect: RectF,
        horizontal: bool,
        scroll: f32,
        max_scroll: f32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        const FADE_SPAN: f32 = 24.0;
        let len = if horizontal { rect.w } else { rect.h };
        let start_fade = (scroll / FADE_SPAN).clamp(0.0, 1.0) * FADE_SPAN.min(len * 0.35);
        let end_fade = ((max_scroll - scroll) / FADE_SPAN).clamp(0.0, 1.0) * FADE_SPAN.min(len * 0.35);
        if (start_fade <= 0.5 && end_fade <= 0.5) || len <= 2.0 {
            return self.with_clip(rect, draw);
        }
        let s_pos = (start_fade / len).clamp(0.0, 0.45);
        let e_pos = (1.0 - end_fade / len).clamp(0.55, 1.0);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if start_fade > 0.5 { 0.0 } else { 1.0 } },
            },
            D2D1_GRADIENT_STOP {
                position: s_pos,
                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
            },
            D2D1_GRADIENT_STOP {
                position: e_pos,
                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if end_fade > 0.5 { 0.0 } else { 1.0 } },
            },
        ];
        let (p0, p1) = if horizontal {
            (
                D2D_POINT_2F { x: rect.x, y: rect.y },
                D2D_POINT_2F { x: rect.x + rect.w, y: rect.y },
            )
        } else {
            (
                D2D_POINT_2F { x: rect.x, y: rect.y },
                D2D_POINT_2F { x: rect.x, y: rect.y + rect.h },
            )
        };
        let mask_brush: Option<ID2D1Brush> = unsafe {
            self.rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_1_0, D2D1_EXTEND_MODE_CLAMP)
                .ok()
                .and_then(|col| {
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: p0,
                        endPoint: p1,
                    };
                    self.rt.CreateLinearGradientBrush(&props, None, &col).ok()
                })
                .map(Into::into)
        };
        let Some(brush) = mask_brush else {
            return self.with_clip(rect, draw);
        };
        let mut params = D2D1_LAYER_PARAMETERS {
            contentBounds: to_d2d_rect(rect),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(Some(brush)),
            ..Default::default()
        };
        unsafe {
            self.rt.PushLayer(&params, None);
        }
        let result = self.with_clip(rect, draw);
        unsafe {
            self.rt.PopLayer();
            std::mem::ManuallyDrop::drop(&mut params.opacityBrush);
        }
        result
    }

    fn draw_panel(&self, state: &mut AppState, tokens: &ThemeTokens, body: RectF) -> Result<()> {
        let t = state.expand_progress;
        if t <= 0.0 {
            return shell::draw_compact_notch(self, state, tokens, body, false);
        }
        let (pw, ph) = state.panel_size();
        // Keep all line breaks, nav widths and column anchors at their destination
        // sizes while the HWND reveals the scene from its top center.
        let panel = RectF::new((body.w - pw) * 0.5, body.y, pw, ph);
        let (cw, ch) = state.compact_origin;
        let compact = RectF::new((body.w - cw) * 0.5, body.y, cw, ch);
        let shared_art = t < 1.0 && state.compact_page() == CompactPage::Media
            && state.active_adjustment().is_none()
            && matches!(state.panel_view(), PanelView::Lyrics(crate::config::LyricsLayout::Split))
            && state.previous_view.is_none();
        let moving_cover = shared_art.then(|| {
            let (row, scale) = shell::compact_page_row(compact, state.has_compact_pages());
            let start = RectF::new(row.x + 8.0 * scale, row.y + (row.h - 26.0) * 0.5 * scale,
                26.0 * scale, 26.0 * scale);
            let end = lyrics::split_art_rect(shell::content_rect(panel));
            let art = start.interpolate(end, t);
            let radius = 6.5 * scale + (12.0 - 6.5 * scale) * t;
            (art, radius)
        });
        let outgoing = 1.0 - smooth(0.02, 0.39, t);
        let reveal = smooth(0.29, 0.94, t);
        self.fade(compact, outgoing, || {
            shell::draw_compact_notch(self, state, tokens, compact, shared_art)
        })?;
        state.hit_regions.clear();
        self.fade(panel, reveal, || {
            shell::draw_expanded_shell(self, state, tokens, panel, moving_cover.map(|(rect, _)| rect))
        })?;
        if let Some((art, radius)) = moving_cover {
            lyrics::draw_cover(self, tokens, art, radius)?;
        }
        if !state.expanded || reveal < 0.65 {
            state.hit_regions.clear();
            if !state.expanded {
                state.hit_regions.push(crate::state::HitRegion { rect: body, action: HitAction::ExpandPill });
            }
        }
        Ok(())
    }

    pub fn push_scale_at(
        &self,
        scale: f32,
        cx: f32,
        cy: f32,
    ) -> windows::Foundation::Numerics::Matrix3x2 {
        let mut prev = windows::Foundation::Numerics::Matrix3x2::default();
        unsafe {
            self.rt.GetTransform(&mut prev);
            let tx = cx * (1.0 - scale);
            let ty = cy * (1.0 - scale);
            let next = windows::Foundation::Numerics::Matrix3x2 {
                M11: scale * prev.M11,
                M12: scale * prev.M12,
                M21: scale * prev.M21,
                M22: scale * prev.M22,
                M31: tx * prev.M11 + ty * prev.M21 + prev.M31,
                M32: tx * prev.M12 + ty * prev.M22 + prev.M32,
            };
            self.rt.SetTransform(&next);
        }
        prev
    }

    pub fn restore_transform(&self, prev: windows::Foundation::Numerics::Matrix3x2) {
        unsafe {
            self.rt.SetTransform(&prev);
        }
    }

    /// Runs `draw` with a balanced scale around `(cx, cy)` plus translation `(dx, dy)`.
    /// Always restores the previous render-target transform, including on error paths.
    pub fn with_transform<T>(
        &self,
        cx: f32,
        cy: f32,
        scale: f32,
        dx: f32,
        dy: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if (scale - 1.0).abs() < 0.0005 && dx.abs() < 0.05 && dy.abs() < 0.05 {
            return draw();
        }
        let mut prev = windows::Foundation::Numerics::Matrix3x2::default();
        unsafe {
            self.rt.GetTransform(&mut prev);
            let tx = cx * (1.0 - scale) + dx;
            let ty = cy * (1.0 - scale) + dy;
            let next = windows::Foundation::Numerics::Matrix3x2 {
                M11: scale * prev.M11,
                M12: scale * prev.M12,
                M21: scale * prev.M21,
                M22: scale * prev.M22,
                M31: tx * prev.M11 + ty * prev.M21 + prev.M31,
                M32: tx * prev.M12 + ty * prev.M22 + prev.M32,
            };
            self.rt.SetTransform(&next);
        }
        let res = draw();
        self.restore_transform(prev);
        res
    }

    fn draw_shell_glass_sheen(
        &self,
        state: &AppState,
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

            let compact_hover = if state.expand_progress < 0.25 {
                state.hover_t(HitAction::ExpandPill)
            } else {
                0.0
            };
            let tab_t = smooth(0.0, 1.0, state.spring_tab.value);
            let lyrics = matches!(state.panel_view(), PanelView::Lyrics(_));
            let was_lyrics = matches!(state.previous_view, Some(PanelView::Lyrics(_)));
            let lyrics_backdrop_alpha = smooth(0.06, 0.93, state.expand_progress)
                * match (was_lyrics, lyrics) {
                    (true, true) => 1.0,
                    (false, true) => tab_t,
                    (true, false) => 1.0 - tab_t,
                    _ => 0.0,
                };

            // Fade the compact media glow away early when opening Silk, keeping
            // the expanding shell quiet until the destination mesh fades in.
            let compact_glow = if lyrics && state.config.lyrics_backdrop == LyricsBackdrop::Silk {
                1.0 - smooth(0.0, 0.20, state.expand_progress)
            } else {
                1.0
            };
            let oled_t = tokens.oled_t.clamp(0.0, 1.0);
            let glass_t = 1.0 - oled_t;

            let compact_banner = state.expand_progress < 0.35
                && (state.is_battery_banner_active() || state.is_focus_banner_active());

            if glass_t > 0.005 {
                // Subtle top-curved liquid-glass reflection band across upper ~38%
                let hl_h = (body.h * 0.38).clamp(6.0, 140.0);
                let hl_brush = self.vertical_gradient_brush(
                    body.y,
                    body.y + hl_h,
                    tokens.shell_highlight_top,
                    tokens.shell_highlight_bottom,
                )?;
                self.rt.FillRectangle(
                    &to_d2d_rect(RectF::new(0.0, body.y, cw, hl_h)),
                    &hl_brush,
                );

                // Edge-to-edge Lyrics liquid color pool in Liquid Glass mode
                if lyrics_backdrop_alpha > 0.005 {
                    let glow_base = self.cached_art_glow.unwrap_or(tokens.accent);
                    lyrics::draw_glass_lyrics_backdrop(
                        self,
                        state,
                        full,
                        body.y,
                        lyrics_backdrop_alpha * glass_t,
                        glow_base,
                    )?;
                }

                // Ambient media color bleed (crossfades out when Lyrics full-bleed mesh or battery banner takes over)
                if state.live.media.active && lyrics_backdrop_alpha < 0.995 && !compact_banner {
                    let glow_base = self.cached_art_glow.unwrap_or(tokens.accent);
                    let mut inner = glow_base;
                    let blend = smooth(0.0, 0.8, state.expand_progress);
                    inner.a = (0.22 - 0.11 * blend) * (1.0 - lyrics_backdrop_alpha) * glass_t * compact_glow;
                    let mut outer = glow_base;
                    outer.a = 0.0;
                    let gx = body.x + 26.0 + 70.0 * blend;
                    let gy = body.y + body.h * 0.5;
                    let rx = (cw * 0.45).max(80.0);
                    let ry = (ch * 0.85).max(40.0);
                    self.draw_radial_glow(gx, gy, rx, ry, inner, outer)?;
                } else if compact_hover > 0.01 && !compact_banner {
                    let mut inner = tokens.accent;
                    inner.a = 0.18 * compact_hover * glass_t;
                    let mut outer = tokens.accent;
                    outer.a = 0.0;
                    self.draw_radial_glow(
                        body.x + body.w * 0.5,
                        body.y + body.h * 0.5,
                        body.w * 0.52,
                        body.h * 1.1,
                        inner,
                        outer,
                    )?;
                }

                // Ultra-fine frosted micro-grain texture (suppressed near OLED pure black)
                if glass_t > 0.15 {
                    if let Some(ref grain_brush) = self.noise_brush {
                        self.rt.FillRectangle(&to_d2d_rect(full), grain_brush);
                    }
                }
            }

            if oled_t > 0.005 && state.live.media.active && !compact_banner {
                let glow_base = self.cached_art_glow.unwrap_or(tokens.accent);

                if state.expand_progress < 0.35 {
                    let compact_fade = 1.0 - (state.expand_progress / 0.35).clamp(0.0, 1.0);
                    let mut inner = glow_base;
                    inner.a = 0.30 * compact_fade * oled_t * compact_glow;
                    let mut outer = glow_base;
                    outer.a = 0.0;
                    let rx = (body.w * 0.45).min(196.0).max(72.0);
                    let ry = (body.h * 0.84).max(16.0);
                    self.draw_radial_glow(
                        body.x + 6.0,
                        body.y + body.h,
                        rx,
                        ry,
                        inner,
                        outer,
                    )?;
                }

                if lyrics_backdrop_alpha > 0.005 {
                    lyrics::draw_oled_lyrics_backdrop(
                        self,
                        state,
                        full,
                        body.y,
                        lyrics_backdrop_alpha * oled_t,
                        glow_base,
                    )?;
                }
            }

            // Outer & inner optical glass rims (Liquid Glass only; fades cleanly out in OLED Black)
            if glass_t > 0.005 {
                let rim_top = lerp_color(
                    tokens.rim_top,
                    tokens.accent_stroke,
                    compact_hover * 0.55 * glass_t,
                );
                let rim_outer = lerp_color(
                    tokens.rim_outer,
                    tokens.accent_soft_bottom,
                    compact_hover * 0.45 * glass_t,
                );
                if rim_top.a > 0.002 || rim_outer.a > 0.002 {
                    let rim = self.vertical_gradient_brush(
                        body.y,
                        body.y + body.h,
                        rim_top,
                        rim_outer,
                    )?;
                    let rim_rect = RectF::new(0.5, 0.5, cw - 1.0, ch - 1.0);
                    let rr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(rim_rect),
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    self.rt.DrawRoundedRectangle(&rr, &rim, 1.0, None);
                }
            }

            // Inner hairline highlight along the visible glass edge (fades out via rim_inner)
            if ch > 22.0 && tokens.rim_inner.a > 0.002 {
                let inner_rim = self.vertical_gradient_brush(
                    body.y,
                    body.y + body.h * 0.6,
                    tokens.rim_inner,
                    tokens.shell_highlight_bottom,
                )?;
                let inner_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(RectF::new(1.5, 1.5, cw - 3.0, ch - 3.0)),
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                self.rt.DrawRoundedRectangle(&inner_rr, &inner_rim, 1.0, None);
            }

            // Subtle specular catchlight sweeping the top rim as Notch detaches into Floating Pill.
            let detach_pulse = (state.posture_anim.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
            if glass_t > 0.005 && detach_pulse > 0.01 {
                let mut sheen = tokens.card_catchlight;
                sheen.a *= 0.85 * detach_pulse * glass_t;
                let brush = self.solid_brush(sheen)?;
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(RectF::new(0.5, 0.5, cw - 1.0, ch - 1.0)),
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                self.rt.DrawRoundedRectangle(&rr, &brush, 1.25, None);
            }
        }
        Ok(())
    }

    pub fn draw_radial_glow(
        &self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        inner: D2D1_COLOR_F,
        outer: D2D1_COLOR_F,
    ) -> Result<()> {
        unsafe {
            let brush = self.radial_gradient_brush(cx, cy, rx, ry, inner, outer)?;
            self.rt.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: rx.max(1.0),
                    radiusY: ry.max(1.0),
                },
                &brush,
            );
        }
        Ok(())
    }

    /// Draws an elliptical radial glow clipped strictly inside a rounded rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_radial_glow(
        &self,
        rect: RectF,
        radius: f32,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        inner: D2D1_COLOR_F,
        outer: D2D1_COLOR_F,
    ) -> Result<()> {
        unsafe {
            let brush = self.radial_gradient_brush(cx, cy, rx, ry, inner, outer)?;
            if radius == 0.0 && outer.a == 0.0 {
                // The transparent outer stop contributes nothing beyond the ellipse.
                let bounds = RectF::new(cx - rx, cy - ry, rx * 2.0, ry * 2.0);
                if let Some(area) = bounds.intersect(rect) {
                    self.rt.FillRectangle(&to_d2d_rect(area), &brush);
                }
            } else {
                let geom = self.cached_rounded_rect_geometry(rect, radius)?;
                self.rt.FillGeometry(&geom, &brush, None);
            }
        }
        Ok(())
    }

    /// Renders a precomputed, dithered `f32 -> BGRA8` premultiplied pool backdrop (`Aura`)
    /// across `rect` with linear interpolation. Avoids Direct2D's un-dithered 8-bit
    /// radial gradient contour rings completely while staying fast via a reused bitmap.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_lyrics_mesh_bitmap(
        &self,
        rect: RectF,
        body_y: f32,
        view_alpha: f32,
        oled: bool,
        g_top: D2D1_COLOR_F,
        g_mid: D2D1_COLOR_F,
        g_bot: D2D1_COLOR_F,
        pools: &[(D2D1_COLOR_F, f32, f32, f32, f32, f32)],
    ) -> Result<()> {
        const W: usize = 240;
        const H: usize = 140;
        let opacity = view_alpha.clamp(0.0, 1.0);
        if opacity <= 0.005 || rect.w <= 1.0 || rect.h <= 1.0 {
            return Ok(());
        }

        let top_floor = if oled { body_y + 12.0 } else { body_y };
        let avail_h = (rect.h - top_floor).max(60.0);
        let grad_top_y = if oled {
            top_floor + avail_h * 0.06
        } else {
            top_floor
        };
        let grad_span = (rect.y + rect.h - grad_top_y).max(1.0);
        let mid_pos = if oled { 0.48_f32 } else { 0.34_f32 };
        let inv_mid = 1.0 / mid_pos;
        let inv_tail = 1.0 / (1.0 - mid_pos);
        let fade_span = (avail_h * 0.24).max(1.0);

        let inv_rx_ry: [(D2D1_COLOR_F, f32, f32, f32, f32, f32); 6] = [
            (pools[0].0, pools[0].1, pools[0].2, 1.0 / pools[0].3.max(1.0), 1.0 / pools[0].4.max(1.0), pools[0].5),
            (pools[1].0, pools[1].1, pools[1].2, 1.0 / pools[1].3.max(1.0), 1.0 / pools[1].4.max(1.0), pools[1].5),
            (pools[2].0, pools[2].1, pools[2].2, 1.0 / pools[2].3.max(1.0), 1.0 / pools[2].4.max(1.0), pools[2].5),
            (pools[3].0, pools[3].1, pools[3].2, 1.0 / pools[3].3.max(1.0), 1.0 / pools[3].4.max(1.0), pools[3].5),
            (pools[4].0, pools[4].1, pools[4].2, 1.0 / pools[4].3.max(1.0), 1.0 / pools[4].4.max(1.0), pools[4].5),
            (pools[5].0, pools[5].1, pools[5].2, 1.0 / pools[5].3.max(1.0), 1.0 / pools[5].4.max(1.0), pools[5].5),
        ];

        let mut buf = self.lyrics_mesh_buf.borrow_mut();
        buf.resize(W * H * 4, 0);

        let step_x = rect.w / (W - 1) as f32;
        let step_y = rect.h / (H - 1) as f32;

        for iy in 0..H {
            let y = rect.y + iy as f32 * step_y;
            let row_off = iy * W * 4;

            if oled && y <= top_floor {
                buf[row_off..row_off + W * 4].fill(0);
                continue;
            }

            let top_fade = if oled {
                let u = ((y - top_floor) / fade_span).clamp(0.0, 1.0);
                u * u * (3.0 - 2.0 * u)
            } else {
                1.0
            };

            let gy = ((y - grad_top_y) / grad_span).clamp(0.0, 1.0);
            let (base_r, base_g, base_b, base_a) = if gy < mid_pos {
                let t = gy * inv_mid;
                (
                    g_top.r + (g_mid.r - g_top.r) * t,
                    g_top.g + (g_mid.g - g_top.g) * t,
                    g_top.b + (g_mid.b - g_top.b) * t,
                    g_top.a + (g_mid.a - g_top.a) * t,
                )
            } else {
                let t = (gy - mid_pos) * inv_tail;
                (
                    g_mid.r + (g_bot.r - g_mid.r) * t,
                    g_mid.g + (g_bot.g - g_mid.g) * t,
                    g_mid.b + (g_bot.b - g_mid.b) * t,
                    g_mid.a + (g_bot.a - g_mid.a) * t,
                )
            };

            let base_pr = base_r * base_a;
            let base_pg = base_g * base_a;
            let base_pb = base_b * base_a;
            let fy = iy as f32;

            for ix in 0..W {
                let x = rect.x + ix as f32 * step_x;
                let mut pr = base_pr;
                let mut pg = base_pg;
                let mut pb = base_pb;
                let mut aa = base_a;

                for &(col, px, py, inv_rx, inv_ry, alpha) in &inv_rx_ry {
                    let dx = (x - px) * inv_rx;
                    let dy = (y - py) * inv_ry;
                    let d2 = dx * dx + dy * dy;
                    if d2 < 1.0 {
                        let t = 1.0 - d2;
                        let pa = alpha * (t * t * t);
                        let inv = 1.0 - pa;
                        pr = pr * inv + col.r * pa;
                        pg = pg * inv + col.g * pa;
                        pb = pb * inv + col.b * pa;
                        aa = aa * inv + pa;
                    }
                }

                if oled {
                    pr *= top_fade;
                    pg *= top_fade;
                    pb *= top_fade;
                    aa *= top_fade;
                }

                let idx = row_off + ix * 4;
                if aa <= 0.0005 {
                    buf[idx] = 0;
                    buf[idx + 1] = 0;
                    buf[idx + 2] = 0;
                    buf[idx + 3] = 0;
                } else {
                    let fx = ix as f32;
                    let ign = (52.982_918_f32
                        * (0.067_110_56_f32 * fx + 0.005_837_15_f32 * fy).fract())
                        .fract();
                    let d = (ign - 0.5) * 1.5;
                    let a_u8 = (aa * 255.0 + d).round().clamp(0.0, 255.0) as u8;
                    let a_max = a_u8 as f32;
                    buf[idx] = (pb * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 1] = (pg * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 2] = (pr * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 3] = a_u8;
                }
            }
        }

        self.present_lyrics_mesh_buf(rect, W as u32, H as u32, &buf, opacity)
    }

    fn present_lyrics_mesh_buf(
        &self,
        rect: RectF,
        w: u32,
        h: u32,
        buf: &[u8],
        opacity: f32,
    ) -> Result<()> {
        self.present_mesh_bitmap(&self.lyrics_mesh_bmp, rect, w, h, buf, opacity)
    }

    fn present_mesh_bitmap(
        &self,
        bitmap: &RefCell<Option<ID2D1Bitmap>>,
        rect: RectF,
        w: u32,
        h: u32,
        buf: &[u8],
        opacity: f32,
    ) -> Result<()> {
        let mut bmp_slot = bitmap.borrow_mut();
        let size_matches = bmp_slot
            .as_ref()
            .is_some_and(|b| unsafe {
                let s = b.GetPixelSize();
                s.width == w && s.height == h
            });
        unsafe {
            let bmp = if size_matches {
                let existing = bmp_slot.as_ref().unwrap();
                let dst = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_U {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                existing.CopyFromMemory(Some(&dst), buf.as_ptr() as *const _, w * 4)?;
                existing.clone()
            } else {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let created = self.rt.CreateBitmap(
                    D2D_SIZE_U { width: w, height: h },
                    Some(buf.as_ptr() as *const _),
                    w * 4,
                    &props,
                )?;
                *bmp_slot = Some(created.clone());
                created
            };
            self.rt.DrawBitmap(
                &bmp,
                Some(&to_d2d_rect(rect)),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        Ok(())
    }

    /// Prepare the Silk mesh at destination size without blocking the UI thread.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_apple_fluid_mesh(
        &self,
        state: &AppState,
        rect: RectF,
        body_y: f32,
        view_alpha: f32,
        oled: bool,
        palette: &ArtLiquidPalette,
        phase: f32,
        pulse: f32,
    ) -> Result<()> {
        let index = usize::from(oled);
        let mut mesh = self.silk_meshes[index].borrow_mut();
        let (width, height) = if matches!(state.panel_view(), PanelView::Lyrics(_)) {
            let (w, h) = state.panel_size();
            (w, h + body_y)
        } else if let Some(job) = mesh.submitted {
            (job.width, job.height)
        } else {
            (rect.w, rect.h)
        };
        mesh.update(SilkJob {
            width,
            height,
            body_y,
            oled,
            palette: *palette,
            phase,
            pulse,
        });
        if mesh.pending && (mesh.pixels.is_none() || !state.live.media.playing) {
            self.silk_needs_frame.set(true);
        }
        if mesh.pixels.is_none()
            || (state.expanded && state.expand_progress < 0.70)
            || (!state.expanded && mesh.fade_started.is_none())
        {
            return Ok(());
        }
        let start = *mesh.fade_started.get_or_insert_with(Instant::now);
        let fade = smooth(0.0, 0.45, start.elapsed().as_secs_f32());
        if fade < 1.0 {
            self.silk_needs_frame.set(true);
        }
        let opacity = view_alpha * fade;
        if opacity <= 0.005 {
            return Ok(());
        }
        self.present_mesh_bitmap(
            &self.silk_bitmaps[index],
            rect,
            SILK_WIDTH as u32,
            SILK_HEIGHT as u32,
            mesh.pixels.as_ref().unwrap(),
            opacity,
        )
    }

    /// CPU-only Silk computation; the original color field and Gaussian blur are preserved.
    fn compute_silk_mesh(job: SilkJob, scratch: &mut Vec<f32>) -> Vec<u8> {
        const W: usize = SILK_WIDTH;
        const H: usize = SILK_HEIGHT;
        const PLANE: usize = W * H * 4;
        let SilkJob {
            width,
            height,
            body_y,
            oled,
            palette,
            phase,
            pulse,
        } = job;
        let rect = RectF::new(0.0, 0.0, width, height);
        let top_floor = if oled { body_y + 12.0 } else { body_y };
        let avail_h = (rect.h - top_floor).max(60.0);
        let aspect = (rect.w / rect.h.max(1.0)).clamp(0.8, 3.0);

        // Counter-rotating flow axes for organic Apple Music–style cloud drift.
        // All phase multipliers are integers because `state.liquid_phase` wraps mod TAU.
        let (sa, ca) = phase.sin_cos();
        let (sb, cb) = (-phase + 1.35).sin_cos();
        let warp_amp = 1.0 + pulse * 0.24;

        // Slightly deeper dark tones in OLED Black so lyrics stay crisp.
        let dark_scale = if oled { 0.42 } else { 0.92 };
        let dark_a = D2D1_COLOR_F {
            r: palette.dark_a.r * dark_scale,
            g: palette.dark_a.g * dark_scale,
            b: palette.dark_a.b * dark_scale,
            a: 1.0,
        };
        let dark_b = D2D1_COLOR_F {
            r: palette.dark_b.r * dark_scale,
            g: palette.dark_b.g * dark_scale,
            b: palette.dark_b.b * dark_scale,
            a: 1.0,
        };
        let light_a = palette.light_a;
        let light_b = palette.light_b;
        let mid = palette.mid;

        scratch.resize(PLANE * 2, 0.0);
        let (src, tmp) = scratch.split_at_mut(PLANE);

        // Stage 1: Evaluate continuous domain-warped 5-color silk field.
        let inv_wm1 = 1.0 / (W - 1) as f32;
        let inv_hm1 = 1.0 / (H - 1) as f32;
        let pulse_glow = pulse * 0.14;

        for iy in 0..H {
            let v = iy as f32 * inv_hm1;
            let py = (v - 0.5) * 2.0;
            let y = rect.y + v * rect.h;

            // Spatial alpha envelope preserves OLED pure-black top bezel and Glass nav readability.
            let alpha_env = if oled {
                let u = ((y - top_floor) / (avail_h * 0.46)).clamp(0.0, 1.0);
                let s = u * u * (3.0 - 2.0 * u);
                s * (0.46 + 0.10 * v + pulse * 0.08)
            } else {
                let u = ((y - top_floor) / (avail_h * 0.28)).clamp(0.0, 1.0);
                let s = u * u * (3.0 - 2.0 * u);
                (0.20 + 0.34 * s) + 0.06 * v + pulse * 0.07
            };

            let row_off = iy * W * 4;
            for ix in 0..W {
                let u = ix as f32 * inv_wm1;
                let px = (u - 0.5) * 2.0 * aspect;

                // 2-octave gentle sinusoidal domain warp (continuous silk folds, zero circles).
                let wx = px
                    + warp_amp
                        * (0.28 * (py * 2.3 + phase).sin()
                            + 0.14 * (py * 4.1 - phase * 2.0 + px * 1.6).cos());
                let wy = py
                    + warp_amp
                        * (0.26 * (px * 2.0 - phase).cos()
                            + 0.13 * (px * 3.7 + phase * 2.0 - py * 1.5).sin());

                // Rotating layer A: dark_a <-> light_a
                let da = wx * ca + wy * sa;
                let wa = 0.5 + 0.5 * (da * 1.35 + phase).sin();
                let wa = wa * wa * (3.0 - 2.0 * wa);

                // Counter-rotating layer B: dark_b <-> light_b
                let db = wx * cb + wy * sb;
                let wb = 0.5 + 0.5 * (db * 1.25 - phase + 0.8).cos();
                let wb = wb * wb * (3.0 - 2.0 * wb);

                // Weaving ribbon layer C: mid-tone cloud flowing through the folds
                let wc = 0.5
                    + 0.5
                        * ((wx * 1.05 - wy * 1.15) * 1.10 + phase + 0.4 * (wy * 2.2).sin())
                            .sin();
                let wc = wc * wc * (3.0 - 2.0 * wc);

                // Mix layers smoothly in floating point.
                let r_ab = dark_a.r + (light_a.r - dark_a.r) * wa;
                let g_ab = dark_a.g + (light_a.g - dark_a.g) * wa;
                let b_ab = dark_a.b + (light_a.b - dark_a.b) * wa;

                let r_cd = dark_b.r + (light_b.r - dark_b.r) * wb;
                let g_cd = dark_b.g + (light_b.g - dark_b.g) * wb;
                let b_cd = dark_b.b + (light_b.b - dark_b.b) * wb;

                let mix_ab_cd = (0.5 + 0.5 * ((wx * 0.75 + wy * 0.90) + phase).sin())
                    .clamp(0.0, 1.0);
                let mut r = r_ab + (r_cd - r_ab) * mix_ab_cd;
                let mut g = g_ab + (g_cd - g_ab) * mix_ab_cd;
                let mut b = b_ab + (b_cd - b_ab) * mix_ab_cd;

                let mid_mix = wc * 0.38;
                r = r + (mid.r - r) * mid_mix;
                g = g + (mid.g - g) * mid_mix;
                b = b + (mid.b - b) * mid_mix;

                // Beat-reactive luminous swell following the brighter cloud ridges.
                let ridge = (wa * 0.5 + wb * 0.5) * pulse_glow;
                let lift = 1.0 + ridge;
                r = (r * lift).min(1.0);
                g = (g * lift).min(1.0);
                b = (b * lift).min(1.0);

                // Subtle saturation lift so colors stay rich like Apple Music after heavy blur.
                let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let sat = 1.14 + pulse * 0.08;
                r = (lum + (r - lum) * sat).clamp(0.0, 1.0);
                g = (lum + (g - lum) * sat).clamp(0.0, 1.0);
                b = (lum + (b - lum) * sat).clamp(0.0, 1.0);

                let a = alpha_env.clamp(0.0, 1.0);
                let idx = row_off + ix * 4;
                src[idx] = r * a;
                src[idx + 1] = g * a;
                src[idx + 2] = b * a;
                src[idx + 3] = a;
            }
        }

        // Stage 2: Wide separable Gaussian blur in full f32 precision (radius 5, 2 passes).
        // Weights: symmetric Gaussian sigma ~2.6 normalized to sum to 1.0.
        const KERNEL: [f32; 11] = [
            0.0258, 0.0528, 0.0914, 0.1337, 0.1653, 0.1820, 0.1653, 0.1337, 0.0914, 0.0528, 0.0258,
        ];
        // Horizontal pass: src -> tmp
        for iy in 0..H {
            let row = iy * W * 4;
            for ix in 0..W {
                let mut sr = 0.0_f32;
                let mut sg = 0.0_f32;
                let mut sb = 0.0_f32;
                let mut sa_acc = 0.0_f32;
                for (k, &wk) in KERNEL.iter().enumerate() {
                    let sx = (ix as isize + k as isize - 5).clamp(0, (W - 1) as isize) as usize;
                    let si = row + sx * 4;
                    sr += src[si] * wk;
                    sg += src[si + 1] * wk;
                    sb += src[si + 2] * wk;
                    sa_acc += src[si + 3] * wk;
                }
                let di = row + ix * 4;
                tmp[di] = sr;
                tmp[di + 1] = sg;
                tmp[di + 2] = sb;
                tmp[di + 3] = sa_acc;
            }
        }

        // Vertical pass: tmp -> premultiplied dithered BGRA8 buf
        let mut buf = vec![0; PLANE];
        let step_y = rect.h / (H - 1) as f32;

        for iy in 0..H {
            let y = rect.y + iy as f32 * step_y;
            let row = iy * W * 4;
            if oled && y <= top_floor {
                buf[row..row + W * 4].fill(0);
                continue;
            }
            let fy = iy as f32;
            for ix in 0..W {
                let mut sr = 0.0_f32;
                let mut sg = 0.0_f32;
                let mut sb = 0.0_f32;
                let mut sa_acc = 0.0_f32;
                for (k, &wk) in KERNEL.iter().enumerate() {
                    let sy = (iy as isize + k as isize - 5).clamp(0, (H - 1) as isize) as usize;
                    let si = (sy * W + ix) * 4;
                    sr += tmp[si] * wk;
                    sg += tmp[si + 1] * wk;
                    sb += tmp[si + 2] * wk;
                    sa_acc += tmp[si + 3] * wk;
                }

                let idx = row + ix * 4;
                if sa_acc <= 0.0005 {
                    buf[idx] = 0;
                    buf[idx + 1] = 0;
                    buf[idx + 2] = 0;
                    buf[idx + 3] = 0;
                } else {
                    // Interleaved gradient noise breaks 8-bit contour bands cleanly.
                    let fx = ix as f32;
                    let ign = (52.982_918_f32
                        * (0.067_110_56_f32 * fx + 0.005_837_15_f32 * fy).fract())
                        .fract();
                    let d = (ign - 0.5) * 1.5;
                    let a_u8 = (sa_acc * 255.0 + d).round().clamp(0.0, 255.0) as u8;
                    let a_max = a_u8 as f32;
                    buf[idx] = (sb * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 1] = (sg * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 2] = (sr * 255.0 + d).round().clamp(0.0, a_max) as u8;
                    buf[idx + 3] = a_u8;
                }
            }
        }

        buf
    }

    pub fn draw_sunken_field(&self, rect: RectF, radius: f32, tokens: &ThemeTokens) -> Result<()> {
        self.draw_rounded_card(rect, radius, tokens.surface_sunken, Some(tokens.surface_sunken_rim))
    }

    /// Fills the bottom `ratio` (`0.0..=1.0`) of a rounded pill cleanly clipped to its corners.
    #[allow(dead_code)]
    pub fn fill_vertical_pill_liquid(
        &self,
        rect: RectF,
        radius: f32,
        ratio: f32,
        fill_top: D2D1_COLOR_F,
        fill_bottom: D2D1_COLOR_F,
    ) -> Result<()> {
        let r = ratio.clamp(0.0, 1.0);
        if r <= 0.005 {
            return Ok(());
        }
        let fill_h = (rect.h * r).max(2.0);
        let fill_rect = RectF::new(rect.x, rect.y + rect.h - fill_h, rect.w, fill_h);
        let geom = self.cached_rounded_rect_geometry(rect, radius)?;
        let brush = self.vertical_gradient_brush(
            fill_rect.y,
            rect.y + rect.h,
            fill_top,
            fill_bottom,
        )?;
        self.push_clip(fill_rect);
        unsafe {
            self.rt.FillGeometry(&geom, &brush, None);
        }
        self.pop_clip();
        Ok(())
    }

    /// Approximate linearized luminance helper for accent-aware highlight scaling.
    #[inline]
    fn accent_luminance(c: D2D1_COLOR_F) -> f32 {
        let lin = |v: f32| {
            let x = v.clamp(0.0, 1.0);
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    #[inline]
    fn shade_color(c: D2D1_COLOR_F, mul: f32, a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: (c.r * mul).clamp(0.0, 1.0),
            g: (c.g * mul).clamp(0.0, 1.0),
            b: (c.b * mul).clamp(0.0, 1.0),
            a: a.clamp(0.0, 1.0),
        }
    }

    /// Renders a vertical liquid pill fill with spring-driven meniscus wave,
    /// luminance-aware backlit depth gradient, subtle motion shimmer, and OLED Black tuning.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_vertical_pill_liquid_fluid(
        &self,
        rect: RectF,
        radius: f32,
        ratio: f32,
        wave: f32,
        tilt: f32,
        speed: f32,
        shimmer_phase: f32,
        oled_t: f32,
        accent: D2D1_COLOR_F,
        boost: f32,
    ) -> Result<()> {
        let r = ratio.clamp(0.0, 1.0);
        if r <= 0.004 {
            return Ok(());
        }

        let glass = (1.0 - oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let lum = Self::accent_luminance(accent);
        // Keep bright accents expressive while still protecting dark-ink readability.
        let bright_damp = (1.0 - (lum - 0.32).max(0.0) * 0.80).clamp(0.48, 1.0);
        let dark_lift = (0.28 - lum).max(0.0) * 0.55;

        let base_y = rect.y + rect.h - (rect.h * r).max(2.0);
        // Smoothly taper wave amplitude to 0 at 0% and 100% so caps never look broken.
        let env = (r * std::f32::consts::PI).sin().max(0.0).powf(0.55);
        let crest = (wave * 7.2 * env).clamp(-8.0, 8.0);
        let slope = (tilt * 4.2 * env).clamp(-4.8, 4.8);

        let x0 = rect.x - 1.0;
        let x1 = rect.x + rect.w + 1.0;
        let bottom_y = rect.y + rect.h + 2.0;

        let left_y = base_y + slope;
        let right_y = base_y - slope;
        // Control points bend the center toward `base_y - crest` (positive wave = crest up).
        let c1x = rect.x + rect.w * 0.33;
        let c2x = rect.x + rect.w * 0.67;
        let c1y = base_y - crest * 1.35 + slope * 0.35;
        let c2y = base_y - crest * 1.35 - slope * 0.35;

        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let top_lift = ((0.24 + boost * 0.08) * bright_damp + dark_lift) * (0.58 + 0.42 * glass);
        let fill_top_alpha = if glass > 0.001 {
            0.96 - glass * 0.16 + boost * 0.04 * glass
        } else {
            0.98
        };
        let fill_bot_alpha = if glass > 0.001 {
            0.98 - glass * 0.06
        } else {
            0.99
        };
        let mut fill_top = lerp_color(accent, white, top_lift);
        fill_top.a = fill_top_alpha.clamp(0.0, 1.0);
        let fill_mid = Self::shade_color(
            accent,
            0.88 + glass * 0.06,
            (fill_top_alpha + fill_bot_alpha) * 0.5,
        );
        let fill_bot = Self::shade_color(accent, 0.56 + (1.0 - glass) * 0.04, fill_bot_alpha);

        // Clip cleanly to the rounded pill silhouette using a geometry mask layer.
        let pill_geom = self.cached_rounded_rect_geometry(rect, radius)?;
        let mut layer_params = D2D1_LAYER_PARAMETERS {
            contentBounds: to_d2d_rect(rect),
            geometricMask: std::mem::ManuallyDrop::new(Some(pill_geom.into())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: windows::Foundation::Numerics::Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: 0.0,
            },
            opacity: 1.0,
            ..Default::default()
        };

        unsafe {
            self.rt.PushLayer(&layer_params, None);
        }
        let result = (|| -> Result<()> {
            let fill_geom = unsafe { self.d2d_factory.CreatePathGeometry()? };
            let sink = unsafe { fill_geom.Open()? };
            unsafe {
                sink.BeginFigure(D2D_POINT_2F { x: x0, y: left_y }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: c1x, y: c1y },
                    point2: D2D_POINT_2F { x: c2x, y: c2y },
                    point3: D2D_POINT_2F { x: x1, y: right_y },
                });
                sink.AddLine(D2D_POINT_2F { x: x1, y: bottom_y });
                sink.AddLine(D2D_POINT_2F { x: x0, y: bottom_y });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
            }

            // Build a transient 3-stop gradient brush directly so animated waves never churn the cache.
            let grad_top = (base_y - 6.0).min(left_y).min(right_y);
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: fill_top,
                },
                D2D1_GRADIENT_STOP {
                    position: 0.42,
                    color: fill_mid,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: fill_bot,
                },
            ];
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F {
                    x: rect.x + rect.w * 0.5,
                    y: grad_top,
                },
                endPoint: D2D_POINT_2F {
                    x: rect.x + rect.w * 0.5,
                    y: rect.y + rect.h,
                },
            };
            let brush = unsafe {
                let col = self
                    .rt
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_1_0, D2D1_EXTEND_MODE_CLAMP)?;
                self.rt.CreateLinearGradientBrush(&props, None, &col)?
            };

            unsafe {
                self.rt.FillGeometry(&fill_geom, &brush, None);
            }

            // Subtle frosted grain texture inside the liquid column (Liquid Glass only).
            if glass > 0.04 {
                if let Some(ref fbrush) = self.frost_noise_brush {
                    unsafe {
                        fbrush.SetOpacity(0.18 * glass);
                        self.rt.FillGeometry(&fill_geom, fbrush, None);
                    }
                }
            }

            // Subtle internal vertical glass sheen on the left third (Liquid Glass only).
            if glass > 0.04 {
                let sheen_a = (0.16 + boost * 0.06) * bright_damp * glass;
                let sheen_col = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: sheen_a,
                };
                let sheen_zero = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                };
                let s_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: sheen_zero,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.25,
                        color: sheen_col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.65,
                        color: sheen_zero,
                    },
                ];
                let s_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: rect.x,
                        y: rect.y + rect.h * 0.5,
                    },
                    endPoint: D2D_POINT_2F {
                        x: rect.x + rect.w,
                        y: rect.y + rect.h * 0.5,
                    },
                };
                if let Ok(s_brush) = unsafe {
                    self.rt
                        .CreateGradientStopCollection(
                            &s_stops,
                            D2D1_GAMMA_1_0,
                            D2D1_EXTEND_MODE_CLAMP,
                        )
                        .and_then(|c| self.rt.CreateLinearGradientBrush(&s_props, None, &c))
                } {
                    unsafe {
                        self.rt.FillGeometry(&fill_geom, &s_brush, None);
                    }
                }
            }

            // Motion-tied caustic shimmer band that drifts only while moving.
            let motion = (speed / 2.2).clamp(0.0, 1.0);
            if motion > 0.02 {
                let sh_alpha = (0.05 + 0.10 * glass) * motion * bright_damp;
                let sh_y = base_y + (rect.y + rect.h - base_y) * (0.28 + 0.22 * shimmer_phase.sin());
                let sh_h = (rect.h * 0.24).clamp(16.0, 44.0);
                let zero = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                };
                let peak = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: sh_alpha,
                };
                let sh_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: zero,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.5,
                        color: peak,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: zero,
                    },
                ];
                let sh_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: rect.x + rect.w * 0.5,
                        y: sh_y - sh_h,
                    },
                    endPoint: D2D_POINT_2F {
                        x: rect.x + rect.w * 0.5,
                        y: sh_y + sh_h,
                    },
                };
                if let Ok(sh_brush) = unsafe {
                    self.rt
                        .CreateGradientStopCollection(
                            &sh_stops,
                            D2D1_GAMMA_1_0,
                            D2D1_EXTEND_MODE_CLAMP,
                        )
                        .and_then(|c| self.rt.CreateLinearGradientBrush(&sh_props, None, &c))
                } {
                    unsafe {
                        self.rt.FillGeometry(&fill_geom, &sh_brush, None);
                    }
                }
            }

            // Crisp luminous meniscus hairline tracing the top Bezier curve.
            if r > 0.025 && r < 0.985 {
                let meniscus_geom = unsafe { self.d2d_factory.CreatePathGeometry()? };
                let msink = unsafe { meniscus_geom.Open()? };
                unsafe {
                    msink.BeginFigure(D2D_POINT_2F { x: x0, y: left_y }, D2D1_FIGURE_BEGIN_HOLLOW);
                    msink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: c1x, y: c1y },
                        point2: D2D_POINT_2F { x: c2x, y: c2y },
                        point3: D2D_POINT_2F { x: x1, y: right_y },
                    });
                    msink.EndFigure(D2D1_FIGURE_END_OPEN);
                    msink.Close()?;
                }
                let oled_line = lerp_color(accent, white, 0.44 * bright_damp);
                let glass_line = lerp_color(accent, white, 0.78 * bright_damp);
                let mut m_col = lerp_color(glass_line, oled_line, 1.0 - glass);
                m_col.a = (0.48 + 0.24 * glass + boost * 0.14) * bright_damp;
                let stroke_w = 1.25 + 0.55 * glass + motion * 0.25;
                unsafe {
                    self.cached_solid.SetColor(&m_col);
                    self.rt.DrawGeometry(
                        &meniscus_geom,
                        &self.cached_solid,
                        stroke_w,
                        Some(&self.round_stroke),
                    );
                }
            }

            Ok(())
        })();

        unsafe {
            self.rt.PopLayer();
            std::mem::ManuallyDrop::drop(&mut layer_params.geometricMask);
        }
        result
    }

    /// Draws an active accent button/badge with frosted backlit glass in Liquid Glass mode
    /// and a backlit satin gradient with a subtle accent-tinted top rim in OLED Black mode.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_accent_glass_disc(
        &self,
        rect: RectF,
        radius: f32,
        inactive_top: D2D1_COLOR_F,
        inactive_bot: D2D1_COLOR_F,
        inactive_rim_top: D2D1_COLOR_F,
        inactive_rim_bot: D2D1_COLOR_F,
        accent: D2D1_COLOR_F,
        t_on: f32,
        hover: f32,
        oled_t: f32,
    ) -> Result<()> {
        let on = t_on.clamp(0.0, 1.0);
        let glass = (1.0 - oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let lum = Self::accent_luminance(accent);
        let bright_damp = (1.0 - (lum - 0.32).max(0.0) * 0.80).clamp(0.48, 1.0);
        let dark_lift = (0.28 - lum).max(0.0) * 0.50;

        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let top_mix = ((0.24 + hover * 0.12) * bright_damp + dark_lift) * (0.55 + 0.45 * glass);
        let mut active_top = lerp_color(accent, white, top_mix);
        active_top.a = (0.98 - glass * 0.12).clamp(0.0, 1.0);
        let active_bot = Self::shade_color(
            accent,
            0.54 + (1.0 - glass) * 0.04 + hover * 0.06,
            (0.99 - glass * 0.06).clamp(0.0, 1.0),
        );

        let fill_top = lerp_color(inactive_top, active_top, on);
        let fill_bot = lerp_color(inactive_bot, active_bot, on);

        // Liquid Glass gets a crisp top-lit white rim; OLED Black gets a quiet accent-tinted top rim.
        let glass_rim_top = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: (0.44 + hover * 0.16) * bright_damp,
        };
        let oled_rim_top = lerp_color(accent, white, 0.42 * bright_damp);
        let mut active_rim_top = lerp_color(oled_rim_top, glass_rim_top, glass);
        active_rim_top.a = (0.36 * (1.0 - glass) + (0.44 + hover * 0.16) * glass) * bright_damp;

        let active_rim_bot = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.08 * glass * bright_damp,
        };
        let rim_top = lerp_color(inactive_rim_top, active_rim_top, on);
        let rim_bot = lerp_color(inactive_rim_bot, active_rim_bot, on);

        self.draw_glass_card(rect, radius, fill_top, fill_bot, rim_top, rim_bot)?;

        // Subtle frosted grain + upper-left lens sheen inside active glass discs (below icons/text).
        if on > 0.02 && glass > 0.04 {
            let geom = self.cached_rounded_rect_geometry(rect, radius)?;
            if let Some(ref fbrush) = self.frost_noise_brush {
                unsafe {
                    fbrush.SetOpacity(0.18 * on * glass);
                    self.rt.FillGeometry(&geom, fbrush, None);
                }
            }
            let sheen_inner = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: (0.16 + hover * 0.06) * on * glass * bright_damp,
            };
            let sheen_outer = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.0,
            };
            let cx = rect.x + rect.w * 0.36;
            let cy = rect.y + rect.h * 0.24;
            let rx = rect.w * 0.62;
            let ry = rect.h * 0.52;
            if let Ok(rad) = self.radial_gradient_brush(cx, cy, rx, ry, sheen_inner, sheen_outer) {
                unsafe {
                    self.rt.FillGeometry(&geom, &rad, None);
                }
            }
        }
        Ok(())
    }

    /// Draws an interactive glass card with smooth hover & click-press micro-animation.
    pub fn draw_interactive_card(
        &self,
        state: &AppState,
        rect: RectF,
        radius: f32,
        active: bool,
        action: HitAction,
        tokens: &ThemeTokens,
    ) -> Result<()> {
        let h = state.hover_t(action);
        let p = state.press_t(action);
        let inset = p * 1.1;
        let r = RectF::new(
            rect.x + inset,
            rect.y + inset,
            (rect.w - inset * 2.0).max(2.0),
            (rect.h - inset * 2.0).max(2.0),
        );
        let (ft, fb, rt, rb) = if active {
            (
                lerp_color(tokens.accent_soft_top, tokens.accent_stroke, h * 0.28),
                tokens.accent_soft_bottom,
                lerp_color(tokens.accent_stroke, tokens.accent, h * 0.35),
                tokens.card_rim_bottom,
            )
        } else {
            (
                lerp_color(tokens.card_top, tokens.card_hover_top, h),
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, h),
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, h * 0.32),
                tokens.card_rim_bottom,
            )
        };
        self.draw_glass_card(r, (radius - inset * 0.5).max(2.0), ft, fb, rt, rb)
    }

    pub fn draw_selection_pill(&self, rect: RectF, tokens: &ThemeTokens) -> Result<()> {
        self.draw_selection_pill_with_indicator(rect, tokens, SelectionIndicator::Bottom)
    }

    fn draw_selection_pill_with_indicator(
        &self,
        rect: RectF,
        tokens: &ThemeTokens,
        indicator: SelectionIndicator,
    ) -> Result<()> {
        let glass = (1.0 - tokens.oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let oled = 1.0 - glass;
        let lum = Self::accent_luminance(tokens.accent);
        let bright_damp = (1.0 - (lum - 0.32).max(0.0) * 0.78).clamp(0.50, 1.0);
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };

        // Liquid Glass: translucent smoked pill + top-lit rim + whisper frost grain.
        // OLED Black: crisp elevated matte pill with a subtle accent-tinted inner hairline.
        let oled_top = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.095,
        };
        let oled_bot = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.045,
        };
        let mut oled_rim_top = lerp_color(tokens.accent, white, 0.35 * bright_damp);
        oled_rim_top.a = 0.24 * bright_damp;
        let oled_rim_bot = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.04,
        };

        let fill_top = lerp_color(tokens.nav_pill_active_top, oled_top, oled);
        let fill_bot = lerp_color(tokens.nav_pill_active_bottom, oled_bot, oled);
        let rim_top = lerp_color(tokens.card_rim_top, oled_rim_top, oled);
        let rim_bot = lerp_color(tokens.card_rim_bottom, oled_rim_bot, oled);

        self.draw_glass_card(rect, 8.0, fill_top, fill_bot, rim_top, rim_bot)?;

        if glass > 0.04 {
            if let Some(ref fbrush) = self.frost_noise_brush {
                if let Ok(geom) = self.cached_rounded_rect_geometry(rect, 8.0) {
                    unsafe {
                        fbrush.SetOpacity(0.12 * glass);
                        self.rt.FillGeometry(&geom, fbrush, None);
                    }
                }
            }
        }

        let bar = match indicator {
            SelectionIndicator::Bottom => {
                let width = (rect.w * 0.38).clamp(12.0, 22.0);
                RectF::new(
                    rect.x + (rect.w - width) * 0.5,
                    rect.y + rect.h - 2.2,
                    width,
                    1.8,
                )
            }
            SelectionIndicator::Right => {
                let height = (rect.h * 0.38).clamp(12.0, 22.0);
                RectF::new(
                    rect.x + rect.w - 2.2,
                    rect.y + (rect.h - height) * 0.5,
                    1.8,
                    height,
                )
            }
        };

        // Soft glow anchored right on the indicator bar (stronger in Liquid Glass, tighter in OLED).
        let mut g_in = tokens.accent;
        g_in.a = 0.34 * glass + 0.22 * oled;
        let mut g_out = tokens.accent;
        g_out.a = 0.0;
        let (rx, ry) = match indicator {
            SelectionIndicator::Bottom => (bar.w * 0.72, 6.5),
            SelectionIndicator::Right => (6.5, bar.h * 0.72),
        };
        let _ = self.draw_radial_glow(
            bar.x + bar.w * 0.5,
            bar.y + bar.h * 0.5,
            rx,
            ry,
            g_in,
            g_out,
        );

        // Luminous gradient bar: lifted highlight in the center, richer accent toward the edges.
        let edge_col = Self::shade_color(tokens.accent, 0.72 + oled * 0.08, 0.92 + oled * 0.06);
        let center_col = lerp_color(
            tokens.accent,
            white,
            (0.30 * glass + 0.22 * oled) * bright_damp,
        );
        match indicator {
            SelectionIndicator::Bottom => {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: edge_col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.5,
                        color: center_col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: edge_col,
                    },
                ];
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: bar.x,
                        y: bar.y + bar.h * 0.5,
                    },
                    endPoint: D2D_POINT_2F {
                        x: bar.x + bar.w,
                        y: bar.y + bar.h * 0.5,
                    },
                };
                if let Ok(brush) = unsafe {
                    self.rt
                        .CreateGradientStopCollection(&stops, D2D1_GAMMA_1_0, D2D1_EXTEND_MODE_CLAMP)
                        .and_then(|c| self.rt.CreateLinearGradientBrush(&props, None, &c))
                } {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(bar),
                        radiusX: 0.9,
                        radiusY: 0.9,
                    };
                    unsafe {
                        self.rt.FillRoundedRectangle(&rr, &brush);
                    }
                    return Ok(());
                }
            }
            SelectionIndicator::Right => {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: edge_col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.5,
                        color: center_col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: edge_col,
                    },
                ];
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: bar.x + bar.w * 0.5,
                        y: bar.y,
                    },
                    endPoint: D2D_POINT_2F {
                        x: bar.x + bar.w * 0.5,
                        y: bar.y + bar.h,
                    },
                };
                if let Ok(brush) = unsafe {
                    self.rt
                        .CreateGradientStopCollection(&stops, D2D1_GAMMA_1_0, D2D1_EXTEND_MODE_CLAMP)
                        .and_then(|c| self.rt.CreateLinearGradientBrush(&props, None, &c))
                } {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(bar),
                        radiusX: 0.9,
                        radiusY: 0.9,
                    };
                    unsafe {
                        self.rt.FillRoundedRectangle(&rr, &brush);
                    }
                    return Ok(());
                }
            }
        }
        self.draw_rounded_card(bar, 0.9, tokens.accent, None)
    }

    /// Draws a glassmorphism card/button with a vertical translucent fill, top-lit rim, and subtle top catchlight.
    pub fn draw_glass_card(
        &self,
        rect: RectF,
        radius: f32,
        fill_top: D2D1_COLOR_F,
        fill_bottom: D2D1_COLOR_F,
        rim_top: D2D1_COLOR_F,
        rim_bottom: D2D1_COLOR_F,
    ) -> Result<()> {
        if fill_top.a <= 0.001
            && fill_bottom.a <= 0.001
            && rim_top.a <= 0.001
            && rim_bottom.a <= 0.001
        {
            return Ok(());
        }
        unsafe {
            if fill_top.a > 0.001 || fill_bottom.a > 0.001 {
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(rect),
                    radiusX: radius,
                    radiusY: radius,
                };
                let fill =
                    self.vertical_gradient_brush(rect.y, rect.y + rect.h, fill_top, fill_bottom)?;
                self.rt.FillRoundedRectangle(&rr, &fill);
            }

            if rim_top.a > 0.001 || rim_bottom.a > 0.001 {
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

                // Subtle horizontal catchlight along the top bevel
                if rim_top.a > 0.01 && rect.w > radius * 2.0 + 12.0 && rect.h > 14.0 {
                    let hl_left = D2D1_COLOR_F {
                        r: rim_top.r,
                        g: rim_top.g,
                        b: rim_top.b,
                        a: 0.0,
                    };
                    let mut hl_mid = rim_top;
                    hl_mid.a *= 0.85;
                    let x0 = rect.x + radius * 0.75;
                    let x1 = rect.x + rect.w - radius * 0.75;
                    if let Ok(hl_brush) = self.horizontal_fade_brush(x0, x1, hl_left, hl_mid) {
                        self.rt.DrawLine(
                            D2D_POINT_2F {
                                x: x0,
                                y: rect.y + 1.0,
                            },
                            D2D_POINT_2F {
                                x: x1,
                                y: rect.y + 1.0,
                            },
                            &hl_brush,
                            0.75,
                            None,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub fn horizontal_fade_brush(
        &self,
        x0: f32,
        x1: f32,
        edge: D2D1_COLOR_F,
        center: D2D1_COLOR_F,
    ) -> Result<ID2D1LinearGradientBrush> {
        let key = color3_key(edge, center, edge);
        let mut cache = self.cached_lin3_brushes.borrow_mut();
        if let Some(brush) = cache.get(&key) {
            unsafe {
                brush.SetStartPoint(D2D_POINT_2F { x: x0, y: 0.0 });
                brush.SetEndPoint(D2D_POINT_2F { x: x1, y: 0.0 });
            }
            return Ok(brush.clone());
        }
        if cache.len() >= 96 {
            cache.clear();
        }
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: edge,
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: center,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: edge,
                },
            ];
            let collection = self.rt.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_1_0,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: x0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: x1, y: 0.0 },
            };
            let brush = self.rt.CreateLinearGradientBrush(&props, None, &collection)?;
            cache.insert(key, brush.clone());
            Ok(brush)
        }
    }

    pub fn sync_album_art(&mut self, media: &MediaState) {
        if !media.active {
            if self.cached_art_bmp.is_some()
                || self.cached_art_brush.is_some()
                || self.cached_art_avg.is_some()
                || self.cached_art_palette.is_some()
            {
                self.cached_art_bmp = None;
                self.cached_art_brush = None;
                self.cached_art_glow = None;
                self.cached_art_palette = None;
                self.cached_art_avg = None;
                self.cached_art_key.clear();
                self.cached_art_rev = 0;
            }
            return;
        }
        if media.art_key == self.cached_art_key && media.art_rev == self.cached_art_rev {
            return;
        }
        self.cached_art_key = media.art_key.clone();
        self.cached_art_rev = media.art_rev;
        self.cached_art_glow = media.art.as_deref().and_then(extract_ambient_color);
        self.cached_art_palette = media.art.as_deref().and_then(extract_liquid_palette);
        self.cached_art_avg = media.art.as_deref().and_then(extract_average_accent);
        self.cached_art_bmp = media.art.as_deref().and_then(|thumb| unsafe {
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
        self.cached_art_brush = self.cached_art_bmp.as_ref().and_then(|bmp| unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            self.rt.CreateBitmapBrush(bmp, Some(&props), None).ok()
        });
    }

    /// Draws cached album art inside a rounded rectangle. Returns false if no art is available.
    pub fn draw_album_art(&self, rect: RectF, radius: f32) -> Result<bool> {
        if let Some((bitmap, brush)) = &self.previous_art {
            let opacity = if self.cached_art_bmp.is_some() { 1.0 } else { 1.0 - self.art_opacity };
            self.paint_cover(bitmap, brush, rect, radius, opacity);
        }
        if let (Some(bmp), Some(brush)) = (&self.cached_art_bmp, &self.cached_art_brush) {
            self.paint_cover(bmp, brush, rect, radius, self.art_opacity);
            return Ok(true);
        }
        Ok(self.previous_art.is_some())
    }

    fn paint_cover(&self, bmp: &ID2D1Bitmap, brush: &ID2D1BitmapBrush, rect: RectF, radius: f32, opacity: f32) {
        unsafe {
            brush.SetOpacity(opacity);
            let sz = bmp.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return;
            }
            let scale = (rect.w / sz.width).max(rect.h / sz.height);
            let draw_w = sz.width * scale;
            let draw_h = sz.height * scale;
            let mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: rect.x + (rect.w - draw_w) * 0.5,
                M32: rect.y + (rect.h - draw_h) * 0.5,
            };
            brush.SetTransform(&mtx);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rr, brush);
        }
    }

    /// Draws a cached `DecodedThumb` (e.g. clipboard image) inside `rect`, creating its D2D bitmap & brush once.
    /// Uses LRU eviction at 96 entries so visible thumbnails aren't wiped in a single burst.
    fn cached_thumb_bitmap(
        &self,
        key: u64,
        thumb: &DecodedThumb,
    ) -> Option<(ID2D1Bitmap, ID2D1BitmapBrush)> {
        let tick = self.cached_clip_tick.get().wrapping_add(1);
        self.cached_clip_tick.set(tick);
        let mut map = self.cached_clip_bmps.borrow_mut();
        if let Some((existing_bmp, existing_brush, last_used)) = map.get_mut(&key) {
            *last_used = tick;
            return Some((existing_bmp.clone(), existing_brush.clone()));
        }
        if map.len() >= 96 {
            if let Some(&lru_key) = map
                .iter()
                .min_by_key(|(_, (_, _, last_used))| *last_used)
                .map(|(k, _)| k)
            {
                map.remove(&lru_key);
            }
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let created = self
                .rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: thumb.width,
                        height: thumb.height,
                    },
                    Some(thumb.bgra.as_ptr().cast()),
                    thumb.width * 4,
                    &props,
                )
                .ok()?;
            let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let created_brush = self
                .rt
                .CreateBitmapBrush(&created, Some(&brush_props), None)
                .ok()?;
            map.insert(key, (created.clone(), created_brush.clone(), tick));
            Some((created, created_brush))
        }
    }

    pub fn draw_decoded_thumb(
        &self,
        key: u64,
        thumb: &DecodedThumb,
        rect: RectF,
        radius: f32,
    ) -> Result<bool> {
        let Some((bmp, brush)) = self.cached_thumb_bitmap(key, thumb) else {
            return Ok(false);
        };

        unsafe {
            let sz = bmp.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return Ok(false);
            }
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

    /// Renders a decoded thumbnail aspect-preserving (contain) centered inside `rect`.
    pub fn draw_decoded_thumb_fit(
        &self,
        key: u64,
        thumb: &DecodedThumb,
        rect: RectF,
        radius: f32,
    ) -> Result<bool> {
        let Some((bmp, brush)) = self.cached_thumb_bitmap(key, thumb) else {
            return Ok(false);
        };

        unsafe {
            let sz = bmp.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
                return Ok(false);
            }
            let scale = (rect.w / sz.width).min(rect.h / sz.height);
            let draw_w = (sz.width * scale).max(1.0);
            let draw_h = (sz.height * scale).max(1.0);
            let draw_x = rect.x + (rect.w - draw_w) * 0.5;
            let draw_y = rect.y + (rect.h - draw_h) * 0.5;

            let mtx = windows::Foundation::Numerics::Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: draw_x,
                M32: draw_y,
            };
            brush.SetTransform(&mtx);
            let r = radius.min(draw_w * 0.25).min(draw_h * 0.25);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(RectF::new(draw_x, draw_y, draw_w, draw_h)),
                radiusX: r,
                radiusY: r,
            };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
        Ok(true)
    }

    /// Builds a symmetric rounded trapezoid geometry centered vertically on `center_y`.
    /// `left_h` and `right_h` taper symmetrically toward the vanishing point so cards
    /// appear to bend back in 3D without slanting downward.
    pub fn build_rounded_quad_geometry(
        &self,
        x_left: f32,
        x_right: f32,
        center_y: f32,
        left_h: f32,
        right_h: f32,
        radius: f32,
    ) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
        let w = (x_right - x_left).max(1.0);
        let r = radius.min(w * 0.4).min(left_h.min(right_h) * 0.4).max(0.0);
        let lt = center_y - left_h * 0.5;
        let lb = center_y + left_h * 0.5;
        let rt_y = center_y - right_h * 0.5;
        let rb_y = center_y + right_h * 0.5;

        let slope_top = (rt_y - lt) / w;
        let slope_bot = (rb_y - lb) / w;

        let geom = unsafe { self.d2d_factory.CreatePathGeometry()? };
        let sink = unsafe { geom.Open()? };
        unsafe {
            // Clockwise starting after top-left rounded corner
            let p_tl_end = D2D_POINT_2F {
                x: x_left + r,
                y: lt + slope_top * r,
            };
            let p_tr_start = D2D_POINT_2F {
                x: x_right - r,
                y: rt_y - slope_top * r,
            };
            let p_tr_ctrl = D2D_POINT_2F { x: x_right, y: rt_y };
            let p_tr_end = D2D_POINT_2F {
                x: x_right,
                y: rt_y + r,
            };
            let p_br_start = D2D_POINT_2F {
                x: x_right,
                y: rb_y - r,
            };
            let p_br_ctrl = D2D_POINT_2F { x: x_right, y: rb_y };
            let p_br_end = D2D_POINT_2F {
                x: x_right - r,
                y: rb_y - slope_bot * r,
            };
            let p_bl_start = D2D_POINT_2F {
                x: x_left + r,
                y: lb + slope_bot * r,
            };
            let p_bl_ctrl = D2D_POINT_2F { x: x_left, y: lb };
            let p_bl_end = D2D_POINT_2F {
                x: x_left,
                y: lb - r,
            };
            let p_tl_start = D2D_POINT_2F {
                x: x_left,
                y: lt + r,
            };
            let p_tl_ctrl = D2D_POINT_2F { x: x_left, y: lt };

            let k = 0.552_284_8_f32;
            let q = |a: D2D_POINT_2F, c: D2D_POINT_2F, b: D2D_POINT_2F| D2D1_BEZIER_SEGMENT {
                point1: D2D_POINT_2F {
                    x: a.x + (c.x - a.x) * k,
                    y: a.y + (c.y - a.y) * k,
                },
                point2: D2D_POINT_2F {
                    x: b.x + (c.x - b.x) * k,
                    y: b.y + (c.y - b.y) * k,
                },
                point3: b,
            };

            sink.BeginFigure(p_tl_end, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p_tr_start);
            sink.AddBezier(&q(p_tr_start, p_tr_ctrl, p_tr_end));
            sink.AddLine(p_br_start);
            sink.AddBezier(&q(p_br_start, p_br_ctrl, p_br_end));
            sink.AddLine(p_bl_start);
            sink.AddBezier(&q(p_bl_start, p_bl_ctrl, p_bl_end));
            sink.AddLine(p_tl_start);
            sink.AddBezier(&q(p_tl_start, p_tl_ctrl, p_tl_end));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
        }
        Ok(geom)
    }

    /// Renders a decoded thumbnail with aspect-preserving center-crop (`cover`)
    /// inside a symmetric perspective trapezoid (`left_h` to `right_h`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_decoded_thumb_cover_perspective(
        &self,
        key: u64,
        thumb: &DecodedThumb,
        x_left: f32,
        x_right: f32,
        center_y: f32,
        left_h: f32,
        right_h: f32,
        target_aspect: f32,
        radius: f32,
        dim_alpha: f32,
    ) -> Result<bool> {
        let Some((bmp, _brush)) = self.cached_thumb_bitmap(key, thumb) else {
            return Ok(false);
        };
        let w = x_right - x_left;
        let max_h = left_h.max(right_h);
        if w <= 1.0 || max_h <= 1.0 {
            return Ok(false);
        }
        let sz = unsafe { bmp.GetSize() };
        if sz.width <= 0.0 || sz.height <= 0.0 {
            return Ok(false);
        }

        // Aspect-fill (cover) crop against the un-bent card thumbnail ratio
        // so wallpapers never squeeze horizontally or vertically.
        let src_aspect = sz.width / sz.height;
        let tgt_aspect = target_aspect.max(0.2);
        let (sx, sy, sw, sh) = if src_aspect > tgt_aspect {
            let crop_w = sz.height * tgt_aspect;
            ((sz.width - crop_w) * 0.5, 0.0, crop_w, sz.height)
        } else {
            let crop_h = sz.width / tgt_aspect;
            (0.0, (sz.height - crop_h) * 0.5, sz.width, crop_h)
        };

        let geom = self.build_rounded_quad_geometry(
            x_left, x_right, center_y, left_h, right_h, radius,
        )?;
        let mask: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
            windows::core::Interface::cast(&geom)?;
        let bounds = D2D_RECT_F {
            left: x_left - 1.0,
            top: center_y - max_h * 0.5 - 1.0,
            right: x_right + 1.0,
            bottom: center_y + max_h * 0.5 + 1.0,
        };
        let layer_params = D2D1_LAYER_PARAMETERS {
            contentBounds: bounds,
            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
        };

        unsafe {
            let layer = self.rt.CreateLayer(None)?;
            self.rt.PushLayer(&layer_params, &layer);
            let taper = (left_h - right_h).abs();
            if taper < 0.75 {
                let dst = D2D_RECT_F {
                    left: x_left,
                    top: center_y - max_h * 0.5,
                    right: x_right,
                    bottom: center_y + max_h * 0.5,
                };
                let src = D2D_RECT_F {
                    left: sx,
                    top: sy,
                    right: sx + sw,
                    bottom: sy + sh,
                };
                self.rt.DrawBitmap(
                    &bmp,
                    Some(&dst),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    Some(&src),
                );
            } else {
                // Perspective-sliced strips: genuine 3D taper with zero seams or shear
                let slices = 16_usize;
                for i in 0..slices {
                    let u0 = i as f32 / slices as f32;
                    let u1 = (i + 1) as f32 / slices as f32;
                    let um = (u0 + u1) * 0.5;
                    let h = left_h + (right_h - left_h) * um;
                    let pad = 0.4_f32;
                    let dst = D2D_RECT_F {
                        left: x_left + w * u0 - if i > 0 { pad } else { 0.0 },
                        top: center_y - h * 0.5,
                        right: x_left + w * u1 + if i + 1 < slices { pad } else { 0.0 },
                        bottom: center_y + h * 0.5,
                    };
                    let src = D2D_RECT_F {
                        left: sx + sw * u0,
                        top: sy,
                        right: sx + sw * u1,
                        bottom: sy + sh,
                    };
                    self.rt.DrawBitmap(
                        &bmp,
                        Some(&dst),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        Some(&src),
                    );
                }
            }
            if dim_alpha > 0.01 {
                if let Ok(veil) = self.solid_brush(D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: dim_alpha,
                }) {
                    self.rt.FillGeometry(&geom, &veil, None);
                }
            }
            self.rt.PopLayer();
            std::mem::ManuallyDrop::into_inner(layer_params.geometricMask);
            std::mem::ManuallyDrop::into_inner(layer_params.opacityBrush);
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

    /// Runs `draw` inside an axis-aligned clip, always popping the clip even on error.
    pub fn with_clip(&self, rect: RectF, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        self.push_clip(rect);
        let res = draw();
        self.pop_clip();
        res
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
        let key = color2_key(top, bottom);
        let mut cache = self.cached_lin2_brushes.borrow_mut();
        if let Some(brush) = cache.get(&key) {
            unsafe {
                brush.SetStartPoint(D2D_POINT_2F { x: 0.0, y: y0 });
                brush.SetEndPoint(D2D_POINT_2F { x: 0.0, y: y1 });
            }
            return Ok(brush.clone());
        }
        if cache.len() >= 128 {
            cache.clear();
        }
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
            let brush = self.rt.CreateLinearGradientBrush(&props, None, &collection)?;
            cache.insert(key, brush.clone());
            Ok(brush)
        }
    }

    fn radial_gradient_brush(
        &self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        inner: D2D1_COLOR_F,
        outer: D2D1_COLOR_F,
    ) -> Result<ID2D1RadialGradientBrush> {
        let rx = rx.max(1.0);
        let ry = ry.max(1.0);
        let same_rgb_fade = outer.a == 0.0
            && (inner.r - outer.r).abs() < 1e-6
            && (inner.g - outer.g).abs() < 1e-6
            && (inner.b - outer.b).abs() < 1e-6;
        let (stop_inner, stop_outer, opacity) = if same_rgb_fade {
            (
                D2D1_COLOR_F { a: 1.0, ..inner },
                outer,
                inner.a.clamp(0.0, 1.0),
            )
        } else {
            (inner, outer, 1.0)
        };
        let key = color2_key(stop_inner, stop_outer);
        let mut cache = self.cached_rad2_brushes.borrow_mut();
        if let Some(brush) = cache.get(&key) {
            unsafe {
                brush.SetCenter(D2D_POINT_2F { x: cx, y: cy });
                brush.SetRadiusX(rx);
                brush.SetRadiusY(ry);
                brush.SetOpacity(opacity);
            }
            return Ok(brush.clone());
        }
        if cache.len() >= 64 {
            cache.clear();
        }
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: stop_inner,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: stop_outer,
                },
            ];
            let collection = self.rt.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_1_0,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: cx, y: cy },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: rx,
                radiusY: ry,
            };
            let brush = self.rt.CreateRadialGradientBrush(&props, None, &collection)?;
            brush.SetOpacity(opacity);
            cache.insert(key, brush.clone());
            Ok(brush)
        }
    }

    fn cached_rounded_rect_geometry(
        &self,
        rect: RectF,
        radius: f32,
    ) -> Result<ID2D1RoundedRectangleGeometry> {
        let key = [
            rect.x.to_bits(),
            rect.y.to_bits(),
            rect.w.to_bits(),
            rect.h.to_bits(),
            radius.to_bits(),
        ];
        let mut cache = self.cached_rr_geoms.borrow_mut();
        if let Some(geom) = cache.get(&key) {
            return Ok(geom.clone());
        }
        if cache.len() >= 48 {
            cache.clear();
        }
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect),
            radiusX: radius,
            radiusY: radius,
        };
        let geom = unsafe { self.d2d_factory.CreateRoundedRectangleGeometry(&rr)? };
        cache.insert(key, geom.clone());
        Ok(geom)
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

    pub fn measure_text_width(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let mut wide = self.utf16_scratch.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        if wide.is_empty() {
            return 0.0;
        }
        unsafe {
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, format, 1200.0, 40.0)
            else {
                return 0.0;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.width.ceil()
            } else {
                0.0
            }
        }
    }

    // A small window around the visible lines. Font identity includes the
    // compact no-wrap format, which is keyed without width so animating pill
    // resizes reuse the same layout instead of thrashing the cache.
    fn lyric_layout(&self, text: &str, format: &IDWriteTextFormat, width: f32)
        -> Option<std::cell::Ref<'_, LyricLayout>>
    {
        let no_wrap = *format == self.font_label;
        let layout_w = if no_wrap { 1200.0 } else { width.max(4.0) };
        let mut cache = self.lyric_layouts.borrow_mut();
        let index = if let Some(index) = cache.iter().position(|item| {
            item.format == *format
                && item.text == text
                && (no_wrap || item.width == layout_w)
        }) {
            index
        } else {
            let mut wide = self.utf16_scratch.borrow_mut();
            wide.clear();
            wide.extend(text.encode_utf16());
            let spans = find_standalone_love_ranges(text);
            unsafe {
                let layout = self.dwrite_factory.CreateTextLayout(&wide, format, layout_w, 1024.0).ok()?;
                apply_love_font_spans(&layout, &spans, format.GetFontSize());
                for &(start, len) in &spans {
                    let range = DWRITE_TEXT_RANGE { startPosition: start, length: len };
                    let _ = layout.SetDrawingEffect(&self.love_rose_brush, range);
                }
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics).ok()?;
                if cache.len() == 48 { cache.pop_front(); }
                cache.push_back(LyricLayout {
                    text: text.to_owned(),
                    format: format.clone(),
                    width: layout_w,
                    natural_width: metrics.width.ceil(),
                    height: metrics.height.ceil(),
                    layout,
                    spans,
                });
            }
            cache.len() - 1
        };
        drop(cache);
        Some(std::cell::Ref::map(self.lyric_layouts.borrow(), |items| &items[index]))
    }

    pub fn measure_lyric_wrapped_height(&self, text: &str, format: &IDWriteTextFormat, width: f32) -> f32 {
        self.lyric_layout(text, format, width).map_or(0.0, |line| line.height)
    }

    pub fn draw_text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: RectF,
        color: D2D1_COLOR_F,
        align: TextAlign,
    ) -> Result<()> {
        let mut wide = self.utf16_scratch.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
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

    /// Trial beat-reactive music progress bar: standing harmonic wave along the
    /// played segment driven by the live 5-band audio spectrum + bass kick
    /// (zero looping seam, flat pill when quiet or paused), paired with a
    /// vertical pill scrubber handle & beat-pulsing glow.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_seekable_progress_bar(
        &self,
        state: &mut AppState,
        tokens: &ThemeTokens,
        rect: RectF,
        ratio: f32,
        pos: f64,
        max_amp: f32,
        fill_color: D2D1_COLOR_F,
        track_color: D2D1_COLOR_F,
        thumb_color: D2D1_COLOR_F,
        show_thumb: bool,
        hit_pad_y: f32,
        max_glow_ry: f32,
    ) -> Result<()> {
        let can_seek = state.can_seek_media();
        let is_dragging =
            state.active_drag == Some(crate::state::ActiveDrag::MediaSeek) && can_seek;
        if can_seek {
            let hit_rect = RectF::new(
                rect.x,
                rect.y - hit_pad_y,
                rect.w,
                rect.h + hit_pad_y * 2.0,
            );
            state.hit_regions.push(crate::state::HitRegion {
                rect: hit_rect,
                action: HitAction::MediaSeekBar,
            });
            state.media_seek_rect = Some(rect);
        }
        let scrub_t = if is_dragging {
            1.0
        } else if can_seek {
            state.hover_t(HitAction::MediaSeekBar).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cy = rect.y + rect.h * 0.5;
        let dyn_h = rect.h + scrub_t * 1.1;
        let dyn_rect = RectF::new(rect.x, cy - dyn_h * 0.5, rect.w, dyn_h);
        let eff_amp = max_amp * (1.0 - scrub_t * 0.65);
        let thumb_alpha = if show_thumb { 1.0 } else { scrub_t };
        let display_ratio = state.visual_media_seek_ratio(ratio);
        self.draw_wavy_progress_bar_inner(
            dyn_rect,
            display_ratio,
            state.wave_bars,
            state.beat_kick,
            eff_amp,
            fill_color,
            track_color,
            thumb_color,
            thumb_alpha,
            scrub_t,
            max_glow_ry,
            false,
            tokens.oled_t,
        )?;
        if is_dragging {
            let total = pos.max(0.0).floor() as u64;
            let label = format!("{}:{:02}", total / 60, total % 60);
            let pill_w = 40.0;
            let pill_h = 18.0;
            let head_x = (rect.x + rect.w * display_ratio.clamp(0.0, 1.0)).clamp(rect.x, rect.x + rect.w);
            let pill_x = (head_x - pill_w * 0.5)
                .clamp(rect.x, (rect.x + rect.w - pill_w).max(rect.x));
            let pill_y = cy - pill_h - 10.0;
            let bg = D2D1_COLOR_F {
                r: 0.04 + (1.0 - tokens.oled_t) * 0.03,
                g: 0.04 + (1.0 - tokens.oled_t) * 0.04,
                b: 0.05 + (1.0 - tokens.oled_t) * 0.06,
                a: 0.94,
            };
            let mut border = tokens.text_primary;
            border.a = 0.18;
            self.draw_rounded_card(
                RectF::new(pill_x, pill_y, pill_w, pill_h),
                pill_h * 0.5,
                bg,
                Some(border),
            )?;
            self.draw_text(
                &label,
                &self.font_micro,
                RectF::new(pill_x, pill_y, pill_w, pill_h),
                tokens.text_primary,
                TextAlign::Center,
            )?;
        }
        Ok(())
    }

    /// Glass/OLED-tuned seekable progress bar used in Controls and Stacked Lyrics.
    /// Split Lyrics continues to call `draw_seekable_progress_bar` untouched.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_seekable_progress_bar_glass(
        &self,
        state: &mut AppState,
        tokens: &ThemeTokens,
        rect: RectF,
        ratio: f32,
        pos: f64,
        max_amp: f32,
        fill_color: D2D1_COLOR_F,
        track_color: D2D1_COLOR_F,
        thumb_color: D2D1_COLOR_F,
        show_thumb: bool,
        hit_pad_y: f32,
        max_glow_ry: f32,
    ) -> Result<()> {
        let can_seek = state.can_seek_media();
        let is_dragging =
            state.active_drag == Some(crate::state::ActiveDrag::MediaSeek) && can_seek;
        if can_seek {
            let hit_rect = RectF::new(
                rect.x,
                rect.y - hit_pad_y,
                rect.w,
                rect.h + hit_pad_y * 2.0,
            );
            state.hit_regions.push(crate::state::HitRegion {
                rect: hit_rect,
                action: HitAction::MediaSeekBar,
            });
            state.media_seek_rect = Some(rect);
        }
        let scrub_t = if is_dragging {
            1.0
        } else if can_seek {
            state.hover_t(HitAction::MediaSeekBar).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cy = rect.y + rect.h * 0.5;
        let dyn_h = rect.h + scrub_t * 1.1;
        let dyn_rect = RectF::new(rect.x, cy - dyn_h * 0.5, rect.w, dyn_h);
        let eff_amp = max_amp * (1.0 - scrub_t * 0.65);
        let thumb_alpha = if show_thumb { 1.0 } else { scrub_t };
        let display_ratio = state.visual_media_seek_ratio(ratio);
        self.draw_wavy_progress_bar_inner(
            dyn_rect,
            display_ratio,
            state.wave_bars,
            state.beat_kick,
            eff_amp,
            fill_color,
            track_color,
            thumb_color,
            thumb_alpha,
            scrub_t,
            max_glow_ry,
            true,
            tokens.oled_t,
        )?;
        if is_dragging {
            let total = pos.max(0.0).floor() as u64;
            let label = format!("{}:{:02}", total / 60, total % 60);
            let pill_w = 40.0;
            let pill_h = 18.0;
            let head_x = (rect.x + rect.w * display_ratio.clamp(0.0, 1.0)).clamp(rect.x, rect.x + rect.w);
            let pill_x = (head_x - pill_w * 0.5)
                .clamp(rect.x, (rect.x + rect.w - pill_w).max(rect.x));
            let pill_y = cy - pill_h - 10.0;
            let bg = D2D1_COLOR_F {
                r: 0.04 + (1.0 - tokens.oled_t) * 0.03,
                g: 0.04 + (1.0 - tokens.oled_t) * 0.04,
                b: 0.05 + (1.0 - tokens.oled_t) * 0.06,
                a: 0.94,
            };
            let mut border = tokens.text_primary;
            border.a = 0.18;
            self.draw_rounded_card(
                RectF::new(pill_x, pill_y, pill_w, pill_h),
                pill_h * 0.5,
                bg,
                Some(border),
            )?;
            self.draw_text(
                &label,
                &self.font_micro,
                RectF::new(pill_x, pill_y, pill_w, pill_h),
                tokens.text_primary,
                TextAlign::Center,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_wavy_progress_bar_inner(
        &self,
        rect: RectF,
        ratio: f32,
        bands: [f32; 5],
        beat_kick: f32,
        max_amp: f32,
        fill_color: D2D1_COLOR_F,
        track_color: D2D1_COLOR_F,
        thumb_color: D2D1_COLOR_F,
        thumb_alpha: f32,
        scrub_t: f32,
        max_glow_ry: f32,
        styled_glass: bool,
        oled_t: f32,
    ) -> Result<()> {
        let cy = rect.y + rect.h * 0.5;
        let track_h = rect.h.max(2.5);
        let r = track_h * 0.5;
        let clamped = ratio.clamp(0.0, 1.0);
        let ta = thumb_alpha.clamp(0.0, 1.0);
        let thumb_w = 3.5 + scrub_t * 2.2;
        let base_thumb_h = (track_h * 3.4).clamp(10.0, 13.0) + scrub_t * 1.5;
        let thumb_h = base_thumb_h * (0.70 + 0.30 * ta);
        let head_x = (rect.x + rect.w * clamped).clamp(rect.x, rect.x + rect.w);

        // Inactive portion (or full track when ratio == 0): recessed pill ahead of the scrubber.
        let unplayed_x = if ta > 0.005 && clamped > 0.0 {
            (head_x + 4.0 * ta).min(rect.x + rect.w)
        } else {
            head_x
        };
        let unplayed_w = (rect.x + rect.w - unplayed_x).max(0.0);
        if unplayed_w > 1.0 {
            self.draw_rounded_card(
                RectF::new(unplayed_x, cy - r, unplayed_w, track_h),
                r,
                track_color,
                None,
            )?;
        }

        // Subtract the quiet floor so silence/pauses settle cleanly to a flat pill.
        let norm_band = |v: f32| ((v - 0.13) / 0.87).clamp(0.0, 1.0);
        let peak_band = bands
            .iter()
            .copied()
            .map(norm_band)
            .fold(0.0f32, f32::max);
        let kick = beat_kick.clamp(0.0, 1.0);
        let peak_amp = max_amp.max(0.0) * (peak_band * 0.88 + kick * 0.58).clamp(0.0, 1.12);

        // Active portion: standing wave anchored to rect.x that beats directly to the music.
        let wave_end = if ta > 0.005 {
            (head_x - 3.5 * ta).max(rect.x)
        } else {
            head_x
        };
        let active_w = (wave_end - rect.x).max(0.0);
        if active_w > 1.0 {
            let glass = (1.0 - oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let lum = Self::accent_luminance(fill_color);
            let bright_damp = (1.0 - (lum - 0.32).max(0.0) * 0.78).clamp(0.50, 1.0);
            let white = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            };
            let fill_brush_start = Self::shade_color(fill_color, 0.74 + (1.0 - glass) * 0.04, fill_color.a);
            let fill_brush_end = lerp_color(fill_color, white, (0.24 * glass + 0.14 * (1.0 - glass)) * bright_damp);

            if active_w <= 12.0 || peak_amp <= 0.14 {
                let seg = RectF::new(rect.x, cy - r, active_w.max(track_h), track_h);
                if styled_glass {
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: fill_brush_start,
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: fill_brush_end,
                        },
                    ];
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: seg.x, y: cy },
                        endPoint: D2D_POINT_2F {
                            x: seg.x + seg.w,
                            y: cy,
                        },
                    };
                    if let Ok(brush) = unsafe {
                        self.rt
                            .CreateGradientStopCollection(
                                &stops,
                                D2D1_GAMMA_1_0,
                                D2D1_EXTEND_MODE_CLAMP,
                            )
                            .and_then(|c| self.rt.CreateLinearGradientBrush(&props, None, &c))
                    } {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(seg),
                            radiusX: r,
                            radiusY: r,
                        };
                        unsafe {
                            self.rt.FillRoundedRectangle(&rr, &brush);
                        }
                    } else {
                        self.draw_rounded_card(seg, r, fill_color, None)?;
                    }
                } else {
                    self.draw_rounded_card(seg, r, fill_color, None)?;
                }
            } else {
                unsafe {
                    let geom = self.d2d_factory.CreatePathGeometry()?;
                    let sink = geom.Open()?;
                    let step = 2.5f32;
                    let count = ((active_w / step).ceil() as usize).clamp(6, 160);
                    let freq = 0.28f32;
                    let taper_len = 8.0f32.min(active_w * 0.25);
                    for i in 0..=count {
                        let u = i as f32 / count as f32;
                        let dx = u * active_w;
                        let taper_l = (dx / taper_len).clamp(0.0, 1.0);
                        let taper_r = ((active_w - dx) / taper_len).clamp(0.0, 1.0);
                        let env = taper_l.min(taper_r);
                        let env = env * env * (3.0 - 2.0 * env);

                        // Smoothly interpolate 5 frequency bands across the played segment
                        // (bass -> mid -> treble) plus a cohesive bass-kick lift.
                        let pos_f = u * 4.0;
                        let idx = (pos_f.floor() as usize).min(3);
                        let frac = pos_f - idx as f32;
                        let frac = frac * frac * (3.0 - 2.0 * frac);
                        let band_e =
                            norm_band(bands[idx]) + (norm_band(bands[idx + 1]) - norm_band(bands[idx])) * frac;
                        let kick_w = kick * (1.0 - 0.35 * u);
                        let local_amp = max_amp * (band_e * 0.88 + kick_w * 0.58).clamp(0.0, 1.12);

                        let y = cy + (dx * freq).sin() * local_amp * env;
                        let pt = D2D_POINT_2F { x: rect.x + dx, y };
                        if i == 0 {
                            sink.BeginFigure(pt, D2D1_FIGURE_BEGIN_HOLLOW);
                        } else {
                            sink.AddLine(pt);
                        }
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    if styled_glass {
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: fill_brush_start,
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: fill_brush_end,
                            },
                        ];
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: rect.x, y: cy },
                            endPoint: D2D_POINT_2F {
                                x: wave_end,
                                y: cy,
                            },
                        };
                        if let Ok(brush) = self
                            .rt
                            .CreateGradientStopCollection(
                                &stops,
                                D2D1_GAMMA_1_0,
                                D2D1_EXTEND_MODE_CLAMP,
                            )
                            .and_then(|c| self.rt.CreateLinearGradientBrush(&props, None, &c))
                        {
                            self.rt.DrawGeometry(
                                &geom,
                                &brush,
                                track_h,
                                Some(&self.round_stroke),
                            );
                        } else {
                            let brush = self.solid_brush(fill_color)?;
                            self.rt.DrawGeometry(
                                &geom,
                                &brush,
                                track_h,
                                Some(&self.round_stroke),
                            );
                        }
                    } else {
                        let brush = self.solid_brush(fill_color)?;
                        self.rt
                            .DrawGeometry(&geom, &brush, track_h, Some(&self.round_stroke));
                    }
                }
            }
        }

        // Tactile vertical pill handle + subtle beat-pulsing glow at the leading edge
        if ta > 0.005 && (clamped > 0.0 || scrub_t > 0.005) {
            if peak_amp > 0.14 || scrub_t > 0.005 {
                let mut g_in = fill_color;
                g_in.a *= (0.24 + kick * 0.28).max(scrub_t * 0.38) * ta;
                let mut g_out = fill_color;
                g_out.a = 0.0;
                let gr = (10.0 + kick * 5.0).max(11.0 + scrub_t * 4.0);
                let gr_y = (gr * 0.85).min(max_glow_ry);
                self.draw_radial_glow(head_x, cy, gr, gr_y, g_in, g_out)?;
            }
            let thumb_rect =
                RectF::new(head_x - thumb_w * 0.5, cy - thumb_h * 0.5, thumb_w, thumb_h);
            if styled_glass {
                let glass = (1.0 - oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let mut t_top = lerp_color(
                    thumb_color,
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    0.28 * glass,
                );
                t_top.a *= ta;
                let mut t_bot = Self::shade_color(thumb_color, 0.82, thumb_color.a);
                t_bot.a *= ta;
                let rim_top = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: (0.42 * glass + 0.16 * (1.0 - glass)) * ta,
                };
                let rim_bot = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.08 * glass * ta,
                };
                self.draw_glass_card(thumb_rect, thumb_w * 0.5, t_top, t_bot, rim_top, rim_bot)?;
            } else {
                let mut tc = thumb_color;
                tc.a *= ta;
                self.draw_rounded_card(thumb_rect, thumb_w * 0.5, tc, None)?;
            }
        }
        Ok(())
    }

    /// Draws single-line text input contents with live cursor position and optional selection highlight.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_input_edited(
        &self,
        text: &str,
        placeholder: &str,
        focused: bool,
        caret_visible: bool,
        cursor: usize,
        selection: Option<(usize, usize)>,
        rect: RectF,
        tokens: &ThemeTokens,
    ) -> Result<()> {
        let measure_prefix = |char_idx: usize| -> f32 {
            if char_idx == 0 || text.is_empty() {
                return 0.0;
            }
            let prefix: String = text.chars().take(char_idx).collect();
            let mut wide = self.utf16_scratch.borrow_mut();
            wide.clear();
            wide.extend(prefix.encode_utf16());
            unsafe {
                self.dwrite_factory
                    .CreateTextLayout(&wide, &self.font_small, 1200.0, 40.0)
                    .ok()
                    .and_then(|layout| {
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        layout
                            .GetMetrics(&mut metrics)
                            .ok()
                            .map(|_| metrics.widthIncludingTrailingWhitespace)
                    })
                    .unwrap_or(0.0)
            }
        };

        if focused && !text.is_empty() {
            if let Some((sel_s, sel_e)) = selection {
                if sel_s < sel_e {
                    let x0 = (rect.x + measure_prefix(sel_s)).clamp(rect.x, rect.x + rect.w);
                    let x1 = (rect.x + measure_prefix(sel_e)).clamp(rect.x, rect.x + rect.w);
                    if x1 > x0 + 0.5 {
                        let sh = (rect.h * 0.62).clamp(14.0, 20.0);
                        let sy = rect.y + (rect.h - sh) * 0.5;
                        let mut sel_col = tokens.accent;
                        sel_col.a = 0.34;
                        self.draw_rounded_card(RectF::new(x0, sy, x1 - x0, sh), 3.0, sel_col, None)?;
                    }
                }
            }
        }

        let display = if !text.is_empty() {
            text
        } else {
            placeholder
        };
        let color = if !text.is_empty() {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        self.draw_text(display, &self.font_small, rect, color, TextAlign::LeftCenter)?;
        if focused && caret_visible {
            let advance = measure_prefix(cursor.min(text.chars().count()));
            let cx = (rect.x + advance + 1.0).min(rect.x + rect.w - 2.0);
            let ch = (rect.h * 0.50).clamp(12.0, 16.0);
            let cy = rect.y + (rect.h - ch) * 0.5;
            self.draw_rounded_card(RectF::new(cx, cy, 1.5, ch), 0.75, tokens.text_primary, None)?;
        }
        Ok(())
    }

    fn draw_multiline_input(
        &self,
        text: &[u16],
        rect: RectF,
        color: D2D1_COLOR_F,
        show_caret: bool,
    ) -> Result<()> {
        let mut wide = self.utf16_scratch.borrow_mut();
        wide.clear();
        wide.extend_from_slice(text);
        // Keep a layout position after a trailing newline, including in an empty field.
        wide.push(0x200B);
        unsafe {
            let layout = self.dwrite_factory.CreateTextLayout(&wide, &self.font_body, rect.w, 4096.0)?;
            layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let mut caret_x = 0.0;
            let mut caret_y = 0.0;
            let mut caret = Default::default();
            layout.HitTestTextPosition(text.len() as u32, false, &mut caret_x, &mut caret_y, &mut caret)?;
            let scroll = (caret_y + caret.height - rect.h).max(0.0);
            let origin = D2D_POINT_2F { x: rect.x, y: rect.y - scroll };
            let brush = self.solid_brush(color)?;
            self.push_clip(rect);
            self.rt.DrawTextLayout(
                origin,
                &layout,
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if show_caret {
                let top = D2D_POINT_2F { x: origin.x + caret_x, y: origin.y + caret_y + 1.0 };
                let bottom = D2D_POINT_2F { y: top.y + caret.height - 2.0, ..top };
                self.rt.DrawLine(top, bottom, &brush, 1.0, None);
            }
            self.pop_clip();
        }
        Ok(())
    }

    /// Measure a complete feedback message and keep the exact DirectWrite
    /// layout for drawing. Emergency breaks keep even unbroken URLs readable.
    pub(super) fn feedback_text_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<FeedbackTextLayout> {
        let width = width.max(4.0);
        let mut cache = self.feedback_layouts.borrow_mut();
        if let Some(index) = cache.iter().position(|entry|
            entry.text == text && entry.format == *format && entry.width == width
        ) {
            let entry = cache.remove(index).unwrap();
            let measured = entry.measured.clone();
            cache.push_back(entry);
            return Ok(measured);
        }

        let mut wide = self.utf16_scratch.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        unsafe {
            // Allow one line per UTF-16 unit, including explicit newlines.
            let max_height = ((wide.len() + 1) as f32 * format.GetFontSize() * 4.0).max(40.0);
            let layout = self.dwrite_factory.CreateTextLayout(&wide, format, width, max_height)?;
            layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            layout.SetTrimming(&DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_NONE,
                delimiter: 0,
                delimiterCount: 0,
            }, None::<&windows::Win32::Graphics::DirectWrite::IDWriteInlineObject>)?;

            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let height = metrics.height.ceil().max(format.GetFontSize().ceil()) + 1.0;
            layout.SetMaxHeight(height)?;
            let measured = FeedbackTextLayout { layout, height };
            // At most 30 stored reports, plus the active reply and its footer.
            if cache.len() >= 64 {
                cache.pop_front();
            }
            cache.push_back(CachedFeedbackTextLayout {
                text: text.to_owned(),
                format: format.clone(),
                width,
                measured: measured.clone(),
            });
            Ok(measured)
        }
    }

    pub(super) fn draw_feedback_layout(
        &self,
        layout: &FeedbackTextLayout,
        x: f32,
        y: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        let brush = self.solid_brush(color)?;
        unsafe {
            self.rt.DrawTextLayout(
                D2D_POINT_2F { x, y },
                &layout.layout,
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }

    /// Draws wrapped multi-line text inside `rect` with clean character-level ellipsis trimming.
    pub fn draw_text_wrapped(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: RectF,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        if text.is_empty() || rect.w <= 4.0 || rect.h <= 4.0 {
            return Ok(());
        }
        let mut wide = self.utf16_scratch.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        unsafe {
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(&wide, format, rect.w, rect.h)
            else {
                return Ok(());
            };
            let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            if let Ok(trim_sign) = self.dwrite_factory.CreateEllipsisTrimmingSign(&layout) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = layout.SetTrimming(&trimming, &trim_sign);
            }
            let brush = self.solid_brush(color)?;
            self.rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: rect.x,
                    y: rect.y,
                },
                &layout,
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }

    /// Renders a lyric line with a subtle Easter egg: standalone "love" words are styled
    /// in Segoe Script with a warm rose tint and soft halo glow so they stay distinct over warm backgrounds.
    pub fn draw_lyric_text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: RectF,
        color: D2D1_COLOR_F,
        align: TextAlign,
        love_glow_boost: f32,
    ) -> Result<()> {
        let Some(line) = self.lyric_layout(text, format, rect.w) else {
            return self.draw_text(text, format, rect, color, align);
        };
        let layout = &line.layout;
        unsafe {
            let alignment = match align {
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::RightCenter => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            };
            let paragraph = match align {
                TextAlign::LeftTop => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                _ => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            };
            let max_w = rect.w.max(4.0);
            let max_h = rect.h.max(1.0);
            if layout.GetMaxWidth() != max_w { layout.SetMaxWidth(max_w)?; }
            if layout.GetMaxHeight() != max_h { layout.SetMaxHeight(max_h)?; }
            if layout.GetTextAlignment() != alignment { layout.SetTextAlignment(alignment)?; }
            if layout.GetParagraphAlignment() != paragraph { layout.SetParagraphAlignment(paragraph)?; }

            let boost = love_glow_boost.clamp(0.0, 1.0);
            let warm_rose = D2D1_COLOR_F {
                r: 1.0,
                g: 0.73,
                b: 0.84,
                a: color.a,
            };
            let rose_fg = lerp_color(color, warm_rose, 0.65 + 0.35 * boost);
            self.love_rose_brush.SetColor(&rose_fg);

            let glow_a = (color.a * (0.20 + 0.80 * boost)).clamp(0.0, 1.0);
            for &(start, len) in &line.spans {
                if glow_a > 0.02 {
                    let mut hit_buf = [DWRITE_HIT_TEST_METRICS::default(); 4];
                    let mut actual = 0u32;
                    let _ = layout.HitTestTextRange(
                        start,
                        len,
                        rect.x,
                        rect.y,
                        Some(&mut hit_buf),
                        &mut actual,
                    );
                    let count = (actual as usize).min(hit_buf.len());
                    for m in &hit_buf[..count] {
                        if m.width <= 1.0 || m.height <= 1.0 {
                            continue;
                        }
                        let cx = m.left + m.width * 0.5;
                        let cy = m.top + m.height * 0.62;
                        let rx = (m.width * 0.55).max(10.0);
                        let ry = (m.height * 0.32).max(5.0);
                        self.draw_radial_glow(
                            cx,
                            cy,
                            rx,
                            ry,
                            D2D1_COLOR_F {
                                r: 1.0,
                                g: 0.76,
                                b: 0.87,
                                a: 0.12 * glow_a,
                            },
                            D2D1_COLOR_F {
                                r: 1.0,
                                g: 0.74,
                                b: 0.85,
                                a: 0.0,
                            },
                        )?;
                    }
                }
            }

            let base_brush = self.solid_brush(color)?;
            self.rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: rect.x,
                    y: rect.y,
                },
                layout,
                &base_brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }
}

unsafe fn apply_love_font_spans(
    layout: &IDWriteTextLayout,
    love_ranges: &[(u32, u32)],
    base_size: f32,
) {
    for &(start, len) in love_ranges {
        let range = DWRITE_TEXT_RANGE {
            startPosition: start,
            length: len,
        };
        let _ = layout.SetFontFamilyName(w!("Segoe Script"), range);
        let _ = layout.SetFontSize(base_size * 1.02, range);
        let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_REGULAR, range);
    }
}

/// Finds UTF-16 `(start, len)` spans for exact whole-word "love" matches (case-insensitive),
/// excluding compound words like "lovesick", "lovely", "beloved", or possessives like "love's".
fn find_standalone_love_ranges(text: &str) -> Vec<(u32, u32)> {
    if text.len() < 4 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut u16_pos = 0u32;
    let mut word_start_byte: Option<usize> = None;
    let mut word_start_u16 = 0u32;

    for (byte_idx, ch) in text.char_indices() {
        let ch_u16 = ch.len_utf16() as u32;
        if is_word(ch) {
            if word_start_byte.is_none() {
                word_start_byte = Some(byte_idx);
                word_start_u16 = u16_pos;
            }
        } else if let Some(start_b) = word_start_byte.take() {
            if text[start_b..byte_idx].eq_ignore_ascii_case("love") {
                let tail = &text[byte_idx..];
                let is_possessive = tail.starts_with("'s")
                    || tail.starts_with("'S")
                    || tail.starts_with("’s")
                    || tail.starts_with("’S");
                if !is_possessive {
                    ranges.push((word_start_u16, u16_pos - word_start_u16));
                }
            }
        }
        u16_pos += ch_u16;
    }
    if let Some(start_b) = word_start_byte {
        if text[start_b..].eq_ignore_ascii_case("love") {
            ranges.push((word_start_u16, u16_pos - word_start_u16));
        }
    }
    ranges
}

#[inline]
fn color2_key(a: D2D1_COLOR_F, b: D2D1_COLOR_F) -> [u32; 8] {
    [
        a.r.to_bits(),
        a.g.to_bits(),
        a.b.to_bits(),
        a.a.to_bits(),
        b.r.to_bits(),
        b.g.to_bits(),
        b.b.to_bits(),
        b.a.to_bits(),
    ]
}

#[inline]
fn color3_key(a: D2D1_COLOR_F, b: D2D1_COLOR_F, c: D2D1_COLOR_F) -> [u32; 12] {
    [
        a.r.to_bits(),
        a.g.to_bits(),
        a.b.to_bits(),
        a.a.to_bits(),
        b.r.to_bits(),
        b.g.to_bits(),
        b.b.to_bits(),
        b.a.to_bits(),
        c.r.to_bits(),
        c.g.to_bits(),
        c.b.to_bits(),
        c.a.to_bits(),
    ]
}

#[derive(Debug, Clone, Copy)]
pub enum TextAlign {
    LeftCenter,
    Center,
    RightCenter,
    LeftTop,
}

enum SelectionIndicator {
    Bottom,
    Right,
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
        if let Ok(trim_sign) = factory.CreateEllipsisTrimmingSign(&fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, &trim_sign);
        }
    }
    Ok(fmt)
}

unsafe fn create_frost_grain_bitmap(rt: &ID2D1RenderTarget) -> Option<ID2D1Bitmap> {
    const SIZE: u32 = 64;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    let mut seed: u32 = 0x51F7_A3C1;
    for chunk in pixels.chunks_exact_mut(4) {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = ((seed >> 24) & 0xFF) as u8;
        // Balanced delicate frosted micro-grain (subtle light & dark speckles, alpha 0..=26/255).
        if n > 148 {
            let alpha = ((n - 148) / 4).min(24);
            chunk[0] = alpha; // B (premultiplied white)
            chunk[1] = alpha; // G
            chunk[2] = alpha; // R
            chunk[3] = alpha; // A
        } else if n < 88 {
            let alpha = ((88 - n) / 4).min(18);
            chunk[0] = 0; // B (premultiplied black)
            chunk[1] = 0; // G
            chunk[2] = 0; // R
            chunk[3] = alpha; // A
        }
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    rt.CreateBitmap(
        D2D_SIZE_U {
            width: SIZE,
            height: SIZE,
        },
        Some(pixels.as_ptr() as *const _),
        SIZE * 4,
        &props,
    )
    .ok()
}

unsafe fn create_glass_grain_bitmap(rt: &ID2D1RenderTarget) -> Option<ID2D1Bitmap> {
    const SIZE: u32 = 64;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    let mut seed: u32 = 0x9E37_79B9;
    for chunk in pixels.chunks_exact_mut(4) {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = ((seed >> 24) & 0xFF) as u8;
        // Ultra-subtle monochrome white speckle (alpha 0..=6 out of 255)
        let alpha = if n > 140 { ((n - 140) / 22).min(5) } else { 0 };
        chunk[0] = alpha; // B (premultiplied)
        chunk[1] = alpha; // G
        chunk[2] = alpha; // R
        chunk[3] = alpha; // A
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    rt.CreateBitmap(
        D2D_SIZE_U {
            width: SIZE,
            height: SIZE,
        },
        Some(pixels.as_ptr().cast()),
        SIZE * 4,
        &props,
    )
    .ok()
}

fn extract_ambient_color(thumb: &DecodedThumb) -> Option<D2D1_COLOR_F> {
    if thumb.bgra.len() < 4 {
        return None;
    }
    let total_px = thumb.bgra.len() / 4;
    let step = (total_px / 96).max(1);
    let mut best_score = 0.0f32;
    let mut best = None;

    for i in (0..total_px).step_by(step) {
        let off = i * 4;
        let a = thumb.bgra[off + 3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.02 { (max - min) / max } else { 0.0 };
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if lum < 0.08 || lum > 0.90 {
            continue;
        }
        let score = sat * sat * (0.4 + lum * 0.6);
        if score > best_score {
            best_score = score;
            // Lift dark saturated colors slightly so they glow warmly on obsidian glass
            let boost = if max < 0.65 { 0.72 / max.max(0.15) } else { 1.0 };
            best = Some(D2D1_COLOR_F {
                r: (r * boost).clamp(0.0, 1.0),
                g: (g * boost).clamp(0.0, 1.0),
                b: (b * boost).clamp(0.0, 1.0),
                a: 1.0,
            });
        }
    }
    best
}

pub fn extract_average_accent(thumb: &DecodedThumb) -> Option<RgbColor> {
    if thumb.bgra.len() < 4 {
        return None;
    }
    let total_px = thumb.bgra.len() / 4;
    let step = (total_px / 256).max(1);
    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut count = 0u32;

    for i in (0..total_px).step_by(step) {
        let off = i * 4;
        let a = thumb.bgra[off + 3] as f32 / 255.0;
        if a < 0.4 {
            continue;
        }
        let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);
        sum_r += r;
        sum_g += g;
        sum_b += b;
        count += 1;
    }
    if count == 0 {
        return None;
    }

    let mut r = sum_r / count as f32;
    let mut g = sum_g / count as f32;
    let mut b = sum_b / count as f32;

    // Keep very dark average album covers legible on dark liquid glass while preserving hue
    let max = r.max(g).max(b);
    if max < 0.45 {
        if max > 0.03 {
            let scale = 0.62 / max;
            r = (r * scale).clamp(0.0, 1.0);
            g = (g * scale).clamp(0.0, 1.0);
            b = (b * scale).clamp(0.0, 1.0);
        } else {
            r = 0.52;
            g = 0.56;
            b = 0.64;
        }
    }

    Some(RgbColor::new(
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    ))
}

/// Multi-shade liquid palette extracted from album art (bright highlights, midtone, and deep dark pools).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArtLiquidPalette {
    pub light_a: D2D1_COLOR_F,
    pub light_b: D2D1_COLOR_F,
    pub mid: D2D1_COLOR_F,
    pub dark_a: D2D1_COLOR_F,
    pub dark_b: D2D1_COLOR_F,
}

pub fn palette_from_seed(seed: D2D1_COLOR_F) -> ArtLiquidPalette {
    let (h, s, _) = rgb_to_hsv(seed.r, seed.g, seed.b);
    if s < 0.12 {
        return ArtLiquidPalette {
            light_a: hsv_to_color(h, 0.08, 0.76),
            light_b: hsv_to_color(h, 0.06, 0.58),
            mid: hsv_to_color(h, 0.08, 0.38),
            dark_a: hsv_to_color(h, 0.10, 0.12),
            dark_b: hsv_to_color(h, 0.08, 0.18),
        };
    }
    ArtLiquidPalette {
        light_a: hsv_to_color(h, (s * 0.78).clamp(0.32, 0.85), 0.80),
        light_b: hsv_to_color(wrap_hue(h + 30.0), (s * 0.74).clamp(0.30, 0.82), 0.74),
        mid: hsv_to_color(wrap_hue(h - 26.0), (s * 0.92).clamp(0.38, 0.92), 0.46),
        dark_a: hsv_to_color(wrap_hue(h - 14.0), (s * 1.08).clamp(0.48, 0.95), 0.15),
        dark_b: hsv_to_color(wrap_hue(h + 22.0), (s * 1.02).clamp(0.45, 0.92), 0.21),
    }
}

#[inline]
fn wrap_hue(h: f32) -> f32 {
    let r = h % 360.0;
    if r < 0.0 { r + 360.0 } else { r }
}

#[inline]
fn hue_dist(a: f32, b: f32) -> f32 {
    let d = (a - b).abs();
    d.min(360.0 - d)
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let s = if max > 0.0001 { delta / max } else { 0.0 };
    let h = if delta <= 0.0001 {
        0.0
    } else if (max - r).abs() < 0.0001 {
        60.0 * (((g - b) / delta) % 6.0)
    } else if (max - g).abs() < 0.0001 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (wrap_hue(h), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

fn hsv_to_color(h: f32, s: f32, v: f32) -> D2D1_COLOR_F {
    let h = wrap_hue(h);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    D2D1_COLOR_F {
        r: (r1 + m).clamp(0.0, 1.0),
        g: (g1 + m).clamp(0.0, 1.0),
        b: (b1 + m).clamp(0.0, 1.0),
        a: 1.0,
    }
}

/// Extracts an Apple Music–style multi-shade palette (highlights, midtone, and deep dark shadows)
/// from the thumbnail, synthesizing harmonious shades when the cover is mostly one hue.
fn extract_liquid_palette(thumb: &DecodedThumb) -> Option<ArtLiquidPalette> {
    let w = thumb.width as usize;
    let h = thumb.height as usize;
    if w < 2 || h < 2 || thumb.bgra.len() < w * h * 4 {
        return None;
    }

    #[derive(Clone, Copy, Default)]
    struct HueBin {
        weight: f32,
        wr: f32,
        wg: f32,
        wb: f32,
    }

    let mut bins = [HueBin::default(); 12];
    let mut avg_r = 0.0f32;
    let mut avg_g = 0.0f32;
    let mut avg_b = 0.0f32;
    let mut avg_n = 0u32;

    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);

    for y in (0..h).step_by(step_y) {
        for x in (0..w).step_by(step_x) {
            let off = (y * w + x) * 4;
            let a = thumb.bgra[off + 3] as f32 / 255.0;
            if a < 0.45 {
                continue;
            }
            let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
            let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
            let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);
            avg_r += r;
            avg_g += g;
            avg_b += b;
            avg_n += 1;

            let (hue, sat, val) = rgb_to_hsv(r, g, b);
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if sat < 0.14 || val < 0.06 || lum > 0.94 {
                continue;
            }
            let bi = ((hue / 30.0).floor() as usize).min(11);
            let weight = 0.25 + sat * sat * 1.5;
            bins[bi].weight += weight;
            bins[bi].wr += r * weight;
            bins[bi].wg += g * weight;
            bins[bi].wb += b * weight;
        }
    }

    let mut ranked: Vec<(f32, f32, f32)> = bins
        .iter()
        .filter(|b| b.weight > 0.01)
        .map(|b| {
            let r = b.wr / b.weight;
            let g = b.wg / b.weight;
            let bl = b.wb / b.weight;
            let (hue, sat, _) = rgb_to_hsv(r, g, bl);
            (b.weight, hue, sat)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    if ranked.is_empty() {
        if avg_n == 0 {
            return None;
        }
        let n = avg_n as f32;
        return Some(palette_from_seed(D2D1_COLOR_F {
            r: avg_r / n,
            g: avg_g / n,
            b: avg_b / n,
            a: 1.0,
        }));
    }

    let (w0, h0, s0) = ranked[0];
    let sec = ranked
        .iter()
        .skip(1)
        .find(|&&(w_i, h_i, _)| w_i >= w0 * 0.10 && hue_dist(h_i, h0) >= 38.0)
        .copied();
    let ter = ranked
        .iter()
        .skip(1)
        .find(|&&(w_i, h_i, _)| {
            w_i >= w0 * 0.08
                && hue_dist(h_i, h0) >= 38.0
                && sec.map_or(true, |(_, h1, _)| hue_dist(h_i, h1) >= 38.0)
        })
        .copied();

    let light_a = hsv_to_color(h0, (s0 * 0.78).clamp(0.32, 0.85), 0.80);
    let light_b = match sec {
        Some((_, h1, s1)) => hsv_to_color(h1, (s1 * 0.85).clamp(0.34, 0.88), 0.76),
        None => hsv_to_color(wrap_hue(h0 + 30.0), (s0 * 0.74).clamp(0.30, 0.82), 0.74),
    };
    let mid = match ter {
        Some((_, h2, s2)) => hsv_to_color(h2, (s2 * 0.92).clamp(0.38, 0.92), 0.48),
        None => hsv_to_color(wrap_hue(h0 - 26.0), (s0 * 0.92).clamp(0.38, 0.92), 0.46),
    };
    let dark_a = hsv_to_color(wrap_hue(h0 - 14.0), (s0 * 1.08).clamp(0.48, 0.95), 0.15);
    let dark_b = match sec {
        Some((_, h1, s1)) => hsv_to_color(h1, (s1 * 1.05).clamp(0.45, 0.92), 0.19),
        None => hsv_to_color(wrap_hue(h0 + 22.0), (s0 * 1.02).clamp(0.45, 0.92), 0.21),
    };

    Some(ArtLiquidPalette {
        light_a,
        light_b,
        mid,
        dark_a,
        dark_b,
    })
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
        renderer.rt.DrawEllipse(&ellipse, &brush, 1.5, Some(&renderer.round_stroke));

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
            renderer.rt.DrawLine(p0, p1, &brush, 1.6, Some(&renderer.round_stroke));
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
        renderer.rt.DrawLine(left, mid, &brush, 1.6, Some(&renderer.round_stroke));
        renderer.rt.DrawLine(mid, right, &brush, 1.6, Some(&renderer.round_stroke));
    }
    Ok(())
}

#[inline]
pub fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_liquid_palette, rgb_to_hsv};
    use crate::sys::media::DecodedThumb;

    #[test]
    fn monochrome_purple_thumb_produces_distinct_light_and_dark_shades() {
        let mut bgra = Vec::with_capacity(24 * 24 * 4);
        for _ in 0..(24 * 24) {
            bgra.extend_from_slice(&[210, 60, 145, 255]); // rich purple
        }
        let thumb = DecodedThumb {
            width: 24,
            height: 24,
            bgra,
        };
        let pal = extract_liquid_palette(&thumb).expect("palette");
        let (ha, _, va) = rgb_to_hsv(pal.light_a.r, pal.light_a.g, pal.light_a.b);
        let (hb, _, vb) = rgb_to_hsv(pal.light_b.r, pal.light_b.g, pal.light_b.b);
        let (_, _, vda) = rgb_to_hsv(pal.dark_a.r, pal.dark_a.g, pal.dark_a.b);
        let (_, _, vdb) = rgb_to_hsv(pal.dark_b.r, pal.dark_b.g, pal.dark_b.b);

        assert!(va > 0.70 && vb > 0.65);
        assert!(vda < 0.22 && vdb < 0.25);
        assert!((ha - hb).abs() > 15.0);
    }

    #[test]
    fn bicolor_thumb_preserves_both_distinct_hues() {
        let mut bgra = Vec::with_capacity(24 * 24 * 4);
        for y in 0..24 {
            for _x in 0..24 {
                if y < 14 {
                    bgra.extend_from_slice(&[210, 60, 145, 255]); // purple
                } else {
                    bgra.extend_from_slice(&[220, 200, 40, 255]); // cyan-teal
                }
            }
        }
        let thumb = DecodedThumb {
            width: 24,
            height: 24,
            bgra,
        };
        let pal = extract_liquid_palette(&thumb).expect("palette");
        let (ha, _, _) = rgb_to_hsv(pal.light_a.r, pal.light_a.g, pal.light_a.b);
        let (hb, _, _) = rgb_to_hsv(pal.light_b.r, pal.light_b.g, pal.light_b.b);
        let diff = (ha - hb).abs().min(360.0 - (ha - hb).abs());
        assert!(diff > 50.0, "expected distinct hues, got {ha} and {hb}");
    }

    #[test]
    fn standalone_love_ranges_keep_utf16_offsets_across_multilingual_text() {
        let s = "愛💖 love café lovesick beloved love's LOVE!";
        let wide: Vec<u16> = s.encode_utf16().collect();
        let spans = super::find_standalone_love_ranges(s);
        assert_eq!(spans.len(), 2);
        let first = String::from_utf16(&wide[spans[0].0 as usize..(spans[0].0 + spans[0].1) as usize]).unwrap();
        let second = String::from_utf16(&wide[spans[1].0 as usize..(spans[1].0 + spans[1].1) as usize]).unwrap();
        assert_eq!(first, "love");
        assert_eq!(second, "LOVE");
    }

    #[test]
    fn surface_and_bounds_stay_centered_across_resolutions_dpis_and_postures() {
        use crate::config::{AppearanceMode, Posture};
        use crate::render::GlassRenderer;
        use crate::state::AppState;
        use crate::theme::metrics;
        use windows::Win32::Foundation::RECT;
        let resolutions = [
            (1280, 720),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
        ];
        let scales = [1.0f32, 1.25, 1.5, 1.75, 2.0];
        let postures = [Posture::Notch, Posture::FloatingPill];
        let appearances = [AppearanceMode::LiquidGlass, AppearanceMode::OledBlack];
        let sizes = [
            (metrics::COMPACT_WIDTH, metrics::COMPACT_HEIGHT),
            (640.0 * metrics::COMPACT_MEDIA_HOVER_SCALE, metrics::COMPACT_MEDIA_HEIGHT * metrics::COMPACT_MEDIA_HOVER_SCALE),
            metrics::SPLIT_SIZE,
            metrics::SETTINGS_SIZE,
        ];

        for (mw, mh) in resolutions {
            let monitor = RECT {
                left: 0,
                top: 0,
                right: mw,
                bottom: mh,
            };
            for scale in scales {
                let (surf_w, surf_h) = GlassRenderer::surface_size(scale);
                assert_eq!(surf_w % 2, 0, "surface width must stay even at {scale}");
                for posture in postures {
                    for appearance in appearances {
                        let mut st = AppState::new(crate::config::AppConfig {
                            posture,
                            appearance_mode: appearance,
                            ..Default::default()
                        });
                        for (aw, ah) in sizes {
                            st.anim_w = aw;
                            st.anim_h = ah;
                            for hide in [0.0f32, 0.5, 1.0] {
                                st.hide_progress = hide;
                                let (x, y, w, h) =
                                    GlassRenderer::target_screen_bounds(&st, monitor, scale);
                                assert!(
                                    w <= surf_w as i32 && h <= surf_h as i32,
                                    "shell ({w}x{h}) exceeded surface ({surf_w}x{surf_h}) for ({aw},{ah}) at {scale}x {posture:?}"
                                );
                                let mon_cx = (monitor.left + monitor.right) / 2;
                                assert_eq!(x + w / 2, mon_cx, "horizontal centering mismatch");
                                if hide == 0.0 && posture == Posture::FloatingPill {
                                    assert_eq!(
                                        y,
                                        monitor.top + (metrics::FLOATING_TOP_GAP * scale).round() as i32
                                    );
                                }
                                if hide == 0.0 && posture == Posture::Notch {
                                    assert_eq!(
                                        y,
                                        monitor.top - (metrics::NOTCH_TOP_BLEED * scale).round() as i32
                                    );
                                }
                                if hide == 1.0 {
                                    assert!(y + h <= monitor.top, "fully hidden shell must sit above monitor top");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
