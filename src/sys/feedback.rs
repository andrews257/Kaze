use crate::config::app_data_dir;
use crate::state::FeedbackKind;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::c_void;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::ptr::{null, null_mut, NonNull};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_FEEDBACK_RESULT: u32 = WM_APP + 13;
pub const WM_FEEDBACK_REPLIES: u32 = WM_APP + 14;
pub const WM_VERSION_PING_DONE: u32 = WM_APP + 15;
pub const SEND_COOLDOWN_SECS: u64 = 60;
pub const REPORT_RETENTION_SECS: u64 = 15 * 24 * 60 * 60;
const MAX_SAVED_REPORTS: usize = 30;
// The worker accepts 20 reports per request and replies up to 2,000 UTF-16
// units each. JSON escapes can use six bytes per unit, so 64 KiB can truncate
// a valid batch of longer replies.
const MAX_REPLY_QUERY_ITEMS: usize = 20;
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_SNIPPET_CHARS: usize = 72;

const HOST: Option<&str> = option_env!("KAZE_FEEDBACK_HOST");

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FeedbackStatus {
    #[default]
    Idle,
    Sending,
    Sent,
    RateLimited,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SentReport {
    pub id: String,
    pub token: String,
    pub kind: String,
    pub snippet: String,
    pub sent_unix: u64,
    #[serde(default)]
    pub reply: Option<String>,
    #[serde(default)]
    pub replied_unix: Option<u64>,
    #[serde(default)]
    pub seen: bool,
    #[serde(default)]
    pub saved: bool,
}

impl SentReport {
    /// Identify the displayed reply even if a concurrent fetch or report
    /// submission changes the history ordering before the user acknowledges it.
    pub fn reply_key(&self) -> Option<u64> {
        let reply = self.reply.as_ref()?;
        let mut hasher = DefaultHasher::new();
        self.id.hash(&mut hasher);
        self.replied_unix.hash(&mut hasher);
        reply.hash(&mut hasher);
        Some(hasher.finish())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackStore {
    #[serde(default)]
    pub reports: Vec<SentReport>,
}

impl FeedbackStore {
    pub fn store_path() -> Option<PathBuf> {
        app_data_dir().map(|dir| dir.join("feedback.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::store_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut store: Self = serde_json::from_str(&raw).unwrap_or_default();
        if store.prune_expired(crate::sys::today::now_unix()) {
            store.save();
        }
        store.truncate_to_limit();
        store
    }

    pub fn save(&self) {
        let Some(path) = Self::store_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn record_sent(
        &mut self,
        id: String,
        token: String,
        kind: FeedbackKind,
        message: &str,
        sent_unix: u64,
    ) {
        let snippet = make_snippet(message);
        self.reports.insert(
            0,
            SentReport {
                id,
                token,
                kind: kind_slug(kind).to_string(),
                snippet,
                sent_unix,
                reply: None,
                replied_unix: None,
                seen: true,
                saved: false,
            },
        );
        self.truncate_to_limit();
    }

    pub fn prune_expired(&mut self, now_unix: u64) -> bool {
        let before = self.reports.len();
        self.reports.retain(|r| {
            r.saved || now_unix.saturating_sub(r.sent_unix) <= REPORT_RETENTION_SECS
        });
        self.reports.len() != before
    }

    pub fn toggle_save_at(&mut self, index: usize) -> bool {
        let Some(report) = self.reports.get_mut(index) else {
            return false;
        };
        report.saved = !report.saved;
        true
    }

    pub fn has_reports(&self) -> bool {
        !self.reports.is_empty()
    }

    pub fn unread_reply_index(&self) -> Option<usize> {
        self.reports.iter().enumerate()
            .filter(|(_, report)| report.reply.is_some() && !report.seen)
            .min_by_key(|(_, report)| (
                report.replied_unix.filter(|&time| time > 0).unwrap_or(report.sent_unix),
                report.sent_unix,
            ))
            .map(|(index, _)| index)
    }

    #[cfg(any(test, feature = "motion-preview"))]
    pub fn unread_reply_report(&self) -> Option<&SentReport> {
        self.unread_reply_index().map(|index| &self.reports[index])
    }

    pub fn apply_replies(&mut self, replies: &[ReportReply]) -> bool {
        let mut changed = false;
        for incoming in replies {
            if let Some(report) = self.reports.iter_mut().find(|r| r.id == incoming.id) {
                if report.replied_unix.is_some_and(|time| time > incoming.replied_at) {
                    continue;
                }
                if report.reply.as_deref() != Some(incoming.message.as_str())
                    || report.replied_unix != Some(incoming.replied_at)
                {
                    report.reply = Some(incoming.message.clone());
                    report.replied_unix = Some(incoming.replied_at);
                    report.seen = false;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn mark_reply_seen(&mut self, key: u64) -> bool {
        let Some(report) = self.reports.iter_mut().find(|report| {
            !report.seen && report.reply_key() == Some(key)
        }) else {
            return false;
        };
        report.seen = true;
        true
    }

    pub fn has_unread_reply(&self) -> bool {
        self.reports.iter().any(|r| r.reply.is_some() && !r.seen)
    }

    pub fn query_pairs(&self) -> Vec<(String, String)> {
        self.reports
            .iter()
            .filter(|r| !r.id.is_empty() && !r.token.is_empty())
            .take(MAX_SAVED_REPORTS)
            .map(|r| (r.id.clone(), r.token.clone()))
            .collect()
    }

    fn truncate_to_limit(&mut self) {
        while self.reports.len() > MAX_SAVED_REPORTS {
            if let Some(pos) = self.reports.iter().rposition(|r| !r.saved) {
                self.reports.remove(pos);
            } else {
                self.reports.pop();
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct SubmitOutcome {
    pub status: u32,
    pub retry_after_secs: u64,
    pub id: Option<String>,
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportReply {
    pub id: String,
    pub message: String,
    pub replied_at: u64,
}

pub type SubmitSlot = Arc<Mutex<Option<SubmitOutcome>>>;
pub type RepliesSlot = Arc<Mutex<Option<Vec<ReportReply>>>>;

pub fn configured() -> bool {
    HOST.is_some()
}

pub fn cooldown_remaining(cooldown_until: Option<Instant>, now: Instant) -> u64 {
    let Some(until) = cooldown_until else {
        return 0;
    };
    if until <= now {
        return 0;
    }
    let rem = until.duration_since(now);
    rem.as_secs() + u64::from(rem.subsec_nanos() > 0)
}

pub fn cooldown_instant(secs: u64) -> Instant {
    Instant::now() + Duration::from_secs(secs.clamp(1, 600))
}

fn kind_slug(kind: FeedbackKind) -> &'static str {
    match kind {
        FeedbackKind::Bug => "bug",
        FeedbackKind::Feedback => "feedback",
        FeedbackKind::Feature => "feature",
    }
}

fn make_snippet(message: &str) -> String {
    let single_line: String = message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = single_line.chars();
    let head: String = chars.by_ref().take(MAX_SNIPPET_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub fn submit(
    hwnd: HWND,
    kind: FeedbackKind,
    message: String,
    result_slot: SubmitSlot,
) -> std::io::Result<()> {
    let hwnd = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("kaze-feedback".into())
        .spawn(move || {
            let payload = json!({
                "type": kind_slug(kind),
                "message": message,
                "app_version": env!("CARGO_PKG_VERSION"),
            });
            let outcome = HOST
                .and_then(|host| post_json(host, w!("/report"), payload.to_string().as_bytes()))
                .map(|resp| {
                    let (id, token) = if resp.status == 201 {
                        parse_report_response(&resp.body)
                    } else {
                        (None, None)
                    };
                    SubmitOutcome {
                        status: resp.status,
                        retry_after_secs: resp.retry_after_secs,
                        id,
                        token,
                    }
                })
                .unwrap_or(SubmitOutcome {
                    status: 0,
                    retry_after_secs: SEND_COOLDOWN_SECS,
                    id: None,
                    token: None,
                });
            let status = outcome.status;
            if let Ok(mut slot) = result_slot.lock() {
                *slot = Some(outcome);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd as *mut c_void),
                    WM_FEEDBACK_RESULT,
                    WPARAM(status as usize),
                    LPARAM(0),
                );
            }
        })?;
    Ok(())
}

pub fn fetch_replies(
    hwnd: HWND,
    pairs: Vec<(String, String)>,
    result_slot: RepliesSlot,
) -> std::io::Result<()> {
    if pairs.is_empty() || !configured() {
        return Ok(());
    }
    let hwnd = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("kaze-feedback-replies".into())
        .spawn(move || {
            let mut replies = Vec::new();
            for batch in pairs.chunks(MAX_REPLY_QUERY_ITEMS) {
                let reports: Vec<Value> = batch.iter()
                    .map(|(id, token)| json!({ "id": id, "token": token }))
                    .collect();
                let payload = json!({ "reports": reports });
                let Some(response) = HOST.and_then(|host| {
                    post_json(host, w!("/replies"), payload.to_string().as_bytes())
                }) else {
                    break;
                };
                if response.status != 200 {
                    break;
                }
                replies.extend(parse_replies_response(&response.body));
            }
            if replies.is_empty() {
                return;
            }
            if let Ok(mut slot) = result_slot.lock() {
                *slot = Some(replies);
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd as *mut c_void),
                    WM_FEEDBACK_REPLIES,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })?;
    Ok(())
}

/// Compile-time distribution channel reported with anonymous install/update pings.
pub const DISTRIBUTION_CHANNEL: &str = if cfg!(feature = "store") {
    "microsoft_store"
} else {
    "github"
};

/// Generates a random 128-bit lowercase hex event ID for retry deduplication.
/// Uses the OS CSPRNG (`BCryptGenRandom`). Not a persistent device or user ID.
pub fn generate_ping_event_id() -> String {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0u8; 16];
    let ok = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG).is_ok() };
    if !ok {
        let nanos = crate::sys::today::now_unix();
        bytes[..8].copy_from_slice(&nanos.to_le_bytes());
        bytes[8..].copy_from_slice(&(std::process::id() as u64).to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Builds the anonymous `/ping` JSON payload if the current version has not been reported yet.
#[cfg(test)]
pub fn build_version_ping_payload(
    last_reported: Option<&str>,
    config_existed: bool,
    current_version: &str,
) -> Option<Value> {
    build_version_ping_payload_with_meta(last_reported, config_existed, current_version, None, None)
}

/// Builds the anonymous `/ping` JSON payload with optional per-event deduplication ID and channel.
pub fn build_version_ping_payload_with_meta(
    last_reported: Option<&str>,
    config_existed: bool,
    current_version: &str,
    event_id: Option<&str>,
    channel: Option<&str>,
) -> Option<Value> {
    if last_reported == Some(current_version) {
        return None;
    }
    let mut payload = match last_reported {
        Some(prev) if !prev.trim().is_empty() => json!({
            "event": "update",
            "from": prev.trim(),
            "to": current_version,
        }),
        _ if config_existed => json!({
            "event": "update",
            "from": "unknown",
            "to": current_version,
        }),
        _ => json!({
            "event": "install",
            "version": current_version,
        }),
    };
    if let Some(obj) = payload.as_object_mut() {
        if let Some(id) = event_id.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("event_id".into(), Value::String(id.to_string()));
        }
        if let Some(ch) = channel.map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("channel".into(), Value::String(ch.to_string()));
        }
    }
    Some(payload)
}

/// Sends a one-time anonymous install/update version ping on a background thread.
/// Posts `WM_VERSION_PING_DONE` to `hwnd` only when the Worker acknowledges with 2xx.
pub fn send_version_ping_if_needed(
    hwnd: HWND,
    last_reported: Option<&str>,
    config_existed: bool,
    event_id: Option<&str>,
) {
    let Some(host) = HOST else {
        return;
    };
    let current = env!("CARGO_PKG_VERSION");
    let Some(payload) = build_version_ping_payload_with_meta(
        last_reported,
        config_existed,
        current,
        event_id,
        Some(DISTRIBUTION_CHANNEL),
    ) else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    let hwnd_raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kaze-version-ping".into())
        .spawn(move || {
            let Some(resp) = post_json(host, w!("/ping"), &bytes) else {
                return;
            };
            if (200..300).contains(&resp.status) {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut c_void),
                        WM_VERSION_PING_DONE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
}

fn parse_report_response(body: &[u8]) -> (Option<String>, Option<String>) {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return (None, None);
    };
    let id = val
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let token = val
        .get("token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (id, token)
}

fn parse_replies_response(body: &[u8]) -> Vec<ReportReply> {
    let Ok(val) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let Some(items) = val.get("replies").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(Value::as_str)?.to_string();
            let message = item.get("message").and_then(Value::as_str)?.to_string();
            let replied_at = item.get("repliedAt").and_then(Value::as_u64).unwrap_or(0);
            if id.is_empty() || message.trim().is_empty() {
                return None;
            }
            Some(ReportReply {
                id,
                message,
                replied_at,
            })
        })
        .collect()
}

fn parse_retry_after(header_value: &str) -> u64 {
    header_value
        .trim()
        .parse::<u64>()
        .ok()
        .map(|s| s.clamp(1, 600))
        .unwrap_or(SEND_COOLDOWN_SECS)
}

struct HttpResponse {
    status: u32,
    retry_after_secs: u64,
    body: Vec<u8>,
}

struct InternetHandle(NonNull<c_void>);

impl Drop for InternetHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0.as_ptr());
        }
    }
}

fn post_json(host: &str, path: PCWSTR, payload: &[u8]) -> Option<HttpResponse> {
    let headers: Vec<u16> = "Content-Type: application/json\r\n"
        .encode_utf16()
        .collect();
    let size = u32::try_from(payload.len()).ok()?;
    unsafe {
        let session = InternetHandle(NonNull::new(WinHttpOpen(
            w!("Kaze Feedback"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?);
        WinHttpSetTimeouts(session.0.as_ptr(), 5000, 5000, 5000, 15000).ok()?;
        let connection = InternetHandle(NonNull::new(WinHttpConnect(
            session.0.as_ptr(),
            &HSTRING::from(host),
            443,
            0,
        ))?);
        let request = InternetHandle(NonNull::new(WinHttpOpenRequest(
            connection.0.as_ptr(),
            w!("POST"),
            path,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?);
        let request = request.0.as_ptr();
        WinHttpSetOption(
            Some(request),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(
            request,
            Some(&headers),
            Some(payload.as_ptr().cast()),
            size,
            size,
            0,
        )
        .ok()?;
        WinHttpReceiveResponse(request, null_mut()).ok()?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut status_len,
            null_mut(),
        )
        .ok()?;

        let mut retry_after_secs = SEND_COOLDOWN_SECS;
        if status == 429 {
            let mut buf = [0u16; 32];
            let mut buf_bytes = (buf.len() * 2) as u32;
            if WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_RETRY_AFTER,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast()),
                &mut buf_bytes,
                null_mut(),
            )
            .is_ok()
            {
                let len = (buf_bytes as usize / 2).min(buf.len());
                let text = String::from_utf16_lossy(&buf[..len]);
                retry_after_secs = parse_retry_after(&text);
            }
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(
                request,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            let remaining = MAX_RESPONSE_BYTES.saturating_sub(body.len());
            if read as usize > remaining {
                return None;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }

        Some(HttpResponse {
            status,
            retry_after_secs,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn cooldown_remaining_rounds_up_and_expires_at_zero() {
        let now = Instant::now();
        assert_eq!(cooldown_remaining(None, now), 0);
        assert_eq!(cooldown_remaining(Some(now), now), 0);
        assert_eq!(
            cooldown_remaining(Some(now - Duration::from_secs(5)), now),
            0
        );
        assert_eq!(
            cooldown_remaining(Some(now + Duration::from_millis(1200)), now),
            2
        );
        assert_eq!(
            cooldown_remaining(Some(now + Duration::from_secs(60)), now),
            60
        );
    }

    #[test]
    fn store_bounds_saved_reports_and_tracks_unread_replies() {
        let mut store = FeedbackStore::default();
        for i in 0..35 {
            store.record_sent(
                format!("0000-{i:04}"),
                "tok".repeat(20),
                FeedbackKind::Bug,
                &format!("Report number {i}"),
                1000 + i as u64,
            );
        }
        assert_eq!(store.reports.len(), MAX_SAVED_REPORTS);
        assert_eq!(store.reports[0].id, "0000-0034");
        assert!(!store.has_unread_reply());

        let changed = store.apply_replies(&[
            ReportReply {
                id: "0000-0034".into(),
                message: "Fixed in v0.3.1!".into(),
                replied_at: 2000,
            },
            ReportReply {
                id: "ffff-ffff".into(),
                message: "Should be ignored".into(),
                replied_at: 2001,
            },
        ]);
        assert!(changed);
        assert!(store.has_unread_reply());
        assert_eq!(
            store.unread_reply_report().map(|r| r.id.as_str()),
            Some("0000-0034")
        );
        assert_eq!(store.reports[0].reply.as_deref(), Some("Fixed in v0.3.1!"));

        assert!(store.mark_reply_seen(store.reports[0].reply_key().unwrap()));
        assert!(!store.has_unread_reply());
    }

    #[test]
    fn unread_replies_are_acknowledged_in_reply_timestamp_order() {
        let mut store = FeedbackStore::default();
        for i in 1..=3 {
            store.record_sent(format!("0000-{i:04}"), "a".repeat(64), FeedbackKind::Bug,
                "Example report", i);
        }
        // Report order and reply order deliberately differ.
        store.apply_replies(&[
            ReportReply { id: "0000-0003".into(), message: "Last".into(), replied_at: 300 },
            ReportReply { id: "0000-0002".into(), message: "First".into(), replied_at: 100 },
            ReportReply { id: "0000-0001".into(), message: "Second".into(), replied_at: 200 },
        ]);
        for expected in ["First", "Second", "Last"] {
            let report = store.unread_reply_report().unwrap();
            assert_eq!(report.reply.as_deref(), Some(expected));
            assert!(store.mark_reply_seen(report.reply_key().unwrap()));
        }
        assert!(!store.has_unread_reply());
    }

    #[test]
    fn stale_acknowledgement_cannot_dismiss_a_newer_reply() {
        let mut store = FeedbackStore::default();
        store.record_sent("0000-0001".into(), "a".repeat(64), FeedbackKind::Bug, "Example", 1);
        let original = ReportReply { id: "0000-0001".into(), message: "Thanks".into(), replied_at: 100 };
        store.apply_replies(&[original.clone()]);
        let old_key = store.unread_reply_report().unwrap().reply_key().unwrap();
        let updated = ReportReply { replied_at: 200, ..original.clone() };
        assert!(store.apply_replies(&[updated]));
        assert!(!store.apply_replies(&[original]));
        assert!(!store.mark_reply_seen(old_key));
        assert!(store.has_unread_reply());
    }

    #[test]
    fn maximum_reply_batch_fits_response_limit() {
        let message = "\u{0001}".repeat(2000);
        let replies: Vec<Value> = (0..MAX_REPLY_QUERY_ITEMS).map(|i| {
            json!({"id": format!("0000-{i:04}"), "message": message, "repliedAt": i})
        }).collect();
        let body = serde_json::to_vec(&json!({"replies": replies})).unwrap();
        assert!(body.len() > 64 * 1024);
        assert!(body.len() < MAX_RESPONSE_BYTES);
        assert_eq!(parse_replies_response(&body).len(), MAX_REPLY_QUERY_ITEMS);
    }

    #[test]
    fn prune_expired_deletes_old_unsaved_reports_but_keeps_saved() {
        let mut store = FeedbackStore::default();
        store.record_sent(
            "0000-0001".into(),
            "a".repeat(64),
            FeedbackKind::Bug,
            "Old unsaved",
            100,
        );
        store.record_sent(
            "0000-0002".into(),
            "b".repeat(64),
            FeedbackKind::Feature,
            "Old saved",
            100,
        );
        assert!(store.toggle_save_at(0));
        let after_16_days = 100 + REPORT_RETENTION_SECS + 1;
        assert!(store.prune_expired(after_16_days));
        assert_eq!(store.reports.len(), 1);
        assert_eq!(store.reports[0].id, "0000-0002");
    }

    #[test]
    fn parses_report_replies_and_retry_after() {
        let (id, token) =
            parse_report_response(br#"{"id":"8f3a-c912","token":"abc123"}"#);
        assert_eq!(id.as_deref(), Some("8f3a-c912"));
        assert_eq!(token.as_deref(), Some("abc123"));

        let replies = parse_replies_response(
            br#"{"replies":[{"id":"8f3a-c912","message":"Thanks!","repliedAt":1234},{"id":"","message":"bad"}]}"#,
        );
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].id, "8f3a-c912");
        assert_eq!(replies[0].message, "Thanks!");
        assert_eq!(replies[0].replied_at, 1234);

        assert_eq!(parse_retry_after("45"), 45);
        assert_eq!(parse_retry_after("9999"), 600);
        assert_eq!(parse_retry_after("invalid"), SEND_COOLDOWN_SECS);
    }

    #[test]
    fn builds_anonymous_version_ping_payload_once_per_version() {
        assert_eq!(
            build_version_ping_payload(None, false, "0.3.1"),
            Some(json!({ "event": "install", "version": "0.3.1" }))
        );
        assert_eq!(
            build_version_ping_payload(None, true, "0.3.1"),
            Some(json!({ "event": "update", "from": "unknown", "to": "0.3.1" }))
        );
        assert_eq!(
            build_version_ping_payload(Some("0.3.0"), true, "0.3.1"),
            Some(json!({ "event": "update", "from": "0.3.0", "to": "0.3.1" }))
        );
        assert_eq!(build_version_ping_payload(Some("0.3.1"), true, "0.3.1"), None);
    }

    #[test]
    fn builds_v2_version_ping_payload_with_event_id_and_channel() {
        let id = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        assert_eq!(
            build_version_ping_payload_with_meta(None, false, "0.4.0", Some(id), Some("github")),
            Some(json!({
                "event": "install",
                "version": "0.4.0",
                "event_id": id,
                "channel": "github",
            }))
        );
        assert_eq!(
            build_version_ping_payload_with_meta(
                Some("0.3.3"),
                true,
                "0.4.0",
                Some(id),
                Some("microsoft_store"),
            ),
            Some(json!({
                "event": "update",
                "from": "0.3.3",
                "to": "0.4.0",
                "event_id": id,
                "channel": "microsoft_store",
            }))
        );
        assert_eq!(
            build_version_ping_payload_with_meta(Some("0.4.0"), true, "0.4.0", Some(id), Some("github")),
            None
        );
        let generated = generate_ping_event_id();
        assert_eq!(generated.len(), 32);
        assert!(generated.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
