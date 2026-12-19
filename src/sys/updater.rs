use crate::sys::today::{https_get_bytes, HttpGetBytesOutcome};
use semver::Version;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_UPDATE_AVAILABLE: u32 = WM_APP + 3;
pub const WM_UPDATE_FAILED: u32 = WM_APP + 4;

const RELEASES_URL: &str = "https://api.github.com/repos/andrews257/Kaze/releases";
const ASSET_URL_PREFIX: &str = "https://github.com/andrews257/Kaze/releases/download/";
const RELEASE_PAGE_SIZE: usize = 100;
const MAX_RELEASES_BODY: usize = 8 * 1024 * 1024;
const MAX_INSTALLER_BYTES: usize = 100 * 1024 * 1024;
const UPDATE_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
const GITHUB_HEADERS: &str =
    "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";
const ASSET_HEADERS: &str = "Accept: application/octet-stream\r\n";

#[derive(Debug, Clone)]
pub struct UpdateCandidate {
    pub tag: String,
    pub current_version: String,
    pub version: Version,
    pub asset_name: String,
    asset_url: String,
}

pub struct UpdateService {
    pending: Arc<Mutex<Option<UpdateCandidate>>>,
    last_error: Arc<Mutex<Option<String>>>,
    decision_tx: mpsc::Sender<bool>,
}

impl UpdateService {
    pub fn start(hwnd: HWND) -> Self {
        let pending = Arc::new(Mutex::new(None));
        let pending_worker = Arc::clone(&pending);
        let last_error = Arc::new(Mutex::new(None));
        let error_worker = Arc::clone(&last_error);
        let (decision_tx, decision_rx) = mpsc::channel();
        let hwnd_raw = hwnd.0 as isize;

        thread::spawn(move || {
            let current_version = env!("CARGO_PKG_VERSION").to_string();
            loop {
                cleanup_previous_installer(&current_version);
                if let Some(candidate) = check_for_update(&current_version) {
                    if let Ok(mut slot) = pending_worker.lock() {
                        *slot = Some(candidate);
                    }
                    let posted = unsafe {
                        PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_UPDATE_AVAILABLE,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    }
                    .is_ok();
                    if posted {
                        match decision_rx.recv() {
                            Ok(true) => {
                                if let Err(error) = download_and_install(&pending_worker, hwnd_raw)
                                {
                                    log_updater_issue(&error);
                                    if let Ok(mut slot) = error_worker.lock() {
                                        *slot = Some(error);
                                    }
                                    unsafe {
                                        let _ = PostMessageW(
                                            HWND(hwnd_raw as *mut _),
                                            WM_UPDATE_FAILED,
                                            WPARAM(0),
                                            LPARAM(0),
                                        );
                                    }
                                } else {
                                    return;
                                }
                            }
                            Ok(false) => {
                                if let Ok(mut slot) = pending_worker.lock() {
                                    *slot = None;
                                }
                            }
                            Err(_) => return,
                        }
                    } else if let Ok(mut slot) = pending_worker.lock() {
                        *slot = None;
                    }
                }
                thread::sleep(UPDATE_INTERVAL);
            }
        });

        Self {
            pending,
            last_error,
            decision_tx,
        }
    }

    pub fn take_candidate(&self) -> Option<UpdateCandidate> {
        self.pending.lock().ok()?.clone()
    }

    pub fn respond(&self, approved: bool) {
        let _ = self.decision_tx.send(approved);
    }

    pub fn clear_candidate(&self) {
        if let Ok(mut slot) = self.pending.lock() {
            *slot = None;
        }
    }

    pub fn take_error(&self) -> Option<String> {
        self.last_error.lock().ok()?.take()
    }
}

