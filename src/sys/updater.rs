use crate::sys::today::{https_get_bytes, HttpGetBytesOutcome};
use semver::Version;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_UPDATE_STATE: u32 = WM_APP + 5;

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
    pub version: Version,
    pub asset_name: String,
    asset_url: String,
}

#[derive(Debug, Clone)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateCandidate),
    Installing,
    Failed(String),
}

enum UpdaterCommand {
    CheckNow,
    Install(UpdateCandidate),
}

pub struct UpdateService {
    status: Arc<Mutex<UpdateStatus>>,
    command_tx: mpsc::Sender<UpdaterCommand>,
}

impl UpdateService {
    pub fn start(hwnd: HWND) -> Self {
        let status = Arc::new(Mutex::new(UpdateStatus::Idle));
        let status_worker = Arc::clone(&status);
        let (command_tx, command_rx) = mpsc::channel();
        let hwnd_raw = hwnd.0 as isize;

        thread::spawn(move || {
            let current_version = env!("CARGO_PKG_VERSION").to_string();
            let mut next_auto_check = Instant::now();
            loop {
                let now = Instant::now();
                if now >= next_auto_check {
                    cleanup_previous_installer(&current_version);
                    match check_for_update(&current_version) {
                        Ok(Some(candidate)) => {
                            set_status_if_not_busy(
                                &status_worker,
                                UpdateStatus::Available(candidate),
                            );
                            post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        }
                        Ok(None) => {
                            set_status_if_not_busy(&status_worker, UpdateStatus::UpToDate);
                            post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        }
                        Err(error) => {
                            log_updater_issue(&error);
                            set_status_if_not_busy(&status_worker, UpdateStatus::Idle);
                            post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        }
                    }
                    next_auto_check = Instant::now() + UPDATE_INTERVAL;
                }

                let timeout = next_auto_check.saturating_duration_since(Instant::now());
                match command_rx.recv_timeout(timeout) {
                    Ok(UpdaterCommand::CheckNow) => {
                        set_status(&status_worker, UpdateStatus::Checking);
                        post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        match check_for_update(&current_version) {
                            Ok(Some(candidate)) => {
                                set_status(&status_worker, UpdateStatus::Available(candidate));
                            }
                            Ok(None) => {
                                set_status(&status_worker, UpdateStatus::UpToDate);
                            }
                            Err(error) => {
                                log_updater_issue(&error);
                                set_status(&status_worker, UpdateStatus::Failed(error));
                            }
                        }
                        post_update_message(hwnd_raw, WM_UPDATE_STATE);
                    }
                    Ok(UpdaterCommand::Install(candidate)) => {
                        set_status(&status_worker, UpdateStatus::Installing);
                        post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        if let Err(error) = download_and_install(&candidate, hwnd_raw) {
                            log_updater_issue(&error);
                            set_status(&status_worker, UpdateStatus::Failed(error));
                            post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        } else {
                            return;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        Self { status, command_tx }
    }

    pub fn request_check(&self) {
        let Ok(mut status) = self.status.lock() else {
            return;
        };
        if matches!(*status, UpdateStatus::Checking | UpdateStatus::Installing) {
            return;
        }
        *status = UpdateStatus::Checking;
        drop(status);
        if self.command_tx.send(UpdaterCommand::CheckNow).is_err() {
            self.set_status(UpdateStatus::Failed(
                "The update service is no longer available.".to_string(),
            ));
        }
    }

    pub fn install_from_settings(&self) {
        self.queue_install();
    }

    pub fn dismiss_update(&self) {
        if matches!(self.status().ok(), Some(UpdateStatus::Available(_))) {
            self.set_status(UpdateStatus::Idle);
        }
    }

    pub fn status(&self) -> Result<UpdateStatus, String> {
        self.status
            .lock()
            .map(|status| status.clone())
            .map_err(|_| "Update status is unavailable.".to_string())
    }

    fn queue_install(&self) {
        let Some(UpdateStatus::Available(candidate)) = self.status().ok() else {
            return;
        };
        self.set_status(UpdateStatus::Installing);
        if self
            .command_tx
            .send(UpdaterCommand::Install(candidate))
            .is_err()
        {
            self.set_status(UpdateStatus::Failed(
                "The update service is no longer available.".to_string(),
            ));
        }
    }

    fn set_status(&self, next: UpdateStatus) {
        set_status(&self.status, next);
    }
}

fn set_status(status: &Arc<Mutex<UpdateStatus>>, next: UpdateStatus) {
    if let Ok(mut status) = status.lock() {
        *status = next;
    }
}

fn set_status_if_not_busy(status: &Arc<Mutex<UpdateStatus>>, next: UpdateStatus) {
    if let Ok(mut status) = status.lock() {
        if !matches!(*status, UpdateStatus::Checking | UpdateStatus::Installing) {
            *status = next;
        }
    }
}

fn post_update_message(hwnd_raw: isize, message: u32) {
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), message, WPARAM(0), LPARAM(0));
    }
}

fn check_for_update(current_version: &str) -> Result<Option<UpdateCandidate>, String> {
    let current = Version::parse(current_version)
        .map_err(|_| "The installed app version is not valid semantic version data.".to_string())?;
    let mut releases = Vec::new();
    let mut page = 1usize;

    loop {
        let url = format!("{RELEASES_URL}?per_page={RELEASE_PAGE_SIZE}&page={page}");
        let body = match https_get_bytes(&url, Some(GITHUB_HEADERS), MAX_RELEASES_BODY, 8_000) {
            HttpGetBytesOutcome::Ok(body) => body,
            HttpGetBytesOutcome::NotFound => {
                return Err("GitHub did not return a successful release response.".to_string());
            }
            HttpGetBytesOutcome::TransientError => {
                return Err("The GitHub release check failed or timed out.".to_string());
            }
        };
        let page_releases: Vec<Value> = match serde_json::from_slice(&body) {
            Ok(releases) => releases,
            Err(_) => return Err("GitHub returned an invalid release response.".to_string()),
        };
        let page_len = page_releases.len();
        releases.extend(page_releases);
        if page_len < RELEASE_PAGE_SIZE {
            break;
        }
        page = page
            .checked_add(1)
            .ok_or_else(|| "The release page counter overflowed.".to_string())?;
    }

    match select_update_candidate(&releases, &current) {
        Some(candidate) => Ok(Some(candidate)),
        None => {
            if highest_release_version(&releases).is_some_and(|version| version > current) {
                Err("A newer release exists, but its matching installer was not found.".to_string())
            } else {
                Ok(None)
            }
        }
    }
}

fn select_update_candidate(releases: &[Value], current: &Version) -> Option<UpdateCandidate> {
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

fn download_and_install(candidate: &UpdateCandidate, hwnd_raw: isize) -> Result<(), String> {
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
        let candidate = select_update_candidate(&releases, &current).expect("newer update");
        assert_eq!(candidate.asset_name, "Kaze-Setup-v0.10.0-beta.2.exe");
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
        let candidate = select_update_candidate(&releases, &current).expect("newer update");
        assert_eq!(candidate.asset_name, "Kaze-Setup-0.2.0.exe");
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
        assert!(select_update_candidate(&releases, &current).is_none());

        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-v0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.1.0/Kaze-Setup-v0.2.0.exe"
            }]
        })];
        assert!(select_update_candidate(&releases, &current).is_none());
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
        let candidate = select_update_candidate(&releases, &current).expect("stable update");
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
