use crate::sys::media::DecodedThumb;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::Foundation::GlobalFree;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::core::PCWSTR;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_DIBV5: u32 = 17;
const MAX_UNPINNED: usize = 100;
const MAX_TEXT_CHARS: usize = 128 * 1024;
const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardKind {
    Text,
    Link,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardFilter {
    All,
    Text,
    Links,
    Images,
}

impl ClipboardFilter {
    pub const ALL: [ClipboardFilter; 4] = [
        ClipboardFilter::All,
        ClipboardFilter::Text,
        ClipboardFilter::Links,
        ClipboardFilter::Images,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Links => "Links",
            Self::Images => "Images",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub kind: ClipboardKind,
    pub pinned: bool,
    pub timestamp_unix: u64,
    pub text: String,
    pub preview: String,
    pub image_file: Option<String>,
    pub image_w: u32,
    pub image_h: u32,
    #[serde(default)]
    pub hash: u64,
    #[serde(skip)]
    pub thumb: Option<Arc<DecodedThumb>>,
    #[serde(skip)]
    pub thumb_tried: bool,
}

pub struct ClipboardStore {
    pub entries: Vec<ClipboardEntry>,
    next_id: u64,
    last_seq: u32,
    ignore_seq: Option<u32>,
    dir: Option<PathBuf>,
}

impl ClipboardStore {
    pub fn load() -> Self {
        let dir = clipboard_dir();
        if let Some(ref d) = dir {
            let _ = fs::create_dir_all(d);
        }

        let mut entries: Vec<ClipboardEntry> = dir
            .as_ref()
            .and_then(|d| fs::read_to_string(d.join("history.json")).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        // Populate hashes & sanitize persisted image paths. Thumbnails are decoded
        // lazily when the Clipboard tab is opened so startup stays light.
        for entry in &mut entries {
            if entry.hash == 0 && !entry.text.is_empty() {
                entry.hash = fnv1a_hash(entry.text.as_bytes());
            }
            if let Some(ref fname) = entry.image_file {
                let valid_path = dir
                    .as_deref()
                    .and_then(|d| safe_clipboard_image_path(d, fname));
                if valid_path.is_none() {
                    entry.image_file = None;
                }
            }
        }

        let max_id = entries.iter().map(|e| e.id).max().unwrap_or(0);
        let last_seq = unsafe { GetClipboardSequenceNumber() };

        Self {
            entries,
            next_id: max_id + 1,
            last_seq,
            ignore_seq: None,
            dir,
        }
    }

    pub fn snapshot_entries(&self) -> Vec<ClipboardEntry> {
        self.entries.clone()
    }

    pub fn has_pending_thumbs(&self) -> bool {
        let mut loaded = 0usize;
        for e in &self.entries {
            if e.kind != ClipboardKind::Image || e.image_file.is_none() {
                continue;
            }
            if e.thumb.is_some() {
                loaded += 1;
                if loaded >= 24 {
                    return false;
                }
            } else if !e.thumb_tried {
                return true;
            }
        }
        false
    }

    /// Lazily decodes up to `batch` recent clipboard image thumbnails (capped at 24 total).
    pub fn extract_next_batch(&mut self, batch: usize) -> bool {
        let Some(dir) = self.dir.as_deref() else {
            return false;
        };
        let mut loaded = self
            .entries
            .iter()
            .filter(|e| e.kind == ClipboardKind::Image && e.thumb.is_some())
            .count();
        if loaded >= 24 {
            return false;
        }
        let mut done = 0usize;
        let mut any = false;
        for entry in &mut self.entries {
            if loaded >= 24 || done >= batch {
                break;
            }
            if entry.kind != ClipboardKind::Image || entry.thumb.is_some() || entry.thumb_tried {
                continue;
            }
            let Some(ref fname) = entry.image_file else {
                entry.thumb_tried = true;
                continue;
            };
            entry.thumb_tried = true;
            if let Some(path) = safe_clipboard_image_path(dir, fname) {
                if path.exists() {
                    if let Some(t) = decode_png_thumb(&path, 180) {
                        entry.thumb = Some(Arc::new(t));
                        loaded += 1;
                    }
                }
            }
            any = true;
            done += 1;
        }
        any
    }

    pub fn sync_sequence(&mut self) {
        self.last_seq = unsafe { GetClipboardSequenceNumber() };
    }

    fn save(&self) {
        let Some(ref d) = self.dir else {
            return;
        };
        let _ = fs::create_dir_all(d);
        if let Ok(json) = serde_json::to_string(&self.entries) {
            let _ = fs::write(d.join("history.json"), json);
        }
    }

    pub fn capture_from_system(&mut self) -> bool {
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq == self.last_seq || self.ignore_seq == Some(seq) {
            self.last_seq = seq;
            return false;
        }
        self.last_seq = seq;

        // Retry briefly if another app momentarily holds the clipboard open
        let mut opened = false;
        for _ in 0..4 {
            if unsafe { OpenClipboard(None).is_ok() } {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        if !opened {
            return false;
        }

        let captured = unsafe {
            let res = if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
                read_unicode_text_from_open_clipboard().map(|text| self.make_text_entry(text))
            } else if IsClipboardFormatAvailable(CF_DIBV5).is_ok() {
                read_dib_from_open_clipboard(CF_DIBV5)
                    .and_then(|dib| self.make_image_entry(&dib))
            } else if IsClipboardFormatAvailable(CF_DIB).is_ok() {
                read_dib_from_open_clipboard(CF_DIB)
                    .and_then(|dib| self.make_image_entry(&dib))
            } else {
                None
            };
            let _ = CloseClipboard();
            res
        };

        let Some(entry) = captured else {
            return false;
        };

        // Deduplicate by kind + hash (or exact text)
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.kind == entry.kind && e.hash == entry.hash && e.text == entry.text)
        {
            let mut existing = self.entries.remove(pos);
            existing.timestamp_unix = entry.timestamp_unix;
            if existing.thumb.is_none() {
                existing.thumb = entry.thumb;
            }
            // Delete newly written duplicate image file if one was created
            if let (Some(ref d), Some(ref new_f)) = (&self.dir, &entry.image_file) {
                if existing.image_file.as_ref() != Some(new_f) {
                    if let Some(safe) = safe_clipboard_image_path(d, new_f) {
                        let _ = fs::remove_file(safe);
                    }
                }
            }
            self.insert_sorted_top(existing);
        } else {
            self.insert_sorted_top(entry);
            self.trim_old_unpinned();
        }

        self.save();
        true
    }

    fn make_text_entry(&mut self, mut text: String) -> ClipboardEntry {
        if text.chars().count() > MAX_TEXT_CHARS {
            text = text.chars().take(MAX_TEXT_CHARS).collect();
        }
        let trimmed = text.trim();
        let is_link = !trimmed.contains('\n')
            && !trimmed.contains(' ')
            && (trimmed.starts_with("https://") || trimmed.starts_with("http://"));

        let kind = if is_link {
            ClipboardKind::Link
        } else {
            ClipboardKind::Text
        };
        let preview = make_preview(trimmed, 120);
        let hash = fnv1a_hash(text.as_bytes());
        let id = self.next_id;
        self.next_id += 1;

        ClipboardEntry {
            id,
            kind,
            pinned: false,
            timestamp_unix: now_unix(),
            text,
            preview,
            image_file: None,
            image_w: 0,
            image_h: 0,
            hash,
            thumb: None,
            thumb_tried: true,
        }
    }

    fn make_image_entry(&mut self, dib: &[u8]) -> Option<ClipboardEntry> {
        let bmp_bytes = wrap_dib_as_bmp(dib)?;
        let id = self.next_id;
        let fname = format!("img_{}_{}.png", now_unix(), id);
        let out_path = self.dir.as_ref()?.join(&fname);

        let (w, h, thumb, hash) = save_bmp_as_png_and_thumb(&bmp_bytes, &out_path, 180)?;
        self.next_id += 1;

        Some(ClipboardEntry {
            id,
            kind: ClipboardKind::Image,
            pinned: false,
            timestamp_unix: now_unix(),
            text: String::new(),
            preview: format!("Image · {} × {}", w, h),
            image_file: Some(fname),
            image_w: w,
            image_h: h,
            hash,
            thumb: Some(Arc::new(thumb)),
            thumb_tried: true,
        })
    }

    fn insert_sorted_top(&mut self, entry: ClipboardEntry) {
        if entry.pinned {
            self.entries.insert(0, entry);
        } else {
            let insert_at = self
                .entries
                .iter()
                .position(|e| !e.pinned)
                .unwrap_or(self.entries.len());
            self.entries.insert(insert_at, entry);
        }
    }

    fn trim_old_unpinned(&mut self) {
        let mut unpinned_seen = 0usize;
        let dir = self.dir.clone();
        self.entries.retain(|e| {
            if e.pinned {
                return true;
            }
            unpinned_seen += 1;
            if unpinned_seen <= MAX_UNPINNED {
                true
            } else {
                if let (Some(ref d), Some(ref f)) = (&dir, &e.image_file) {
                    if let Some(safe) = safe_clipboard_image_path(d, f) {
                        let _ = fs::remove_file(safe);
                    }
                }
                false
            }
        });
    }

    pub fn copy_to_system(&mut self, id: u64) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let entry = self.entries[pos].clone();

        let ok = match entry.kind {
            ClipboardKind::Text | ClipboardKind::Link => write_unicode_text_to_clipboard(&entry.text),
            ClipboardKind::Image => {
                if let (Some(ref d), Some(ref f)) = (&self.dir, &entry.image_file) {
                    if let Some(safe) = safe_clipboard_image_path(d, f) {
                        write_png_as_dib_to_clipboard(&safe)
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
        };

        if ok {
            let seq = unsafe { GetClipboardSequenceNumber() };
            self.ignore_seq = Some(seq);
            self.last_seq = seq;

            let mut updated = self.entries.remove(pos);
            updated.timestamp_unix = now_unix();
            self.insert_sorted_top(updated);
            self.save();
        }
        ok
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let mut entry = self.entries.remove(pos);
        entry.pinned = !entry.pinned;
        self.insert_sorted_top(entry);
        self.save();
        true
    }

    pub fn delete_entry(&mut self, id: u64) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let removed = self.entries.remove(pos);
        if let (Some(ref d), Some(ref f)) = (&self.dir, &removed.image_file) {
            if let Some(safe) = safe_clipboard_image_path(d, f) {
                let _ = fs::remove_file(safe);
            }
        }
        self.save();
        true
    }

    pub fn clear_unpinned(&mut self) {
        let dir = self.dir.clone();
        self.entries.retain(|e| {
            if e.pinned {
                true
            } else {
                if let (Some(ref d), Some(ref f)) = (&dir, &e.image_file) {
                    if let Some(safe) = safe_clipboard_image_path(d, f) {
                        let _ = fs::remove_file(safe);
                    }
                }
                false
            }
        });
        self.save();
    }
}

fn clipboard_dir() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("clipboard"))
}

/// Validates that `filename` from persisted clipboard history is a plain single-segment filename
/// inside `dir` (no path separators, parent traversal, drive prefixes, or hidden dotfiles).
pub fn safe_clipboard_image_path(dir: &Path, filename: &str) -> Option<PathBuf> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed != filename
        || trimmed.starts_with('.')
        || trimmed.contains(['/', '\\', ':', '\0'])
    {
        return None;
    }
    let mut comps = Path::new(trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(name)), None) if name.to_str() == Some(trimmed) => {
            Some(dir.join(name))
        }
        _ => None,
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn make_preview(s: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(max_chars.min(s.len()));
    let mut prev_space = false;
    for ch in s.chars() {
        let mapped = if ch.is_whitespace() { ' ' } else { ch };
        if mapped == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(mapped);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            out.push('…');
            break;
        }
    }
    if out.is_empty() {
        "(whitespace)".to_string()
    } else {
        out
    }
}

fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

unsafe fn read_unicode_text_from_open_clipboard() -> Option<String> {
    let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
    let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
    let ptr = GlobalLock(hmem) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let byte_len = GlobalSize(hmem);
    let max_u16 = byte_len / 2;
    let slice = std::slice::from_raw_parts(ptr, max_u16);
    let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let text = String::from_utf16_lossy(&slice[..nul_pos]);
    let _ = GlobalUnlock(hmem);
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

unsafe fn read_dib_from_open_clipboard(fmt: u32) -> Option<Vec<u8>> {
    let handle = GetClipboardData(fmt).ok()?;
    let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
    let byte_len = GlobalSize(hmem);
    if byte_len < 40 || byte_len > 32 * 1024 * 1024 {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr, byte_len);
    let out = slice.to_vec();
    let _ = GlobalUnlock(hmem);
    Some(out)
}

fn wrap_dib_as_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if bi_size < 40 || bi_size as usize > dib.len() {
        return None;
    }
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);

    let mut palette_bytes = if clr_used > 0 {
        clr_used.saturating_mul(4)
    } else if bit_count <= 8 {
        (1u32 << bit_count).saturating_mul(4)
    } else {
        0
    };
    if bi_size == 40 && compression == 3 {
        // BI_BITFIELDS appends 3 DWORD color masks after a 40-byte BITMAPINFOHEADER
        palette_bytes = palette_bytes.saturating_add(12);
    }

    let off_bits = 14u32.saturating_add(bi_size).saturating_add(palette_bytes);
    let total_size = 14u32.saturating_add(dib.len() as u32);

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&off_bits.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

