use crate::sys::media::DecodedThumb;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER,
    SPI_SETDESKWALLPAPER,
};
use windows::core::{w, PCWSTR};

const MAX_WALLPAPERS: usize = 60;

#[derive(Debug, Clone)]
pub struct WallpaperItem {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub is_active: bool,
    pub thumb_tried: bool,
    pub thumb: Option<Arc<DecodedThumb>>,
    pub orig_w: u32,
    pub orig_h: u32,
}

pub struct WallpaperCatalog {
    pub items: Vec<WallpaperItem>,
    pub custom_folder: Option<String>,
    hidden_paths: HashSet<String>,
    next_id: u64,
}

impl WallpaperCatalog {
    pub fn new() -> Self {
        let custom_folder = load_custom_folder();
        let hidden_paths = load_hidden_paths();
        Self {
            items: Vec::new(),
            custom_folder,
            hidden_paths,
            next_id: 1,
        }
    }

    pub fn scan(&mut self) {
        let current = read_current_wallpaper();
        let current_lower = current.as_ref().map(|p| p.to_ascii_lowercase());

        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(ref cf) = self.custom_folder {
            dirs.push(PathBuf::from(cf));
        }
        if let Some(ref cur) = current {
            if let Some(parent) = Path::new(cur).parent() {
                dirs.push(parent.to_path_buf());
            }
        }
        if let Some(up) = std::env::var_os("USERPROFILE") {
            let pics = PathBuf::from(&up).join("Pictures");
            dirs.push(pics.join("Wallpapers"));
            dirs.push(pics);
        }
        if let Some(sr) = std::env::var_os("SystemRoot") {
            dirs.push(PathBuf::from(sr).join("Web").join("Wallpaper"));
        }

        let mut found: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        if let Some(ref cur) = current {
            let cur_key = cur.to_ascii_lowercase();
            if Path::new(cur).exists() && !self.hidden_paths.contains(&cur_key) {
                seen.insert(cur_key);
                found.push(cur.clone());
            }
        }

        for dir in dirs {
            if found.len() >= MAX_WALLPAPERS {
                break;
            }
            if dir.exists() {
                walk_images(&dir, 0, &mut found, &mut seen, &self.hidden_paths);
            }
        }

        // Preserve stable IDs and already-decoded thumbnails by path so Direct2D
        // bitmaps keyed by `WP_BITMAP_TAG | id` never serve stale previews across scans.
        let mut prev_cache: HashMap<String, (u64, Option<Arc<DecodedThumb>>, bool, u32, u32)> =
            HashMap::new();
        for item in self.items.drain(..) {
            prev_cache.insert(
                item.path,
                (item.id, item.thumb, item.thumb_tried, item.orig_w, item.orig_h),
            );
        }

        self.items = found
            .into_iter()
            .map(|path| {
                let name = Path::new(&path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Wallpaper")
                    .to_string();
                let is_active = current_lower
                    .as_deref()
                    .map(|c| c == path.to_ascii_lowercase())
                    .unwrap_or(false);
                if let Some((id, thumb, thumb_tried, orig_w, orig_h)) = prev_cache.remove(&path) {
                    WallpaperItem {
                        id,
                        name,
                        path,
                        is_active,
                        thumb_tried,
                        thumb,
                        orig_w,
                        orig_h,
                    }
                } else {
                    let id = self.next_id;
                    self.next_id += 1;
                    WallpaperItem {
                        id,
                        name,
                        path,
                        is_active,
                        thumb_tried: false,
                        thumb: None,
                        orig_w: 0,
                        orig_h: 0,
                    }
                }
            })
            .collect();
    }

    pub fn has_pending_thumbs(&self) -> bool {
        self.items.iter().any(|w| !w.thumb_tried)
    }

    pub fn extract_next_batch(&mut self, batch: usize) -> bool {
        let mut done = 0usize;
        let mut any = false;
        for item in &mut self.items {
            if item.thumb_tried {
                continue;
            }
            item.thumb_tried = true;
            if let Some((thumb, ow, oh)) = decode_wallpaper_thumb(&item.path, 384) {
                item.thumb = Some(Arc::new(thumb));
                item.orig_w = ow;
                item.orig_h = oh;
            }
            any = true;
            done += 1;
            if done >= batch {
                break;
            }
        }
        any
    }

    pub fn set_wallpaper(&mut self, id: u64) -> bool {
        let Some(target_path) = self.items.iter().find(|w| w.id == id).map(|w| w.path.clone())
        else {
            return false;
        };
        let wide: Vec<u16> = target_path.encode_utf16().chain(Some(0)).collect();
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(wide.as_ptr() as *mut _),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
            .is_ok()
        };
        if ok {
            for item in &mut self.items {
                item.is_active = item.id == id;
            }
        }
        ok
    }

