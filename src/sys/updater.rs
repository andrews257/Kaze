#[cfg(not(feature = "store"))]
use crate::sys::today::{https_get_bytes, HttpGetBytesOutcome};
use semver::Version;
#[cfg(not(feature = "store"))]
use serde_json::Value;
#[cfg(not(feature = "store"))]
use std::fs::{self, OpenOptions};
#[cfg(not(feature = "store"))]
use std::io::Write;
#[cfg(not(feature = "store"))]
use std::path::PathBuf;
#[cfg(not(feature = "store"))]
use std::process::{Command, Stdio};
#[cfg(not(feature = "store"))]
use std::sync::{mpsc, Arc, Mutex};
#[cfg(not(feature = "store"))]
use std::thread;
#[cfg(not(feature = "store"))]
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
#[cfg(not(feature = "store"))]
use windows::Win32::Foundation::{LPARAM, WPARAM};
#[cfg(not(feature = "store"))]
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE,
    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
};
#[cfg(not(feature = "store"))]
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const WM_UPDATE_STATE: u32 = WM_APP + 5;

#[cfg(not(feature = "store"))]
const RELEASES_URL: &str = "https://api.github.com/repos/andrews257/Kaze/releases";
#[cfg(not(feature = "store"))]
const ASSET_URL_PREFIX: &str = "https://github.com/andrews257/Kaze/releases/download/";
#[cfg(not(feature = "store"))]
const RELEASE_PAGE_SIZE: usize = 100;
#[cfg(not(feature = "store"))]
const MAX_RELEASES_BODY: usize = 8 * 1024 * 1024;
#[cfg(not(feature = "store"))]
const MAX_CHECKSUM_BYTES: usize = 4 * 1024;
#[cfg(not(feature = "store"))]
const MAX_INSTALLER_BYTES: usize = 100 * 1024 * 1024;
#[cfg(not(feature = "store"))]
const UPDATE_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
#[cfg(not(feature = "store"))]
const DOWNLOAD_RETRY_DELAY: Duration = Duration::from_millis(800);
#[cfg(not(feature = "store"))]
const GITHUB_HEADERS: &str =
    "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";
#[cfg(not(feature = "store"))]
const ASSET_HEADERS: &str = "Accept: application/octet-stream\r\n";

#[cfg(feature = "store")]
pub struct UpdateService;

#[cfg(feature = "store")]
impl UpdateService {
    pub fn start(_hwnd: HWND, _auto_checks_enabled: bool) -> Self {
        Self
    }

    pub fn set_auto_checks(&self, _enabled: bool) {}

    pub fn request_check(&self) {}

    pub fn install_from_settings(&self) {}

    pub fn dismiss_update(&self) {}

    pub fn status(&self) -> Result<UpdateStatus, String> {
        Ok(UpdateStatus::Idle)
    }
}

#[derive(Debug, Clone)]
pub struct UpdateCandidate {
    pub version: Version,
    #[allow(dead_code)]
    pub asset_name: String,
    pub prerelease: bool,
    #[cfg(not(feature = "store"))]
    asset_url: String,
    #[cfg(not(feature = "store"))]
    checksum_url: String,
}

#[derive(Debug, Clone)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateCandidate),
    Installing,
    InstallFailed {
        candidate: UpdateCandidate,
        message: String,
        corrupted: bool,
    },
    Failed(String),
}

#[cfg(not(feature = "store"))]
enum UpdaterCommand {
    CheckNow,
    Install(UpdateCandidate),
    SetAutoChecks(bool),
}

#[cfg(not(feature = "store"))]
pub struct UpdateService {
    status: Arc<Mutex<UpdateStatus>>,
    command_tx: mpsc::Sender<UpdaterCommand>,
}