fn save_bmp_as_png_and_thumb(
    bmp_bytes: &[u8],
    out_png: &Path,
    thumb_max: u32,
) -> Option<(u32, u32, DecodedThumb, u64)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mem_stream = factory.CreateStream().ok()?;
        mem_stream.InitializeFromMemory(bmp_bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(
                &mem_stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }

        // Encode full image as PNG on disk
        let wide_path: Vec<u16> = out_png
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let file_stream = factory.CreateStream().ok()?;
        file_stream
            .InitializeFromFilename(PCWSTR(wide_path.as_ptr()), GENERIC_WRITE_ACCESS)
            .ok()?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .ok()?;
        encoder
            .Initialize(&file_stream, WICBitmapEncoderNoCache)
            .ok()?;
        let mut frame_enc = None;
        encoder
            .CreateNewFrame(&mut frame_enc, std::ptr::null_mut())
            .ok()?;
        let frame_enc = frame_enc?;
        frame_enc.Initialize(None).ok()?;
        frame_enc.SetSize(w, h).ok()?;
        let src_ref: IWICBitmapSource = frame.clone().into();
        frame_enc.WriteSource(&src_ref, std::ptr::null()).ok()?;
        frame_enc.Commit().ok()?;
        encoder.Commit().ok()?;

        // Decode scaled square-fitted thumbnail in PBGRA32
        let (tw, th) = fit_thumb_dims(w, h, thumb_max);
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

        let mut hash = fnv1a_hash(&bgra);
        hash ^= ((w as u64) << 32) | (h as u64);

        Some((
            w,
            h,
            DecodedThumb {
                width: tw,
                height: th,
                bgra,
            },
            hash,
        ))
    }
}

