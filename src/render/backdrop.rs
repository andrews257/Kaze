use super::shell::ShellOutline;
use std::sync::Mutex;
use windows::core::{implement, w, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::Numerics::Vector2;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
};
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1CreateFactory, ID2D1Factory, ID2D1Geometry,
    D2D1_FACTORY_TYPE_MULTI_THREADED,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGeometrySource2DInterop, IGeometrySource2DInterop_Impl, IGraphicsEffectD2D1Interop,
    IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
    GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SetWindowPos, ShowWindow,
    HTTRANSPARENT, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_SHOWWINDOW, SW_HIDE, WM_NCHITTEST,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::UI::Color;
use windows::UI::Composition::Core::CompositorController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionEffectSourceParameter, CompositionPath,
    CompositionPathGeometry, Compositor, ContainerVisual, SpriteVisual,
};

/// Bridges the exact Direct2D cubic silhouette into a compositor-owned path.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct ShapeSource {
    outline: ShellOutline,
    scale: f32,
    dx: f32,
    dy: f32,
    factory: ID2D1Factory,
}

impl IGeometrySource2D_Impl for ShapeSource_Impl {}

impl IGeometrySource2DInterop_Impl for ShapeSource_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        self.outline
            .geometry_at(&self.factory, self.scale, self.dx, self.dy)?
            .cast()
    }

    fn TryGetGeometryUsingFactory(&self, factory: Option<&ID2D1Factory>) -> Result<ID2D1Geometry> {
        self.outline
            .geometry_at(
                factory.unwrap_or(&self.factory),
                self.scale,
                self.dx,
                self.dy,
            )?
            .cast()
    }
}

/// Native GPU Gaussian blur effect for the host backdrop (zero CPU copyback).
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct BackdropBlur {
    name: Mutex<HSTRING>,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for BackdropBlur_Impl {}

impl IGraphicsEffect_Impl for BackdropBlur_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self
            .name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.lock().unwrap_or_else(|e| e.into_inner()) = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for BackdropBlur_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        let property = match unsafe { name.to_string()? }.as_str() {
            "StandardDeviation" | "BlurAmount" => 0,
            "Optimization" => 1,
            "BorderMode" => 2,
            _ => {
                return Err(windows::core::Error::from(
                    windows::Win32::Foundation::E_INVALIDARG,
                ))
            }
        };
        if index.is_null() || mapping.is_null() {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_POINTER,
            ));
        }
        unsafe {
            *index = property;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let value = match index {
            0 => PropertyValue::CreateSingle(20.0)?,
            1 => PropertyValue::CreateUInt32(1)?,
            2 => PropertyValue::CreateUInt32(1)?,
            _ => {
                return Err(windows::core::Error::from(
                    windows::Win32::Foundation::E_INVALIDARG,
                ))
            }
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(windows::core::Error::from(
                windows::Win32::Foundation::E_INVALIDARG,
            ))
        }
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// GPU-composited host glass clipped by an exact anti-aliased `CompositionPathGeometry`.
struct CompositedGlass {
    _queue: Option<DispatcherQueueController>,
    _compositor: Compositor,
    controller: CompositorController,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    glass: SpriteVisual,
    tint: SpriteVisual,
    tint_brush: CompositionColorBrush,
    path: CompositionPathGeometry,
    factory: ID2D1Factory,
    last_shape: Option<(ShellOutline, u32, u32, u32)>,
    last_size: (i32, i32),
    last_alpha: u8,
    dirty: bool,
}

impl CompositedGlass {
    fn new(hwnd: HWND) -> Result<Self> {
        let queue = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                })?
            })
        };
        let enabled = 1i32;
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&enabled as *const i32).cast(),
                4,
            )?;
        }
        let controller = CompositorController::new()?;
        let compositor = controller.Compositor()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = compositor.CreateContainerVisual()?;
        let glass = compositor.CreateSpriteVisual()?;
        let host = compositor.CreateHostBackdropBrush()?;
        let source = CompositionEffectSourceParameter::Create(&HSTRING::from("Backdrop"))?;
        let effect: IGraphicsEffect = BackdropBlur {
            name: Mutex::new(HSTRING::from("KazeGlassBlur")),
            source: source.cast()?,
        }
        .into();
        let factory = compositor.CreateEffectFactory(&effect)?;
        let brush = factory.CreateBrush()?;
        brush.SetSourceParameter(&HSTRING::from("Backdrop"), &host)?;
        glass.SetBrush(&brush)?;
        let tint = compositor.CreateSpriteVisual()?;
        let tint_brush = compositor.CreateColorBrushWithColor(Color {
            A: 130,
            R: 10,
            G: 12,
            B: 16,
        })?;
        tint.SetBrush(&tint_brush)?;
        let children = root.Children()?;
        children.InsertAtBottom(&glass)?;
        children.InsertAtTop(&tint)?;
        let path = compositor.CreatePathGeometry()?;
        let clip = compositor.CreateGeometricClipWithGeometry(&path)?;
        root.SetClip(&clip)?;
        target.SetRoot(&root)?;
        let factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)? };
        Ok(Self {
            _queue: queue,
            _compositor: compositor,
            controller,
            _target: target,
            root,
            glass,
            tint,
            tint_brush,
            path,
            factory,
            last_shape: None,
            last_size: (0, 0),
            last_alpha: 130,
            dirty: true,
        })
    }

    fn set_frost(&mut self, frost: f32) -> Result<()> {
        let alpha = (96.0 + frost.clamp(0.0, 1.0) * 124.0).round() as u8;
        if self.last_alpha != alpha {
            self.tint_brush.SetColor(Color {
                A: alpha,
                R: 10,
                G: 12,
                B: 16,
            })?;
            self.last_alpha = alpha;
            self.dirty = true;
        }
        Ok(())
    }

    fn sync(
        &mut self,
        outline: ShellOutline,
        scale: f32,
        dx: f32,
        dy: f32,
        width: i32,
        height: i32,
    ) -> Result<()> {
        let shape_key = (outline, scale.to_bits(), dx.to_bits(), dy.to_bits());
        if self.last_shape != Some(shape_key) {
            let source: IGeometrySource2D = ShapeSource {
                outline,
                scale,
                dx,
                dy,
                factory: self.factory.clone(),
            }
            .into();
            let path = CompositionPath::Create(&source)?;
            self.path.SetPath(&path)?;
            self.last_shape = Some(shape_key);
            self.dirty = true;
        }
        if self.last_size != (width, height) {
            let size = Vector2 {
                X: width as f32,
                Y: height as f32,
            };
            self.root.SetSize(size)?;
            self.glass.SetSize(size)?;
            self.tint.SetSize(size)?;
            self.last_size = (width, height);
            self.dirty = true;
        }
        if self.dirty {
            self.controller.Commit()?;
            self.dirty = false;
        }
        Ok(())
    }
}