fn check_for_update(current_version: &str) -> Option<UpdateCandidate> {
    let current = Version::parse(current_version).ok()?;
    let mut releases = Vec::new();
    let mut page = 1usize;

    loop {
        let url = format!("{RELEASES_URL}?per_page={RELEASE_PAGE_SIZE}&page={page}");
        let body = match https_get_bytes(
            &url,
            Some(GITHUB_HEADERS),
            MAX_RELEASES_BODY,
            8_000,
        ) {
            HttpGetBytesOutcome::Ok(body) => body,
            HttpGetBytesOutcome::NotFound => {
                log_updater_issue("GitHub release check returned a non-success status.");
                return None;
            }
            HttpGetBytesOutcome::TransientError => {
                log_updater_issue("GitHub release check failed or timed out.");
                return None;
            }
        };
        let page_releases: Vec<Value> = match serde_json::from_slice(&body) {
            Ok(releases) => releases,
            Err(_) => {
                log_updater_issue("GitHub release response was not valid JSON.");
                return None;
            }
        };
        let page_len = page_releases.len();
        releases.extend(page_releases);
        if page_len < RELEASE_PAGE_SIZE {
            break;
        }
        page = page.checked_add(1)?;
    }

    match select_update_candidate(&releases, &current, current_version) {
        Some(candidate) => Some(candidate),
        None => {
            if highest_release_version(&releases).is_some_and(|version| version > current) {
                log_updater_issue(
                    "The newest semantic release has no installer matching its tag name.",
                );
            }
            None
        }
    }
}

fn select_update_candidate(
    releases: &[Value],
    current: &Version,
    current_version: &str,
) -> Option<UpdateCandidate> {
    let (version, tag, release) = highest_release(releases)?;
    if version <= *current {
        return None;
    }

    let asset_name = format!("Kaze-Setup-{tag}.exe");
    let asset = release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(asset_name.as_str()))?;
    let asset_url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)?
        .to_string();
    let release_url_prefix = format!("{ASSET_URL_PREFIX}{tag}/");
    if !asset_url.starts_with(&release_url_prefix)
        || !asset_url.ends_with(&format!("/{asset_name}"))
    {
        return None;
    }

    Some(UpdateCandidate {
        tag,
        current_version: current_version.to_string(),
        version,
        asset_name,
        asset_url,
    })
}

fn highest_release(releases: &[Value]) -> Option<(Version, String, &Value)> {
    let mut highest: Option<(Version, String, &Value)> = None;
    for release in releases {
        if release.get("draft").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(tag) = release.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(version) = parse_tag_version(tag) else {
            continue;
        };
        if highest
            .as_ref()
            .map_or(true, |(current, _, _)| version > *current)
        {
            highest = Some((version, tag.to_string(), release));
        }
    }
    highest
}

fn highest_release_version(releases: &[Value]) -> Option<Version> {
    highest_release(releases).map(|(version, _, _)| version)
}