fn decode_png_thumb(path: &Path, thumb_max: u32) -> Option<DecodedThumb> {
    let bytes = fs::read(path).ok()?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(&bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let (tw, th) = fit_thumb_dims(w, h, thumb_max);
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
        Some(DecodedThumb {
            width: tw,
            height: th,
            bgra,
        })
    }
}

fn fit_thumb_dims(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    if w <= max_side && h <= max_side {
        return (w.max(1), h.max(1));
    }
    if w >= h {
        let th = ((h as f32 / w as f32) * max_side as f32).round().max(1.0) as u32;
        (max_side, th)
    } else {
        let tw = ((w as f32 / h as f32) * max_side as f32).round().max(1.0) as u32;
        (tw, max_side)
    }
}

/// Reads plain Unicode text from the Windows clipboard without altering history.
pub fn read_system_text() -> Option<String> {
    if !open_clipboard_retry() {
        return None;
    }
    let text = unsafe { read_unicode_text_from_open_clipboard() };
    unsafe {
        let _ = CloseClipboard();
    }
    text
}

/// Writes plain Unicode text to the Windows clipboard.
pub fn write_system_text(text: &str) -> bool {
    write_unicode_text_to_clipboard(text)
}

fn open_clipboard_retry() -> bool {
    for attempt in 0..4 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    false
}