pub(super) struct GlassBackdrop {
    pub(super) hwnd: HWND,
    pub(super) bounds: Option<(i32, i32, i32, i32)>,
    composition: Option<CompositedGlass>,
    composition_attempted: bool,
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
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOREDIRECTIONBITMAP,
                class,
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                instance,
                None,
            )?;
            let no_border = DWMWA_COLOR_NONE;
            let no_transitions = 1i32;
            let corner = DWMWCP_DONOTROUND.0;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&no_border as *const u32).cast(),
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&no_transitions as *const i32).cast(),
                4,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const i32).cast(),
                4,
            );
            Ok(Self {
                hwnd,
                bounds: None,
                composition: None,
                composition_attempted: false,
            })
        }
    }

    pub(super) fn is_composited(&self) -> bool {
        self.composition.is_some()
    }

    pub(super) fn set_frost(&mut self, frost: f32) {
        if !self.composition_attempted {
            self.composition_attempted = true;
            match CompositedGlass::new(self.hwnd) {
                Ok(glass) => self.composition = Some(glass),
                Err(_error) => {
                    #[cfg(any(test, feature = "motion-preview"))]
                    eprintln!("Host glass unavailable: {_error}");
                }
            }
        }
        if let Some(composition) = self.composition.as_mut() {
            if composition.set_frost(frost).is_err() {
                self.hide();
                self.composition = None;
            }
        }
    }

    pub(super) fn sync(
        &mut self,
        foreground: HWND,
        outline: ShellOutline,
        points: [POINT; 64],
        monitor: RECT,
        scale: f32,
        origin_x: f32,
        origin_y: f32,
    ) -> Result<()> {
        if self.composition.is_none() {
            self.hide();
            return Ok(());
        }
        let x = points
            .iter()
            .map(|p| p.x)
            .min()
            .unwrap_or(0)
            .saturating_sub(1)
            .max(monitor.left);
        let y = points
            .iter()
            .map(|p| p.y)
            .min()
            .unwrap_or(0)
            .saturating_sub(1)
            .max(monitor.top);
        let right = points
            .iter()
            .map(|p| p.x)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .min(monitor.right);
        let bottom = points
            .iter()
            .map(|p| p.y)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .min(monitor.bottom);
        if right <= x || bottom <= y {
            self.hide();
            return Ok(());
        }
        let bounds = (x, y, right - x, bottom - y);
        if let Some(composition) = self.composition.as_mut() {
            if let Err(_error) = composition.sync(
                outline,
                scale,
                origin_x - x as f32,
                origin_y - y as f32,
                bounds.2,
                bounds.3,
            ) {
                #[cfg(any(test, feature = "motion-preview"))]
                eprintln!("Host glass path failed: {_error}");
                self.hide();
                self.composition = None;
                return Ok(());
            }
        }
        unsafe {
            // The window is tightly sized and input-transparent; a binary HRGN
            // would clip away the compositor's anti-aliased edges.
            if self.bounds != Some(bounds) {
                SetWindowPos(
                    self.hwnd,
                    foreground,
                    x,
                    y,
                    bounds.2,
                    bounds.3,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOCOPYBITS,
                )?;
                self.bounds = Some(bounds);
            }
        }
        Ok(())
    }

    pub(super) fn hide(&mut self) {
        if self.bounds.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for GlassBackdrop {
    fn drop(&mut self) {
        // Detach composition visuals before destroying the associated HWND.
        self.composition.take();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