fn parse_tag_version(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

fn download_and_install(
    pending: &Arc<Mutex<Option<UpdateCandidate>>>,
    hwnd_raw: isize,
) -> Result<(), String> {
    let candidate = pending
        .lock()
        .map_err(|_| "Could not read the approved update.".to_string())?
        .take()
        .ok_or_else(|| "The approved update is no longer available.".to_string())?;
    let body = match https_get_bytes(
        &candidate.asset_url,
        Some(ASSET_HEADERS),
        MAX_INSTALLER_BYTES,
        60_000,
    ) {
        HttpGetBytesOutcome::Ok(body) => body,
        HttpGetBytesOutcome::NotFound => {
            return Err("The release installer could not be downloaded.".to_string());
        }
        HttpGetBytesOutcome::TransientError => {
            return Err("The release installer download failed or timed out.".to_string());
        }
    };
    if body.len() < 2 || !body.starts_with(b"MZ") {
        return Err("The downloaded release asset is not a Windows executable.".to_string());
    }

    let temp_dir = std::env::temp_dir();
    let installer_path = temp_dir.join(&candidate.asset_name);
    let partial_path = temp_dir.join(format!("{}.download", candidate.asset_name));
    let _ = fs::remove_file(&partial_path);
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial_path)
            .map_err(|_| "Could not stage the downloaded installer.".to_string())?;
        file.write_all(&body)
            .and_then(|_| file.sync_all())
            .map_err(|_| "Could not write the downloaded installer.".to_string())?;
    }
    let _ = fs::remove_file(&installer_path);
    fs::rename(&partial_path, &installer_path)
        .map_err(|_| "Could not prepare the downloaded installer.".to_string())?;

    let mut command = Command::new(&installer_path);
    command
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .map_err(|_| "Could not launch the downloaded installer.".to_string())?;

    unsafe {
        let _ = PostMessageW(
            HWND(hwnd_raw as *mut _),
            windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
    Ok(())
}

fn cleanup_previous_installer(current_version: &str) {
    let temp_dir = std::env::temp_dir();
    for name in [
        format!("Kaze-Setup-{current_version}.exe"),
        format!("Kaze-Setup-v{current_version}.exe"),
        format!("Kaze-Setup-{current_version}.exe.download"),
        format!("Kaze-Setup-v{current_version}.exe.download"),
    ] {
        let path: PathBuf = temp_dir.join(name);
        let _ = fs::remove_file(path);
    }
}

fn log_updater_issue(message: &str) {
    let log_path = std::env::temp_dir().join("Kaze-Updater.log");
    if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(log_path) {
        let timestamp = crate::sys::today::now_unix();
        let _ = writeln!(log, "{timestamp}: {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_tag_version, select_update_candidate, Version};
    use serde_json::json;

    #[test]
    fn selects_highest_semver_not_first_published_release() {
        let releases = vec![
            json!({
                "draft": false,
                "tag_name": "v0.9.0",
                "assets": [{
                    "name": "Kaze-Setup-v0.9.0.exe",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.9.0/Kaze-Setup-v0.9.0.exe"
                }]
            }),
            json!({
                "draft": false,
                "tag_name": "v0.10.0-beta.2",
                "assets": [{
                    "name": "Kaze-Setup-v0.10.0-beta.2.exe",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.10.0-beta.2/Kaze-Setup-v0.10.0-beta.2.exe"
                }]
            }),
        ];
        let current = Version::parse("0.8.0").unwrap();
        let candidate =
            select_update_candidate(&releases, &current, "0.8.0").expect("newer update");
        assert_eq!(candidate.tag, "v0.10.0-beta.2");
    }

    #[test]
    fn stable_release_outranks_an_older_prerelease_and_drafts_are_ignored() {
        let releases = vec![
            json!({
                "draft": true,
                "tag_name": "v9.0.0",
                "assets": []
            }),
            json!({
                "draft": false,
                "tag_name": "v0.2.0-beta",
                "assets": [{
                    "name": "Kaze-Setup-v0.2.0-beta.exe",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0-beta/Kaze-Setup-v0.2.0-beta.exe"
                }]
            }),
            json!({
                "draft": false,
                "tag_name": "0.2.0",
                "assets": [{
                    "name": "Kaze-Setup-0.2.0.exe",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/0.2.0/Kaze-Setup-0.2.0.exe"
                }]
            }),
        ];
        let current = Version::parse("0.1.0").unwrap();
        let candidate =
            select_update_candidate(&releases, &current, "0.1.0").expect("newer update");
        assert_eq!(candidate.tag, "0.2.0");
    }

    #[test]
    fn requires_exact_tag_based_installer_name_and_trusted_release_url() {
        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0/Kaze-Setup-0.2.0.exe"
            }]
        })];
        let current = Version::parse("0.1.0").unwrap();
        assert!(select_update_candidate(&releases, &current, "0.1.0").is_none());

        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-v0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.1.0/Kaze-Setup-v0.2.0.exe"
            }]
        })];
        assert!(select_update_candidate(&releases, &current, "0.1.0").is_none());
    }

    #[test]
    fn stable_update_is_newer_than_an_older_prerelease() {
        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-v0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0/Kaze-Setup-v0.2.0.exe"
            }]
        })];
        let current = Version::parse("0.1.0-beta").unwrap();
        let candidate =
            select_update_candidate(&releases, &current, "0.1.0-beta").expect("stable update");
        assert_eq!(candidate.version, Version::new(0, 2, 0));
    }

    #[test]
    fn parses_optional_v_prefix_and_rejects_non_semver_tags() {
        assert_eq!(parse_tag_version("v0.2.0"), Some(Version::new(0, 2, 0)));
        assert_eq!(
            parse_tag_version("0.2.0-beta.1"),
            Version::parse("0.2.0-beta.1").ok()
        );
        assert_eq!(parse_tag_version("release-0.2.0"), None);
    }
}
