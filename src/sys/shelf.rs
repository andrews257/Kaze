use crate::sys::media::DecodedThumb;
use crate::sys::worker::SystemCommand;
use std::cell::Cell;
use std::fs;
use std::mem::{size_of, ManuallyDrop};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOTIMPL, GlobalFree, HGLOBAL, HWND, LPARAM, OLE_E_ADVISENOTSUPPORTED, POINT, POINTL,
    S_FALSE, S_OK, WPARAM,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC,
    IEnumSTATDATA, CLSCTX_ALL, CLSCTX_INPROC_SERVER, DATADIR_GET, DVASPECT_CONTENT, FORMATETC,
    STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    DragQueryFileW, FileOpenDialog, IFileOpenDialog, SHCreateStdEnumFmtEtc, SHGetFileInfoW,
    DROPFILES, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, HDROP, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PostMessageW, WM_APP};
use windows::core::{implement, w, HRESULT, PCWSTR, Result};

pub const WM_SHELF_DRAG_OVER: u32 = WM_APP + 10;
pub const WM_SHELF_DRAG_LEAVE: u32 = WM_APP + 11;
pub const WM_SHELF_DROPPED: u32 = WM_APP + 12;

const CF_HDROP_ID: u16 = 15;

#[derive(Debug, Clone)]
pub struct ShelfItem {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub icon: Option<Arc<DecodedThumb>>,
}

pub struct ShelfStore {
    pub items: Vec<ShelfItem>,
    next_id: u64,
}

fn normalize_shelf_key(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\").to_ascii_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

impl ShelfStore {
    pub fn load() -> Self {
        let paths: Vec<String> = shelf_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let mut store = Self {
            items: Vec::new(),
            next_id: 1,
        };
        // Saved JSON is already in display order ([newest..oldest]); insert in reverse
        // so `add_paths` preserves the exact order across restarts.
        store.add_paths(paths.into_iter().rev().collect(), false);
        store
    }

    pub fn add_paths(&mut self, paths: Vec<String>, persist: bool) -> bool {
        let mut changed = false;
        for raw in paths {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            let p = Path::new(&trimmed);
            if !p.exists() {
                continue;
            }
            let key = normalize_shelf_key(&trimmed);
            if self
                .items
                .iter()
                .any(|item| normalize_shelf_key(&item.path) == key)
            {
                continue;
            }

            let meta = fs::metadata(p).ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let size_bytes = if is_dir {
                0
            } else {
                meta.as_ref().map(|m| m.len()).unwrap_or(0)
            };
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string();
            let icon = extract_shell_icon(&trimmed, 48).map(Arc::new);

            let id = self.next_id;
            self.next_id += 1;
            self.items.insert(
                0,
                ShelfItem {
                    id,
                    name,
                    path: trimmed,
                    is_dir,
                    size_bytes,
                    icon,
                },
            );
            changed = true;
        }
        if changed && persist {
            self.save();
        }
        changed
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        if self.items.len() != before {
            self.save();
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    pub fn save(&self) {
        let Some(p) = shelf_path() else {
            return;
        };
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let paths: Vec<&str> = self.items.iter().map(|i| i.path.as_str()).collect();
        if let Ok(json) = serde_json::to_string_pretty(&paths) {
            let _ = fs::write(p, json);
        }
    }
}

fn shelf_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("shelf.json"))
}

pub fn format_size(bytes: u64, is_dir: bool) -> String {
    if is_dir {
        return "Folder".to_string();
    }
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{} B", bytes)
    }
}

// --- OLE Drop Target (drag files INTO Kaze) ---

#[implement(IDropTarget)]
pub struct KazeDropTarget {
    hwnd: HWND,
    tx: mpsc::Sender<SystemCommand>,
    has_files: Cell<bool>,
    dragging_out: Arc<AtomicBool>,
    wp_add_active: Arc<AtomicBool>,
}

impl KazeDropTarget {
    pub fn new(
        hwnd: HWND,
        tx: mpsc::Sender<SystemCommand>,
        dragging_out: Arc<AtomicBool>,
        wp_add_active: Arc<AtomicBool>,
    ) -> Self {
        Self {
            hwnd,
            tx,
            has_files: Cell::new(false),
            dragging_out,
            wp_add_active,
        }
    }
}

