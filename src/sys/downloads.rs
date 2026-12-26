use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveDownload {
    pub display_name: String,
    pub bytes: u64,
    pub active_count: usize,
}

const PARTIAL_EXTS: &[&str] = &["crdownload", "part", "opdownload"];

/// Returns the user's Downloads directory if available.
pub fn downloads_dir() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    let path = PathBuf::from(profile).join("Downloads");
    if path.is_dir() {
        Some(path)
    } else {
        None
    }
}

/// Scans `dir` for active browser partial download files modified within the last 10 minutes.
/// Lightweight single-directory read (no recursion, no watcher handles).
pub fn scan_active_downloads(dir: &Path, now: SystemTime) -> Option<ActiveDownload> {
    let entries = std::fs::read_dir(dir).ok()?;
    let max_age = Duration::from_secs(600);
    let mut best: Option<(SystemTime, String, u64)> = None;
    let mut count = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        let Some(ext) = ext else {
            continue;
        };
        if !PARTIAL_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(age) = now.duration_since(modified) {
            if age > max_age {
                continue;
            }
        }
        let raw_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Download");
        let name = clean_download_name(raw_name);
        count += 1;
        let len = meta.len();
        if best.as_ref().is_none_or(|(t, _, _)| modified > *t) {
            best = Some((modified, name, len));
        }
    }

    let (_, display_name, bytes) = best?;
    Some(ActiveDownload {
        display_name,
        bytes,
        active_count: count,
    })
}

pub fn clean_download_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "Download".to_string()
    } else if trimmed.chars().count() > 28 {
        let mut s: String = trimmed.chars().take(27).collect();
        s.push('…');
        s
    } else {
        trimmed.to_string()
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_download_sizes_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(4096), "4 KB");
        assert_eq!(format_bytes(12 * 1024 * 1024), "12.0 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.0 GB");
    }

    #[test]
    fn scans_only_recent_partial_downloads() {
        let tmp = std::env::temp_dir().join(format!(
            "kaze-downloads-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("kaze-setup.exe.crdownload");
        std::fs::write(&file, vec![0u8; 2048]).unwrap();
        let ignored = tmp.join("notes.txt");
        std::fs::write(&ignored, b"hello").unwrap();

        let found = scan_active_downloads(&tmp, SystemTime::now()).expect("should find download");
        assert_eq!(found.display_name, "kaze-setup.exe");
        assert_eq!(found.active_count, 1);
        assert_eq!(found.bytes, 2048);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