fn write_unicode_text_to_clipboard(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let Some(bytes_len) = wide.len().checked_mul(2) else {
        return false;
    };
    unsafe {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes_len) else {
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);

        if !open_clipboard_retry() {
            let _ = GlobalFree(hmem);
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_UNICODETEXT, windows::Win32::Foundation::HANDLE(hmem.0)).is_ok();
        let _ = CloseClipboard();
        if !ok {
            let _ = GlobalFree(hmem);
        }
        ok
    }
}

fn write_png_as_dib_to_clipboard(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    unsafe {
        let Ok(factory) =
            CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let Ok(stream) = factory.CreateStream() else {
            return false;
        };
        if stream.InitializeFromMemory(&bytes).is_err() {
            return false;
        }
        let Ok(decoder) =
            factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
        else {
            return false;
        };
        let Ok(frame) = decoder.GetFrame(0) else {
            return false;
        };
        let mut w = 0u32;
        let mut h = 0u32;
        if frame.GetSize(&mut w, &mut h).is_err() || w == 0 || h == 0 {
            return false;
        }
        let Ok(converter) = factory.CreateFormatConverter() else {
            return false;
        };
        if converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .is_err()
        {
            return false;
        }

        let Some(stride) = w.checked_mul(4) else {
            return false;
        };
        let Some(px_bytes) = (stride as usize).checked_mul(h as usize) else {
            return false;
        };
        let Some(total) = 40usize.checked_add(px_bytes) else {
            return false;
        };
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total) else {
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return false;
        }

        // Write 40-byte BITMAPINFOHEADER with negative biHeight (top-down 32bpp BGRA)
        let mut hdr = [0u8; 40];
        hdr[0..4].copy_from_slice(&40u32.to_le_bytes());
        hdr[4..8].copy_from_slice(&(w as i32).to_le_bytes());
        hdr[8..12].copy_from_slice(&(-(h as i32)).to_le_bytes());
        hdr[12..14].copy_from_slice(&1u16.to_le_bytes());
        hdr[14..16].copy_from_slice(&32u16.to_le_bytes());
        std::ptr::copy_nonoverlapping(hdr.as_ptr(), ptr, 40);

        let px_slice = std::slice::from_raw_parts_mut(ptr.add(40), px_bytes);
        let copied = converter
            .CopyPixels(std::ptr::null(), stride, px_slice)
            .is_ok();
        let _ = GlobalUnlock(hmem);

        if !copied || !open_clipboard_retry() {
            let _ = GlobalFree(hmem);
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_DIB, windows::Win32::Foundation::HANDLE(hmem.0)).is_ok();
        let _ = CloseClipboard();
        if !ok {
            let _ = GlobalFree(hmem);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::safe_clipboard_image_path;
    use std::path::Path;

    #[test]
    fn validates_clipboard_image_filenames_against_traversal() {
        let base = Path::new(r"C:\Users\demo\AppData\Roaming\Kaze\clipboard");
        assert_eq!(
            safe_clipboard_image_path(base, "img_1700000000_1.png"),
            Some(base.join("img_1700000000_1.png"))
        );

        for bad in [
            "",
            ".",
            "..",
            ".hidden.png",
            "../secret.png",
            "..\\secret.png",
            "sub/img.png",
            "sub\\img.png",
            "C:\\Windows\\win.ini",
            "C:relative.png",
            "/etc/passwd",
            "\\\\server\\share\\file.png",
            " img.png",
            "img.png\0.txt",
        ] {
            assert_eq!(
                safe_clipboard_image_path(base, bad),
                None,
                "expected rejection for {bad:?}"
            );
        }
    }
}
