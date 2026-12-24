use crate::sys::media::DecodedThumb;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, SW_SHOWNORMAL};
use windows::core::{w, PCWSTR};

#[derive(Debug, Clone)]
pub struct AppItem {
    pub id: u64,
    pub name: String,
    pub name_lower: String,
    pub path: String,
    pub icon_tried: bool,
    pub icon: Option<Arc<DecodedThumb>>,
}

pub struct AppsCatalog {
    pub items: Vec<AppItem>,
    next_id: u64,
}

impl AppsCatalog {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }

    pub fn scan_start_menu(&mut self) {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(pd) = std::env::var_os("ProgramData") {
            roots.push(
                PathBuf::from(pd)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs"),
            );
        }
        if let Some(ad) = std::env::var_os("APPDATA") {
            roots.push(
                PathBuf::from(ad)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs"),
            );
        }

        let mut raw_entries: Vec<(String, String)> = Vec::new();
        let mut seen_names: HashSet<String> = HashSet::new();

        for root in roots {
            if root.exists() {
                walk_start_menu(&root, 0, &mut raw_entries, &mut seen_names);
            }
        }

        raw_entries.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));

        // Preserve stable IDs and already-extracted icons by path when rescanning
        // so cached Direct2D icon bitmaps keyed by `APP_BITMAP_TAG | id` never go stale.
        let mut prev_entries: std::collections::HashMap<String, (u64, Option<Arc<DecodedThumb>>, bool)> =
            std::collections::HashMap::new();
        for item in self.items.drain(..) {
            prev_entries.insert(item.path, (item.id, item.icon, item.icon_tried));
        }

        self.items = raw_entries
            .into_iter()
            .map(|(name, path)| {
                let (id, icon, icon_tried) = match prev_entries.remove(&path) {
                    Some((id, ic, tried)) => (id, ic, tried),
                    None => {
                        let id = self.next_id;
                        self.next_id += 1;
                        (id, None, false)
                    }
                };
                AppItem {
                    id,
                    name_lower: name.to_ascii_lowercase(),
                    name,
                    path,
                    icon_tried,
                    icon,
                }
            })
            .collect();
    }

    /// Lazily extracts up to `batch` missing icons. Returns true if any icon changed.
    pub fn extract_next_batch(&mut self, batch: usize) -> bool {
        let mut done = 0usize;
        let mut any = false;
        for item in &mut self.items {
            if item.icon_tried {
                continue;
            }
            item.icon_tried = true;
            item.icon = extract_shell_icon(&item.path, 48).map(Arc::new);
            any = true;
            done += 1;
            if done >= batch {
                break;
            }
        }
        any
    }

    pub fn has_pending_icons(&self) -> bool {
        self.items.iter().any(|a| !a.icon_tried)
    }

    pub fn launch(&self, id: u64) {
        let Some(item) = self.items.iter().find(|a| a.id == id) else {
            return;
        };
        let wide: Vec<u16> = item.path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

fn walk_start_menu(
    dir: &Path,
    depth: u8,
    out: &mut Vec<(String, String)>,
    seen: &mut HashSet<String>,
) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_start_menu(&path, depth + 1, out, seen);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false);
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let name = stem.trim().to_string();
        if name.is_empty() || is_noise_shortcut(&name) {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if seen.insert(key) {
            out.push((name, path.to_string_lossy().to_string()));
        }
    }
}

fn is_noise_shortcut(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("uninstall")
        || lower.contains("readme")
        || lower.contains("release notes")
        || lower.contains("changelog")
        || lower.starts_with("help ")
        || lower == "help"
        || lower.contains("documentation")
        || lower.contains("license")
}

fn extract_shell_icon(path: &str, size: u32) -> Option<DecodedThumb> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || shfi.hIcon.is_invalid() {
            return None;
        }

        let thumb = hicon_to_thumb(shfi.hIcon, size);
        let _ = DestroyIcon(shfi.hIcon);
        thumb
    }
}

unsafe fn hicon_to_thumb(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
    target: u32,
) -> Option<DecodedThumb> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let wic_bmp = factory.CreateBitmapFromHICON(hicon).ok()?;

    let scaler = factory.CreateBitmapScaler().ok()?;
    scaler
        .Initialize(&wic_bmp, target, target, WICBitmapInterpolationModeFant)
        .ok()?;

    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

    let stride = target * 4;
    let mut bgra = vec![0u8; (stride * target) as usize];
    converter
        .CopyPixels(std::ptr::null(), stride, &mut bgra)
        .ok()?;

    Some(DecodedThumb {
        width: target,
        height: target,
        bgra,
    })
}