#[cfg(not(feature = "store"))]
impl UpdateService {
    pub fn start(hwnd: HWND, auto_checks_enabled: bool) -> Self {
        let status = Arc::new(Mutex::new(UpdateStatus::Idle));
        let status_worker = Arc::clone(&status);
        let (command_tx, command_rx) = mpsc::channel();
        let hwnd_raw = hwnd.0 as isize;

        thread::spawn(move || {
            let current_version = env!("CARGO_PKG_VERSION").to_string();
            let mut auto_checks = auto_checks_enabled;
            let mut next_auto_check = Instant::now();
            loop {
                let now = Instant::now();
                if auto_checks && now >= next_auto_check {
                    cleanup_previous_installer(&current_version);
                    match check_for_update(&current_version, false) {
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

                let command = if auto_checks {
                    let timeout = next_auto_check.saturating_duration_since(Instant::now());
                    match command_rx.recv_timeout(timeout) {
                        Ok(cmd) => cmd,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                } else {
                    match command_rx.recv() {
                        Ok(cmd) => cmd,
                        Err(_) => return,
                    }
                };
                match command {
                    UpdaterCommand::CheckNow => {
                        set_status(&status_worker, UpdateStatus::Checking);
                        post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        match check_for_update(&current_version, true) {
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
                    UpdaterCommand::Install(candidate) => {
                        set_status(&status_worker, UpdateStatus::Installing);
                        post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        if let Err((message, corrupted)) =
                            download_and_install(&candidate, hwnd_raw)
                        {
                            log_updater_issue(&message);
                            set_status(
                                &status_worker,
                                UpdateStatus::InstallFailed {
                                    candidate,
                                    message,
                                    corrupted,
                                },
                            );
                            post_update_message(hwnd_raw, WM_UPDATE_STATE);
                        } else {
                            return;
                        }
                    }
                    UpdaterCommand::SetAutoChecks(enabled) => {
                        if enabled && !auto_checks {
                            next_auto_check = Instant::now() + UPDATE_INTERVAL;
                        }
                        auto_checks = enabled;
                    }
                }
            }
        });

        Self { status, command_tx }
    }

    pub fn set_auto_checks(&self, enabled: bool) {
        let _ = self.command_tx.send(UpdaterCommand::SetAutoChecks(enabled));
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
        if matches!(
            self.status().ok(),
            Some(UpdateStatus::Available(_) | UpdateStatus::InstallFailed { .. })
        ) {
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
        let candidate = match self.status().ok() {
            Some(UpdateStatus::Available(candidate))
            | Some(UpdateStatus::InstallFailed { candidate, .. }) => candidate,
            _ => return,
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

#[cfg(not(feature = "store"))]
fn set_status(status: &Arc<Mutex<UpdateStatus>>, next: UpdateStatus) {
    if let Ok(mut status) = status.lock() {
        *status = next;
    }
}

#[cfg(not(feature = "store"))]
fn set_status_if_not_busy(status: &Arc<Mutex<UpdateStatus>>, next: UpdateStatus) {
    if let Ok(mut status) = status.lock() {
        if !matches!(*status, UpdateStatus::Checking | UpdateStatus::Installing) {
            *status = next;
        }
    }
}

#[cfg(not(feature = "store"))]
fn post_update_message(hwnd_raw: isize, message: u32) {
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), message, WPARAM(0), LPARAM(0));
    }
}

#[cfg(not(feature = "store"))]
fn check_for_update(
    current_version: &str,
    include_prereleases: bool,
) -> Result<Option<UpdateCandidate>, String> {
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

    match select_update_candidate(&releases, &current, include_prereleases) {
        Some(candidate) => Ok(Some(candidate)),
        None => {
            if highest_release_version(&releases, include_prereleases)
                .is_some_and(|version| version > current)
            {
                Err(
                    "A newer release exists, but its installer or SHA-256 checksum file was not found."
                        .to_string(),
                )
            } else {
                Ok(None)
            }
        }
    }
}

#[cfg(not(feature = "store"))]
fn select_update_candidate(
    releases: &[Value],
    current: &Version,
    include_prereleases: bool,
) -> Option<UpdateCandidate> {
    let (version, tag, prerelease, release) = highest_release(releases, include_prereleases)?;
    if version <= *current {
        return None;
    }

    let asset_name = format!("Kaze-Setup-{tag}.exe");
    let checksum_asset_name = format!("{asset_name}.sha256");
    let assets = release.get("assets")?.as_array()?;
    let release_url_prefix = format!("{ASSET_URL_PREFIX}{tag}/");
    let asset_url = find_trusted_asset_url(assets, &asset_name, &release_url_prefix)?;
    let checksum_url = find_trusted_asset_url(assets, &checksum_asset_name, &release_url_prefix)?;

    Some(UpdateCandidate {
        version,
        asset_name,
        prerelease,
        asset_url,
        checksum_url,
    })
}

#[cfg(not(feature = "store"))]
fn find_trusted_asset_url(assets: &[Value], name: &str, prefix: &str) -> Option<String> {
    let url = assets
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(name))?
        .get("browser_download_url")
        .and_then(Value::as_str)?
        .to_string();
    if !url.starts_with(prefix) || !url.ends_with(&format!("/{name}")) {
        return None;
    }
    Some(url)
}

#[cfg(not(feature = "store"))]
fn highest_release(
    releases: &[Value],
    include_prereleases: bool,
) -> Option<(Version, String, bool, &Value)> {
    let mut highest: Option<(Version, String, bool, &Value)> = None;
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
        let is_prerelease =
            release.get("prerelease").and_then(Value::as_bool) == Some(true)
                || !version.pre.is_empty();
        if is_prerelease && !include_prereleases {
            continue;
        }
        if highest
            .as_ref()
            .map_or(true, |(current, _, _, _)| version > *current)
        {
            highest = Some((version, tag.to_string(), is_prerelease, release));
        }
    }
    highest
}

#[cfg(not(feature = "store"))]
fn highest_release_version(releases: &[Value], include_prereleases: bool) -> Option<Version> {
    highest_release(releases, include_prereleases).map(|(version, _, _, _)| version)
}

#[cfg(not(feature = "store"))]
fn parse_tag_version(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

#[cfg(not(feature = "store"))]
fn download_with_retry(
    url: &str,
    headers: Option<&str>,
    max_bytes: usize,
    timeout_ms: u32,
) -> HttpGetBytesOutcome {
    let first = https_get_bytes(url, headers, max_bytes, timeout_ms);
    if matches!(first, HttpGetBytesOutcome::TransientError) {
        thread::sleep(DOWNLOAD_RETRY_DELAY);
        https_get_bytes(url, headers, max_bytes, timeout_ms)
    } else {
        first
    }
}

#[cfg(not(feature = "store"))]
fn parse_sha256_file(bytes: &[u8], expected_asset_name: &str) -> Option<[u8; 32]> {
    let text = std::str::from_utf8(bytes).ok()?;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut parts = line.split_whitespace();
    let hex = parts.next()?;
    if let Some(filename) = parts.next() {
        let filename = filename.trim_start_matches('*');
        if filename != expected_asset_name {
            return None;
        }
    }
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut digest = [0u8; 32];
    for (i, slot) in digest.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(digest)
}

#[cfg(not(feature = "store"))]
fn sha256_bytes(data: &[u8]) -> Result<[u8; 32], String> {
    let mut algorithm = BCRYPT_ALG_HANDLE::default();
    let mut digest = [0u8; 32];
    unsafe {
        let status = BCryptOpenAlgorithmProvider(
            &mut algorithm,
            BCRYPT_SHA256_ALGORITHM,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        );
        if status.is_err() {
            return Err("Could not initialize Windows SHA-256 verification.".to_string());
        }
        let hash_status = BCryptHash(algorithm, None, data, &mut digest);
        let _ = BCryptCloseAlgorithmProvider(algorithm, 0);
        if hash_status.is_err() {
            return Err("Could not compute the installer SHA-256 checksum.".to_string());
        }
    }
    Ok(digest)
}

#[cfg(not(feature = "store"))]
fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(not(feature = "store"))]
fn remove_staged_installer(asset_name: &str) {
    let temp_dir = std::env::temp_dir();
    let _ = fs::remove_file(temp_dir.join(format!("{asset_name}.download")));
    let _ = fs::remove_file(temp_dir.join(asset_name));
}

#[cfg(not(feature = "store"))]
fn download_and_install(
    candidate: &UpdateCandidate,
    hwnd_raw: isize,
) -> Result<(), (String, bool)> {
    let checksum_body = match download_with_retry(
        &candidate.checksum_url,
        Some(ASSET_HEADERS),
        MAX_CHECKSUM_BYTES,
        15_000,
    ) {
        HttpGetBytesOutcome::Ok(body) => body,
        HttpGetBytesOutcome::NotFound => {
            return Err((
                "The release checksum file could not be downloaded. Try again later.".to_string(),
                false,
            ));
        }
        HttpGetBytesOutcome::TransientError => {
            return Err((
                "Could not reach GitHub to verify the update. Check your internet connection and try again."
                    .to_string(),
                false,
            ));
        }
    };
    let expected_digest = parse_sha256_file(&checksum_body, &candidate.asset_name).ok_or_else(
        || {
            (
                "The release checksum file could not be read. Try downloading again.".to_string(),
                true,
            )
        },
    )?;

    let body = match download_with_retry(
        &candidate.asset_url,
        Some(ASSET_HEADERS),
        MAX_INSTALLER_BYTES,
        60_000,
    ) {
        HttpGetBytesOutcome::Ok(body) => body,
        HttpGetBytesOutcome::NotFound => {
            return Err((
                "The release installer could not be downloaded.".to_string(),
                false,
            ));
        }
        HttpGetBytesOutcome::TransientError => {
            return Err((
                "The release installer download failed or timed out. Check your internet connection and try again."
                    .to_string(),
                false,
            ));
        }
    };
    if body.len() < 2 || !body.starts_with(b"MZ") {
        remove_staged_installer(&candidate.asset_name);
        return Err((
            "The downloaded file is not a valid Windows installer. It may be corrupted."
                .to_string(),
            true,
        ));
    }

    let actual_digest = sha256_bytes(&body).map_err(|error| (error, false))?;
    if !constant_time_eq(&actual_digest, &expected_digest) {
        remove_staged_installer(&candidate.asset_name);
        return Err((
            "The downloaded installer is corrupted or failed SHA-256 verification. Download a fresh copy to try again."
                .to_string(),
            true,
        ));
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
            .map_err(|_| ("Could not stage the downloaded installer.".to_string(), false))?;
        if file
            .write_all(&body)
            .and_then(|_| file.sync_all())
            .is_err()
        {
            drop(file);
            let _ = fs::remove_file(&partial_path);
            return Err(("Could not write the downloaded installer.".to_string(), false));
        }
    }
    let _ = fs::remove_file(&installer_path);
    if fs::rename(&partial_path, &installer_path).is_err() {
        let _ = fs::remove_file(&partial_path);
        return Err((
            "Could not prepare the downloaded installer.".to_string(),
            false,
        ));
    }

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
        .map_err(|_| ("Could not launch the downloaded installer.".to_string(), false))?;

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

#[cfg(not(feature = "store"))]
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

#[cfg(not(feature = "store"))]
fn log_updater_issue(message: &str) {
    let log_path = std::env::temp_dir().join("Kaze-Updater.log");
    if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(log_path) {
        let timestamp = crate::sys::today::now_unix();
        let _ = writeln!(log, "{timestamp}: {message}");
    }
}

#[cfg(all(test, not(feature = "store")))]
mod tests {
    use super::{
        constant_time_eq, parse_sha256_file, parse_tag_version, select_update_candidate,
        sha256_bytes, Version,
    };
    use serde_json::{json, Value};

    fn release_with_checksum(tag: &str) -> Value {
        let exe = format!("Kaze-Setup-{tag}.exe");
        let sha = format!("{exe}.sha256");
        json!({
            "draft": false,
            "tag_name": tag,
            "assets": [
                {
                    "name": exe,
                    "browser_download_url": format!("https://github.com/andrews257/Kaze/releases/download/{tag}/{exe}")
                },
                {
                    "name": sha,
                    "browser_download_url": format!("https://github.com/andrews257/Kaze/releases/download/{tag}/{sha}")
                }
            ]
        })
    }

    #[test]
    fn selects_highest_semver_not_first_published_release() {
        let releases = vec![
            release_with_checksum("v0.9.0"),
            release_with_checksum("v0.10.0-beta.2"),
        ];
        let current = Version::parse("0.8.0").unwrap();
        let candidate = select_update_candidate(&releases, &current, true).expect("newer update");
        assert_eq!(candidate.asset_name, "Kaze-Setup-v0.10.0-beta.2.exe");
        assert!(candidate.prerelease);

        let stable_only =
            select_update_candidate(&releases, &current, false).expect("stable update");
        assert_eq!(stable_only.asset_name, "Kaze-Setup-v0.9.0.exe");
        assert!(!stable_only.prerelease);
    }

    #[test]
    fn stable_release_outranks_an_older_prerelease_and_drafts_are_ignored() {
        let releases = vec![
            json!({
                "draft": true,
                "tag_name": "v9.0.0",
                "assets": []
            }),
            release_with_checksum("v0.2.0-beta"),
            release_with_checksum("0.2.0"),
        ];
        let current = Version::parse("0.1.0").unwrap();
        let candidate = select_update_candidate(&releases, &current, true).expect("newer update");
        assert_eq!(candidate.asset_name, "Kaze-Setup-0.2.0.exe");
        assert!(!candidate.prerelease);
    }

    #[test]
    fn requires_exact_tag_based_installer_name_checksum_and_trusted_release_url() {
        let current = Version::parse("0.1.0").unwrap();
        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0/Kaze-Setup-0.2.0.exe"
            }]
        })];
        assert!(select_update_candidate(&releases, &current, true).is_none());

        let releases = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-v0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.1.0/Kaze-Setup-v0.2.0.exe"
            }]
        })];
        assert!(select_update_candidate(&releases, &current, true).is_none());

        let missing_checksum = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [{
                "name": "Kaze-Setup-v0.2.0.exe",
                "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0/Kaze-Setup-v0.2.0.exe"
            }]
        })];
        assert!(select_update_candidate(&missing_checksum, &current, true).is_none());

        let untrusted_checksum = vec![json!({
            "draft": false,
            "tag_name": "v0.2.0",
            "assets": [
                {
                    "name": "Kaze-Setup-v0.2.0.exe",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.2.0/Kaze-Setup-v0.2.0.exe"
                },
                {
                    "name": "Kaze-Setup-v0.2.0.exe.sha256",
                    "browser_download_url": "https://github.com/andrews257/Kaze/releases/download/v0.1.0/Kaze-Setup-v0.2.0.exe.sha256"
                }
            ]
        })];
        assert!(select_update_candidate(&untrusted_checksum, &current, true).is_none());
    }

    #[test]
    fn stable_update_is_newer_than_an_older_prerelease() {
        let releases = vec![release_with_checksum("v0.2.0")];
        let current = Version::parse("0.1.0-beta").unwrap();
        let candidate = select_update_candidate(&releases, &current, false).expect("stable update");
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

    #[test]
    fn parses_valid_sha256_formats_and_rejects_bad_entries() {
        let expected_hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let expected = sha256_bytes(b"abc").expect("sha256 of abc");
        let name = "Kaze-Setup-v0.3.0.exe";

        assert_eq!(
            parse_sha256_file(format!("{expected_hex}  {name}\n").as_bytes(), name),
            Some(expected)
        );
        assert_eq!(
            parse_sha256_file(
                format!("{} *{name}\r\n", expected_hex.to_uppercase()).as_bytes(),
                name
            ),
            Some(expected)
        );
        assert_eq!(parse_sha256_file(expected_hex.as_bytes(), name), Some(expected));
        assert!(parse_sha256_file(format!("{expected_hex}  other.exe").as_bytes(), name).is_none());
        assert!(parse_sha256_file(b"not-a-hash  Kaze-Setup-v0.3.0.exe", name).is_none());
        assert!(parse_sha256_file(b"", name).is_none());
    }

    #[test]
    fn sha256_matches_standard_vectors_and_detects_mismatch() {
        let empty = sha256_bytes(b"").expect("sha256 empty");
        let expected_empty = [
            0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
            0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
            0x78, 0x52, 0xb8, 0x55,
        ];
        assert!(constant_time_eq(&empty, &expected_empty));

        let mut tampered = expected_empty;
        tampered[31] ^= 1;
        assert!(!constant_time_eq(&empty, &tampered));
    }
}