    pub fn set_custom_folder(&mut self, folder: String) {
        save_custom_folder(&folder);
        self.custom_folder = Some(folder);
        self.scan();
    }

    pub fn target_add_folder(&self) -> Option<PathBuf> {
        if let Some(ref cf) = self.custom_folder {
            let p = PathBuf::from(cf);
            let _ = fs::create_dir_all(&p);
            return Some(p);
        }
        let up = std::env::var_os("USERPROFILE")?;
        let p = PathBuf::from(up).join("Pictures").join("Wallpapers");
        let _ = fs::create_dir_all(&p);
        Some(p)
    }

    /// Copies supported wallpaper files into the wallpaper folder.
    /// Returns `(added_count, unsupported_count)`.
    pub fn add_paths(&mut self, paths: Vec<String>) -> (usize, usize) {
        let Some(target_dir) = self.target_add_folder() else {
            return (0, paths.len());
        };
        let target_dir_lower = target_dir.to_string_lossy().to_ascii_lowercase();
        let mut added = 0usize;
        let mut unsupported = 0usize;

        for raw in paths {
            let src = PathBuf::from(&raw);
            if !src.is_file() || !is_supported_wallpaper(&raw) {
                unsupported += 1;
                continue;
            }
            // If the file is already inside the target folder, just unhide & keep it.
            let already_in_dir = src
                .parent()
                .map(|p| p.to_string_lossy().to_ascii_lowercase() == target_dir_lower)
                .unwrap_or(false);
            if already_in_dir {
                self.hidden_paths.remove(&raw.to_ascii_lowercase());
                save_hidden_paths(&self.hidden_paths);
                added += 1;
                continue;
            }
            let Some(file_name) = src.file_name() else {
                unsupported += 1;
                continue;
            };
            let mut dst = target_dir.join(file_name);
            if dst.exists() {
                let stem = src
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("wallpaper");
                let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
                let mut n = 2u32;
                while dst.exists() && n < 1000 {
                    dst = target_dir.join(format!("{} ({}).{}", stem, n, ext));
                    n += 1;
                }
            }
            if fs::copy(&src, &dst).is_ok() {
                self.hidden_paths.remove(&dst.to_string_lossy().to_ascii_lowercase());
                save_hidden_paths(&self.hidden_paths);
                added += 1;
            } else {
                unsupported += 1;
            }
        }

        if added > 0 {
            self.scan();
        }
        (added, unsupported)
    }

    /// Removes the selected wallpapers from Kaze's list without deleting files from disk.
    pub fn remove_from_list(&mut self, ids: &[u64]) -> usize {
        let mut removed = 0usize;
        for id in ids {
            if let Some(item) = self.items.iter().find(|w| w.id == *id) {
                if self.hidden_paths.insert(item.path.to_ascii_lowercase()) {
                    removed += 1;
                }
            }
        }
        if removed > 0 {
            save_hidden_paths(&self.hidden_paths);
            self.scan();
        }
        removed
    }
}

pub fn is_supported_wallpaper(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "bmp" | "webp"
            )
        })
        .unwrap_or(false)
}