impl IDropTarget_Impl for KazeDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let valid = !self.dragging_out.load(Ordering::Relaxed)
            && pdataobj
                .map(|obj| unsafe { obj.QueryGetData(&hdrop_formatetc()) == S_OK })
                .unwrap_or(false);
        self.has_files.set(valid);
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if valid {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
            if valid {
                let _ = PostMessageW(self.hwnd, WM_SHELF_DRAG_OVER, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if self.has_files.get() {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.has_files.set(false);
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_SHELF_DRAG_LEAVE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.has_files.set(false);
        let mut paths = Vec::new();
        if let Some(obj) = pdataobj {
            unsafe {
                if let Ok(mut med) = obj.GetData(&hdrop_formatetc()) {
                    if med.tymed == TYMED_HGLOBAL.0 as u32 && !med.u.hGlobal.is_invalid() {
                        let hdrop = HDROP(med.u.hGlobal.0);
                        let count = DragQueryFileW(hdrop, u32::MAX, None);
                        for i in 0..count {
                            let len = DragQueryFileW(hdrop, i, None);
                            if len > 0 {
                                let mut buf = vec![0u16; (len + 1) as usize];
                                let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
                                if copied > 0 {
                                    paths.push(String::from_utf16_lossy(&buf[..copied as usize]));
                                }
                            }
                        }
                    }
                    ReleaseStgMedium(&mut med);
                }
            }
        }

        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if paths.is_empty() {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                };
            }
            if !paths.is_empty() {
                if self.wp_add_active.load(Ordering::Relaxed) {
                    let _ = self.tx.send(SystemCommand::AddWallpaperPaths(paths));
                } else {
                    let _ = self.tx.send(SystemCommand::AddShelfPaths(paths));
                }
                let _ = PostMessageW(self.hwnd, WM_SHELF_DROPPED, WPARAM(0), LPARAM(0));
            } else {
                let _ = PostMessageW(self.hwnd, WM_SHELF_DRAG_LEAVE, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }
}

// --- OLE Drop Source & CF_HDROP DataObject (drag files OUT of Kaze) ---

#[implement(IDropSource)]
struct FileDropSource;

impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        // MK_LBUTTON == 0x0001
        if (grfkeystate.0 & 1) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDataObject)]
struct FileDataObject {
    paths: Vec<String>,
}

impl IDataObject_Impl for FileDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        if pformatetcin.is_null() {
            return Err(DV_E_FORMATETC.into());
        }
        let fmt = unsafe { &*pformatetcin };
        if !matches_hdrop_format(fmt) {
            return Err(DV_E_FORMATETC.into());
        }
        let hglobal = build_hdrop_global(&self.paths).ok_or_else(|| windows::core::Error::from(DV_E_FORMATETC))?;
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: hglobal },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if pformatetc.is_null() {
            return DV_E_FORMATETC;
        }
        let fmt = unsafe { &*pformatetc };
        if matches_hdrop_format(fmt) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            unsafe {
                (*pformatetcout).ptd = std::ptr::null_mut();
            }
        }
        windows::Win32::Foundation::E_NOTIMPL
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection == DATADIR_GET.0 as u32 {
            unsafe { SHCreateStdEnumFmtEtc(&[hdrop_formatetc()]) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Option<&IAdviseSink>,
    ) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

fn hdrop_formatetc() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP_ID,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn matches_hdrop_format(fmt: &FORMATETC) -> bool {
    fmt.cfFormat == CF_HDROP_ID
        && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
        && fmt.dwAspect == DVASPECT_CONTENT.0
}

fn build_hdrop_global(paths: &[String]) -> Option<HGLOBAL> {
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        if !p.is_empty() && Path::new(p).exists() {
            wide_list.extend(p.encode_utf16());
            wide_list.push(0);
        }
    }
    if wide_list.is_empty() {
        return None;
    }
    wide_list.push(0); // double-NUL terminator

    let hdr_size = size_of::<DROPFILES>();
    let total_bytes = hdr_size + wide_list.len() * 2;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes).ok()?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return None;
        }
        let df = DROPFILES {
            pFiles: hdr_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: false.into(),
            fWide: true.into(),
        };
        std::ptr::copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, hdr_size);
        std::ptr::copy_nonoverlapping(
            wide_list.as_ptr() as *const u8,
            ptr.add(hdr_size),
            wide_list.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

/// Initiates a native Windows OLE drag-out operation for the given file paths.
pub fn start_ole_drag_out(paths: &[String], dragging_out: &Arc<AtomicBool>) -> bool {
    let valid: Vec<String> = paths
        .iter()
        .filter(|p| !p.is_empty() && Path::new(p).exists())
        .cloned()
        .collect();
    if valid.is_empty() {
        return false;
    }

    let data_obj: IDataObject = FileDataObject { paths: valid }.into();
    let drop_src: IDropSource = FileDropSource.into();
    let mut effect = DROPEFFECT_NONE;

    dragging_out.store(true, Ordering::Relaxed);
    // Path-only shelf: advertise copy so same-drive Explorer drops never move
    // the file away and leave a dead card behind.
    let hr = unsafe { DoDragDrop(&data_obj, &drop_src, DROPEFFECT_COPY, &mut effect) };
    dragging_out.store(false, Ordering::Relaxed);
    hr == DRAGDROP_S_DROP || hr == S_FALSE || hr == S_OK
}

pub fn pick_shelf_files_dialog() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_ALL)
        else {
            return out;
        };
        let Ok(opts) = dlg.GetOptions() else {
            return out;
        };
        let _ = dlg.SetOptions(opts | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM);
        let _ = dlg.SetTitle(w!("Add Files to Dropshelf"));
        if dlg.Show(None).is_err() {
            return out;
        }
        let Ok(arr) = dlg.GetResults() else {
            return out;
        };
        let count = arr.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(item) = arr.GetItemAt(i) {
                if let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(path) = pwstr.to_string() {
                        out.push(path);
                    }
                    CoTaskMemFree(Some(pwstr.0.cast()));
                }
            }
        }
    }
    out
}

fn extract_shell_icon(path: &str, size: u32) -> Option<DecodedThumb> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || shfi.hIcon.is_invalid() {
            return None;
        }

        let factory: Option<IWICImagingFactory> =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
        let thumb = factory.and_then(|f| {
            let wic_bmp = f.CreateBitmapFromHICON(shfi.hIcon).ok()?;
            let scaler = f.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&wic_bmp, size, size, WICBitmapInterpolationModeFant)
                .ok()?;
            let converter = f.CreateFormatConverter().ok()?;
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
            let stride = size * 4;
            let mut bgra = vec![0u8; (stride * size) as usize];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut bgra)
                .ok()?;
            Some(DecodedThumb {
                width: size,
                height: size,
                bgra,
            })
        });

        let _ = DestroyIcon(shfi.hIcon);
        thumb
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_shelf_key;

    #[test]
    fn normalize_shelf_key_deduplicates_slashes_and_case() {
        assert_eq!(
            normalize_shelf_key("  C:/Users/Demo/Folder/  "),
            normalize_shelf_key(r"c:\users\demo\folder")
        );
        assert_eq!(normalize_shelf_key(r"C:\"), r"c:\");
    }
}