pub fn pick_wallpaper_files_dialog() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(dlg): Result<IFileOpenDialog, _> =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)
        else {
            return out;
        };
        if let Ok(opts) = dlg.GetOptions() {
            let _ = dlg.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_ALLOWMULTISELECT);
        }
        let _ = dlg.SetTitle(w!("Select Wallpapers (JPG, PNG, BMP, WEBP)"));
        if dlg.Show(None).is_err() {
            return out;
        }
        let Ok(results) = dlg.GetResults() else {
            return out;
        };
        let count = results.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(item) = results.GetItemAt(i) {
                if let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(s) = pwstr.to_string() {
                        out.push(s);
                    }
                    CoTaskMemFree(Some(pwstr.0.cast()));
                }
            }
        }
    }
    out
}

pub fn read_current_wallpaper() -> Option<String> {
    let mut buf = [0u16; 520];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            Default::default(),
        )
        .is_err()
        {
            return None;
        }
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Returns a change-detection key combining path, byte length, and modified timestamp
/// so in-place overwrites (such as Windows' `TranscodedWallpaper`) are detected.
pub fn current_wallpaper_fingerprint(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    if let Ok(meta) = fs::metadata(path) {
        let len = meta.len();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("{}|{}|{}", lower, len, mtime)
    } else {
        lower
    }
}

/// Decodes the given wallpaper image into a `DecodedThumb` (32bpp PBGRA) for accent extraction.
pub fn decode_active_wallpaper_thumb(path: &str) -> Option<DecodedThumb> {
    decode_wallpaper_thumb(path, 192).map(|(thumb, _, _)| thumb)
}

pub fn pick_folder_dialog() -> Option<String> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dlg.SetTitle(w!("Select Wallpaper Folder"));
        if dlg.Show(None).is_err() {
            return None;
        }
        let item = dlg.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let folder = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0.cast()));
        folder
    }
}

fn folder_config_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("wallpaper_folder.txt"))
}

fn load_custom_folder() -> Option<String> {
    let p = folder_config_path()?;
    let raw = fs::read_to_string(p).ok()?;
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn save_custom_folder(folder: &str) {
    let Some(p) = folder_config_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(p, folder);
}

fn hidden_config_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("hidden_wallpapers.txt"))
}

fn load_hidden_paths() -> HashSet<String> {
    let Some(p) = hidden_config_path() else {
        return HashSet::new();
    };
    let Ok(raw) = fs::read_to_string(p) else {
        return HashSet::new();
    };
    raw.lines()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

fn save_hidden_paths(hidden: &HashSet<String>) {
    let Some(p) = hidden_config_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut lines: Vec<&str> = hidden.iter().map(|s| s.as_str()).collect();
    lines.sort_unstable();
    let _ = fs::write(p, lines.join("\n"));
}

fn walk_images(
    dir: &Path,
    depth: u8,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
    hidden: &HashSet<String>,
) {
    if depth > 2 || out.len() >= MAX_WALLPAPERS {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= MAX_WALLPAPERS {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            walk_images(&path, depth + 1, out, seen, hidden);
            continue;
        }
        let is_img = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "bmp" | "webp"
                )
            })
            .unwrap_or(false);
        if !is_img {
            continue;
        }
        let pstr = path.to_string_lossy().to_string();
        let key = pstr.to_ascii_lowercase();
        if !hidden.contains(&key) && seen.insert(key) {
            out.push(pstr);
        }
    }
}

fn decode_wallpaper_thumb(path: &str, max_edge: u32) -> Option<(DecodedThumb, u32, u32)> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut ow = 0u32;
        let mut oh = 0u32;
        frame.GetSize(&mut ow, &mut oh).ok()?;
        if ow == 0 || oh == 0 {
            return None;
        }

        // Preserve natural aspect ratio so thumbnails are never pre-squeezed by WIC.
        let scale = (max_edge as f32 / ow.max(oh) as f32).min(1.0);
        let tw = ((ow as f32 * scale).round() as u32).max(1);
        let th = ((oh as f32 * scale).round() as u32).max(1);

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)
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

        let stride = tw * 4;
        let mut bgra = vec![0u8; (stride * th) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;

        Some((
            DecodedThumb {
                width: tw,
                height: th,
                bgra,
            },
            ow,
            oh,
        ))
    }
}
