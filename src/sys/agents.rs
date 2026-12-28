use crate::state::{LiveItemState, LiveSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_EVENT_LOG_BYTES: u64 = 512 * 1024;
const MAX_TAIL_BYTES: u64 = 256 * 1024;
const MAX_SESSION_HISTORY: usize = 60;
const APPROVAL_WAIT_SECS: u64 = 45;
const ACTIVE_WINDOW_SECS: u64 = 120;
const FIVE_HOURS_SECS: u64 = 5 * 3600;
const SEVEN_DAYS_SECS: u64 = 7 * 24 * 3600;
const THIRTY_DAYS_SECS: u64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RateLimitWindow {
    pub label: String,
    pub used_percent: f32,
    pub resets_at_unix: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentUsageSnapshot {
    pub source: String,
    pub tokens_5h: u64,
    pub tokens_7d: u64,
    pub active_sessions: usize,
    #[serde(default)]
    pub primary_limit: Option<RateLimitWindow>,
    #[serde(default)]
    pub secondary_limit: Option<RateLimitWindow>,
}

/// Formats a Unix reset timestamp into a concise countdown string.
pub fn format_reset_countdown(resets_at_unix: u64, now_unix: u64) -> String {
    if resets_at_unix <= now_unix {
        return "Resetting".to_string();
    }
    let rem = resets_at_unix - now_unix;
    let mins = rem / 60;
    if mins < 1 {
        "<1m".to_string()
    } else if mins < 60 {
        format!("{mins}m")
    } else if mins < 24 * 60 {
        format!("{}h {:02}m", mins / 60, mins % 60)
    } else {
        format!("{}d {}h", mins / (24 * 60), (mins % (24 * 60)) / 60)
    }
}

pub fn format_tokens_compact(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSessionRecord {
    pub id: String,
    pub name: String,
    pub source: String,
    pub surface: String,
    pub state: String,
    pub detail: String,
    pub tokens: u64,
    pub started_unix: u64,
    pub updated_unix: u64,
    #[serde(default)]
    pub target_hwnd: Option<isize>,
}

#[derive(Debug, Clone)]
pub struct DiscoveredAgentHint {
    pub id: String,
    pub source: LiveSource,
    pub state: LiveItemState,
    pub title: String,
    pub detail: String,
    pub tokens: u64,
    pub target_hwnd: Option<isize>,
    pub hook_id: String,
    pub observed_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct AgentDiscoverySnapshot {
    pub hints: Vec<DiscoveredAgentHint>,
    pub usage: Vec<AgentUsageSnapshot>,
    pub verified_sources: HashSet<String>,
    pub completed_sessions: HashMap<String, u64>,
    pub native_sessions: HashSet<String>,
    pub native_sources: HashSet<LiveSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookEventLogEntry {
    pub ts_unix: u64,
    pub source: String,
    pub event: String,
    pub detail: String,
    #[serde(default)]
    pub activity_id: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub ts_ms: u64,
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn kaze_data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("Kaze"))
}

fn event_log_path() -> Option<PathBuf> {
    Some(kaze_data_dir()?.join("agent_events.jsonl"))
}

fn session_history_path() -> Option<PathBuf> {
    Some(kaze_data_dir()?.join("agent_sessions.json"))
}

/// Approval transport diagnostics contain no prompts, arguments or permission decisions.
pub fn log_approval_transport(stage: &str, error: Option<i32>) {
    let Some(path) = kaze_data_dir().map(|dir| dir.join("approval_transport.jsonl")) else { return; };
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 128 * 1024) {
        let _ = std::fs::rename(&path, path.with_extension("previous.jsonl"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", serde_json::json!({"ts_ms": now_unix_ms(), "stage": stage, "os_error": error}));
    }
}

pub fn source_key(source: LiveSource) -> &'static str {
    match source {
        LiveSource::Antigravity => "antigravity",
        LiveSource::Claude => "claude",
        LiveSource::Codex => "codex",
        LiveSource::Cursor => "cursor",
        LiveSource::Gemini => "gemini",
        LiveSource::Copilot => "copilot",
        LiveSource::Windsurf => "windsurf",
        LiveSource::Terminal => "terminal",
        LiveSource::System => "system",
        LiveSource::Custom => "custom",
    }
}

pub fn hook_activity_id(source: LiveSource, session: Option<&str>) -> String {
    let source = source_key(source);
    if let Some(session) = session {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        session.hash(&mut hash);
        format!("hook:{source}:{:016x}", hash.finish())
    } else {
        format!("hook:{source}:default")
    }
}

pub fn hook_session_id(id: &str) -> &str {
    if id.starts_with("hook:") { id.split_once(":approval:").map_or(id, |(session, _)| session) } else { id }
}

/// Reads the most recent recorded hook timestamp (Unix seconds) per agent source.
pub fn last_hook_timestamps() -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let Some(path) = event_log_path() else {
        return map;
    };
    let Ok(raw) = read_tail_string(&path, MAX_TAIL_BYTES) else {
        return map;
    };
    for line in raw.lines().rev() {
        if let Ok(entry) = serde_json::from_str::<HookEventLogEntry>(line.trim()) {
            map.entry(entry.source).or_insert(entry.ts_unix);
        }
    }
    map
}

/// Generates a deterministic, short, readable session label (AgentPulse-style).
pub fn readable_session_name(id: &str) -> String {
    const ADJ: &[&str] = &[
        "amber", "brisk", "calm", "clear", "crisp", "drift", "ember", "frost", "keen", "lucid",
        "mist", "nova", "quiet", "rapid", "slate", "swift",
    ];
    const NOUN: &[&str] = &[
        "brook", "cedar", "cloud", "comet", "crest", "falcon", "finch", "grove", "heron", "larch",
        "otter", "owl", "pine", "river", "robin", "spark",
    ];
    let mut hash: u64 = 14695981039346656037;
    for b in id.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    let a = ADJ[(hash as usize) % ADJ.len()];
    let n = NOUN[((hash >> 16) as usize) % NOUN.len()];
    format!("{a}-{n}")
}

/// Appends a captured hook event to the durable local JSONL buffer (Agent Monitor-style).
/// Fail-open: errors are silently ignored so agent hooks never hang or fail.
pub fn append_hook_event_log(source: &str, event: &str, detail: &str, activity_id: &str, state: LiveItemState) {
    let Some(path) = event_log_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Keep the log bounded by rotating/trimming when it exceeds MAX_EVENT_LOG_BYTES.
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_EVENT_LOG_BYTES {
            if let Ok(existing) = std::fs::read_to_string(&path) {
                let lines: Vec<&str> = existing.lines().collect();
                let keep_from = lines.len().saturating_sub(250);
                let trimmed = lines[keep_from..].join("\n");
                let _ = std::fs::write(&path, format!("{trimmed}\n"));
            }
        }
    }
    let entry = HookEventLogEntry {
        ts_unix: now_unix(),
        source: source.to_string(),
        event: event.to_string(),
        detail: detail.to_string(),
        activity_id: Some(activity_id.to_string()),
        state: Some(format!("{state:?}").to_ascii_lowercase()),
        ts_ms: now_unix_ms(),
    };
    if let Ok(line) = serde_json::to_string(&entry) {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Reads the most recent captured hook events (newest first).
pub fn read_recent_hook_events(limit: usize) -> Vec<HookEventLogEntry> {
    let Some(path) = event_log_path() else {
        return Vec::new();
    };
    let Ok(raw) = read_tail_string(&path, MAX_TAIL_BYTES) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines().rev() {
        if let Ok(entry) = serde_json::from_str::<HookEventLogEntry>(line.trim()) {
            out.push(entry);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

pub fn load_session_history() -> Vec<AgentSessionRecord> {
    let Some(path) = session_history_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn record_session_update(
    id: &str,
    source: LiveSource,
    surface: &str,
    state: LiveItemState,
    detail: &str,
    tokens: u64,
    target_hwnd: Option<isize>,
) {
    let Some(path) = session_history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let ts = now_unix();
    let state_str = match state {
        LiveItemState::Working => "working",
        LiveItemState::Waiting => "waiting",
        LiveItemState::Done => "done",
        LiveItemState::Error => "error",
        LiveItemState::Info => "info",
    };
    let mut records = load_session_history();
    if let Some(existing) = records.iter_mut().find(|r| r.id == id) {
        existing.state = state_str.to_string();
        existing.detail = detail.to_string();
        existing.tokens = existing.tokens.max(tokens);
        existing.updated_unix = ts;
        if target_hwnd.is_some() {
            existing.target_hwnd = target_hwnd;
        }
        if !surface.is_empty() {
            existing.surface = surface.to_string();
        }
    } else {
        records.push(AgentSessionRecord {
            id: id.to_string(),
            name: readable_session_name(id),
            source: source_key(source).to_string(),
            surface: surface.to_string(),
            state: state_str.to_string(),
            detail: detail.to_string(),
            tokens,
            started_unix: ts,
            updated_unix: ts,
            target_hwnd,
        });
    }
    records.sort_by(|a, b| b.updated_unix.cmp(&a.updated_unix));
    records.truncate(MAX_SESSION_HISTORY);
    if let Ok(json) = serde_json::to_string_pretty(&records) {
        let _ = std::fs::write(&path, json);
    }
}

fn read_tail_string(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE so live agent logs never fail with OS error 32.
        opts.share_mode(0x01 | 0x02 | 0x04);
    }
    let mut f = opts.open(path)?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    f.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn classify_process_name(name_lower: &str) -> Option<(LiveSource, &'static str)> {
    if name_lower.contains("antigravity") {
        Some((LiveSource::Antigravity, "Desktop"))
    } else if name_lower.contains("claude") {
        let surf = if name_lower == "claude.exe" { "CLI / App" } else { "Desktop" };
        Some((LiveSource::Claude, surf))
    } else if name_lower.contains("codex") {
        let surf = if name_lower.contains("computer-use") {
            "ChatGPT App"
        } else {
            "CLI / App"
        };
        Some((LiveSource::Codex, surf))
    } else if name_lower.contains("cursor") {
        Some((LiveSource::Cursor, "IDE"))
    } else if name_lower.contains("windsurf") {
        Some((LiveSource::Windsurf, "IDE"))
    } else if name_lower.contains("gemini") {
        Some((LiveSource::Gemini, "CLI"))
    } else if name_lower.contains("copilot") {
        Some((LiveSource::Copilot, "CLI / IDE"))
    } else {
        None
    }
}

/// Finds running agent processes and maps each source to its primary top-level window HWND.
/// Ignores Kaze's own PID, owned popups, nameless helpers, and zero-size background windows.
pub fn discover_running_agent_windows() -> HashMap<LiveSource, (String, Option<isize>)> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    let own_pid = std::process::id();
    let mut pid_to_source: HashMap<u32, LiveSource> = HashMap::new();
    let mut chatgpt_pids: HashSet<u32> = HashSet::new();
    let mut found: HashMap<LiveSource, (String, Option<isize>)> = HashMap::new();

    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    if entry.th32ProcessID != own_pid {
                        let end = entry
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(entry.szExeFile.len());
                        let name =
                            String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                        if let Some((src, surface)) = classify_process_name(&name) {
                            pid_to_source.insert(entry.th32ProcessID, src);
                            found
                                .entry(src)
                                .or_insert_with(|| (surface.to_string(), None));
                        } else if name.contains("chatgpt") {
                            if crate::sys::integrations::is_codex_package_process(entry.th32ProcessID) {
                                pid_to_source.insert(entry.th32ProcessID, LiveSource::Codex);
                                found.entry(LiveSource::Codex).or_insert_with(|| ("ChatGPT App".to_string(), None));
                            } else {
                                chatgpt_pids.insert(entry.th32ProcessID);
                            }
                        }
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snap);
        }

        if !pid_to_source.is_empty() || !chatgpt_pids.is_empty() {
            struct Ctx<'a> {
                own_pid: u32,
                pid_to_source: &'a HashMap<u32, LiveSource>,
                chatgpt_pids: &'a HashSet<u32>,
                found: &'a mut HashMap<LiveSource, (String, Option<isize>)>,
            }
            unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
                if !IsWindowVisible(hwnd).as_bool() {
                    return BOOL(1);
                }
                if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
                    if !owner.0.is_null() {
                        return BOOL(1);
                    }
                }
                let title_len = GetWindowTextLengthW(hwnd);
                if title_len <= 0 {
                    return BOOL(1);
                }
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_err()
                    || rect.right <= rect.left
                    || rect.bottom <= rect.top
                {
                    return BOOL(1);
                }
                let ctx = &mut *(lparam.0 as *mut Ctx<'_>);
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == ctx.own_pid {
                    return BOOL(1);
                }
                if let Some(&src) = ctx.pid_to_source.get(&pid) {
                    if let Some(entry) = ctx.found.get_mut(&src) {
                        if entry.1.is_none() {
                            entry.1 = Some(hwnd.0 as isize);
                        }
                    }
                } else if ctx.chatgpt_pids.contains(&pid) {
                    let mut buf = vec![0u16; (title_len as usize).saturating_add(1)];
                    let n = GetWindowTextW(hwnd, &mut buf);
                    let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]).to_ascii_lowercase();
                    if title.contains("codex") {
                        let entry = ctx
                            .found
                            .entry(LiveSource::Codex)
                            .or_insert_with(|| ("Desktop".to_string(), None));
                        if entry.1.is_none() {
                            entry.1 = Some(hwnd.0 as isize);
                        }
                    }
                }
                BOOL(1)
            }
            let mut ctx = Ctx {
                own_pid,
                pid_to_source: &pid_to_source,
                chatgpt_pids: &chatgpt_pids,
                found: &mut found,
            };
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
        }
    }

    found
}

/// Focuses `fallback_hwnd` if still valid, or locates the running agent's main window by process.
/// Returns `true` when a window was focused (or a fallback URL was opened).
pub fn focus_agent_window(source: LiveSource, fallback_hwnd: Option<isize>, url: Option<&str>) -> bool {
    if fallback_hwnd.is_some() && crate::sys::ipc::focus_window_or_open_url(fallback_hwnd, None) {
        return true;
    }
    let running = discover_running_agent_windows();
    let found_hwnd = running.get(&source).and_then(|(_, h)| *h);
    crate::sys::ipc::focus_window_or_open_url(found_hwnd, url)
}

#[derive(Default)]
struct LogScanResult {
    tokens_5h: u64,
    tokens_7d: u64,
    latest_active_ms: u64,
    latest_active_signal_ms: u64,
    latest_active_id: String,
    completed_sessions: HashMap<String, u64>,
    native_sessions: HashSet<String>,
    native_requests: Vec<DiscoveredAgentHint>,
    latest_detail: Option<String>,
    latest_had_tool_call: bool,
    active_files: usize,
    primary_limit: Option<RateLimitWindow>,
    secondary_limit: Option<RateLimitWindow>,
}

/// Recover explicit input calls that do not receive their own approval hook. A matching
/// response or newer turn boundary retires the request. Ordinary tool calls are excluded.
fn codex_pending_input_calls(tail: &str, session: &str, now_ms: u64) -> Vec<DiscoveredAgentHint> {
    let mut resolved = HashSet::new();
    let mut pending = Vec::new();
    for line in tail.lines().rev() {
        let Ok(record) = serde_json::from_str::<Value>(line) else { continue; };
        let Some(payload) = record.get("payload") else { continue; };
        let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(kind, "turn_completed" | "turn_complete" | "task_complete" | "turn_aborted" | "turn_cancelled" | "turn_failed" | "task_started" | "user_message") { break; }
        let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else { continue; };
        if matches!(kind, "function_call_output" | "custom_tool_call_output") {
            resolved.insert(call_id.to_string());
        } else if matches!(kind, "function_call" | "custom_tool_call") && !resolved.contains(call_id) {
            let tool = payload.get("name").and_then(Value::as_str).unwrap_or("");
            if !crate::sys::ipc::codex_native_input_tool(tool) { continue; }
            let Some(observed_ms) = record_timestamp_ms(&record) else { continue; };
            if now_ms.saturating_sub(observed_ms) > 10 * 60 * 1000 { continue; }
            pending.push(DiscoveredAgentHint {
                id: format!("{session}:approval:native:{call_id}"), source: LiveSource::Codex,
                state: LiveItemState::Waiting, title: "Codex".into(),
                detail: if tool.ends_with("request_permissions") { "Review requested permissions in Codex".into() } else { "Respond in Codex".into() },
                tokens: 0, target_hwnd: None, hook_id: session.to_string(), observed_ms,
            });
            resolved.insert(call_id.to_string());
        }
    }
    pending
}

fn window_minutes_label(mins: u64) -> String {
    if mins == 0 {
        "Limit".to_string()
    } else if mins % (24 * 60) == 0 {
        format!("{}d", mins / (24 * 60))
    } else if mins % 60 == 0 {
        format!("{}h", mins / 60)
    } else {
        format!("{mins}m")
    }
}

fn parse_rate_limit_obj(obj: &Value, default_label: &str) -> Option<RateLimitWindow> {
    let pct = obj
        .get("used_percent")
        .or_else(|| obj.get("used_percentage"))
        .or_else(|| obj.get("percent"))
        .and_then(|x| x.as_f64())
        .filter(|x| x.is_finite())?
        .clamp(0.0, 100.0) as f32;
    let label = obj
        .get("window_minutes")
        .and_then(|x| x.as_u64())
        .map(window_minutes_label)
        .unwrap_or_else(|| default_label.to_string());
    let resets_at_unix = obj
        .get("resets_at")
        .or_else(|| obj.get("reset_at"))
        .and_then(|x| {
            x.as_u64()
                .or_else(|| x.as_f64().map(|f| f.max(0.0) as u64))
        });
    Some(RateLimitWindow {
        label,
        used_percent: pct,
        resets_at_unix,
    })
}

fn extract_rate_limits_from_json(v: &Value) -> (Option<RateLimitWindow>, Option<RateLimitWindow>) {
    let rl = v
        .get("payload")
        .and_then(|p| p.get("rate_limits"))
        .or_else(|| v.get("rate_limits"));
    let Some(rl) = rl else {
        return (None, None);
    };
    let primary = rl
        .get("primary")
        .and_then(|o| parse_rate_limit_obj(o, "5h"))
        .or_else(|| rl.get("five_hour").and_then(|o| parse_rate_limit_obj(o, "5h")));
    let secondary = rl
        .get("secondary")
        .and_then(|o| parse_rate_limit_obj(o, "7d"))
        .or_else(|| rl.get("seven_day").and_then(|o| parse_rate_limit_obj(o, "7d")));
    (primary, secondary)
}

fn collect_recent_jsonl_files(dir: &Path, max_depth: u8, out: &mut Vec<(u64, PathBuf)>) {
    if max_depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let cutoff = now_unix().saturating_sub(THIRTY_DAYS_SECS);
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_recent_jsonl_files(&path, max_depth - 1, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if mtime >= cutoff {
                out.push((mtime, path));
            }
        }
    }
}

fn extract_tokens_from_json(v: &Value) -> (u64, bool) {
    // Codex cumulative session total — take max per file, never sum!
    if let Some(total) = v
        .get("payload")
        .and_then(|p| p.get("info"))
        .and_then(|i| i.get("total_token_usage"))
        .and_then(|u| {
            let sum_fields = [
                "input_tokens",
                "output_tokens",
                "cached_input_tokens",
                "cache_read_input_tokens",
            ]
            .iter()
            .filter_map(|k| u.get(*k).and_then(|x| x.as_u64()))
            .sum::<u64>();
            if sum_fields > 0 {
                Some(sum_fields)
            } else {
                u.get("total_tokens").and_then(|x| x.as_u64())
            }
        })
    {
        return (total, true);
    }

    let usage = v
        .get("message")
        .and_then(|m| m.get("usage"))
        .or_else(|| v.get("usage"))
        .or_else(|| v.get("payload").and_then(|p| p.get("usage")));
    let Some(u) = usage else {
        return (0, false);
    };
    let sum_fields = [
        "input_tokens",
        "output_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ]
    .iter()
    .filter_map(|k| u.get(*k).and_then(|x| x.as_u64()))
    .sum::<u64>();
    let n = if sum_fields > 0 {
        sum_fields
    } else {
        u.get("total_tokens").and_then(|x| x.as_u64()).unwrap_or(0)
    };
    (n, false)
}

fn event_signals_completion(v: &Value) -> Option<bool> {
    // Codex event stream
    if let Some(p) = v.get("payload") {
        let pt = p.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match pt {
            "task_complete" | "turn_completed" | "turn_complete" | "turn_aborted" | "turn_cancelled" | "turn_failed" => {
                return Some(true);
            }
            "task_started" | "user_message" | "function_call" | "custom_tool_call" => return Some(false),
            _ => {}
        }
    }
    // Top-level Codex / Claude events
    let top_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match top_type {
        "result" | "turn.completed" | "turn.failed" | "turn.aborted" | "turn_completed" | "task_complete" | "turn_aborted" => return Some(true),
        "user" | "turn.started" => return Some(false),
        _ => {}
    }
    if v.get("message")
        .and_then(|m| m.get("stop_reason"))
        .and_then(|s| s.as_str())
        == Some("end_turn")
    {
        return Some(true);
    }
    None
}

fn extract_tool_hint_from_json(v: &Value) -> Option<(String, bool)> {
    // Claude JSONL: message.content[].type == "tool_use"
    if let Some(arr) = v
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_array())
    {
        for item in arr.iter().rev() {
            if item.get("type").and_then(|t| t.as_str()) == Some("tool_use") {
                let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("tool");
                return Some((format!("Using {name}"), true));
            }
        }
    }
    // Codex JSONL: payload.type == "function_call"
    if let Some(p) = v.get("payload") {
        if p.get("type").and_then(|t| t.as_str()) == Some("function_call") {
            let name = p.get("name").and_then(|n| n.as_str()).unwrap_or("tool");
            return Some((format!("Using {name}"), true));
        }
    }
    None
}

// Codex and Claude write UTC ISO-8601 timestamps in their session records. File
// modification time alone can be stale or change due to unrelated metadata writes.
fn record_timestamp_ms(v: &Value) -> Option<u64> {
    let raw = v.get("timestamp")?.as_str()?;
    let date = raw.get(..10)?;
    let time = raw.get(11..19)?;
    if !raw.ends_with('Z') || raw.as_bytes().get(10) != Some(&b'T') { return None; }
    let year: i64 = date.get(..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    let hour: u64 = time.get(..2)?.parse().ok()?;
    let minute: u64 = time.get(3..5)?.parse().ok()?;
    let second: u64 = time.get(6..8)?.parse().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 { return None; }
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year / 400;
    let yoe = adjusted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * shifted_month + 2) / 5 + day - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let fraction = raw.get(19..raw.len() - 1).unwrap_or("").strip_prefix('.').unwrap_or("");
    let millis = fraction.bytes().take(3).enumerate().try_fold(0u64, |sum, (i, digit)| {
        digit.is_ascii_digit().then(|| sum + (digit - b'0') as u64 * [100, 10, 1][i])
    })?;
    Some((days as u64 * 86400 + hour * 3600 + minute * 60 + second) * 1000 + millis)
}

fn file_session_id(source: LiveSource, path: &Path) -> Option<&str> {
    let stem = path.file_stem()?.to_str()?;
    let id = if source == LiveSource::Codex { stem.get(stem.len().checked_sub(36)?..) ? } else { stem };
    (id.len() == 36 && id.as_bytes().get(8) == Some(&b'-') && id.as_bytes().get(13) == Some(&b'-') && id.as_bytes().get(18) == Some(&b'-') && id.as_bytes().get(23) == Some(&b'-')).then_some(id)
}

fn scan_jsonl_dir(dir: &Path, max_depth: u8, source: LiveSource) -> LogScanResult {
    let mut files = Vec::new();
    collect_recent_jsonl_files(dir, max_depth, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(24); // Bounded scan for snappy background polling

    let now = now_unix();
    let cutoff_5h = now.saturating_sub(FIVE_HOURS_SECS);
    let cutoff_7d = now.saturating_sub(SEVEN_DAYS_SECS);
    let cutoff_active = now.saturating_sub(ACTIVE_WINDOW_SECS) * 1000;
    let mut res = LogScanResult::default();

    for (mtime, path) in &files {
        let Ok(tail) = read_tail_string(path, MAX_TAIL_BYTES) else {
            continue;
        };
        let mut file_delta_tokens = 0u64;
        let mut file_cumulative_max = 0u64;
        let mut lifecycle = None;
        let mut latest_ms = 0;
        let mut detail = None;
        let mut tool = false;
        let session_id = file_session_id(source, path);
        if session_id.is_some() {
            res.native_sessions.insert(hook_activity_id(source, session_id));
        }
        if source == LiveSource::Codex && session_id.is_some() && *mtime >= now.saturating_sub(10 * 60) {
            res.native_requests.extend(codex_pending_input_calls(&tail, &hook_activity_id(source, session_id), now * 1000));
        }
        // In each file the newest lifecycle event wins; older turns cannot revive a completed session.
        for line in tail.lines().rev() {
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let (toks, is_cumulative) = extract_tokens_from_json(&v);
            if is_cumulative {
                file_cumulative_max = file_cumulative_max.max(toks);
            } else {
                file_delta_tokens = file_delta_tokens.saturating_add(toks);
            }
            if res.primary_limit.is_none() || res.secondary_limit.is_none() {
                let (p, s) = extract_rate_limits_from_json(&v);
                if res.primary_limit.is_none() && p.is_some() {
                    res.primary_limit = p;
                }
                if res.secondary_limit.is_none() && s.is_some() {
                    res.secondary_limit = s;
                }
            }
            let observed_ms = record_timestamp_ms(&v).unwrap_or(mtime * 1000);
            latest_ms = latest_ms.max(observed_ms);
            if lifecycle.is_none() {
                lifecycle = event_signals_completion(&v).map(|done| (done, observed_ms));
            }
            if detail.is_none() {
                if let Some((hint, is_tool)) = extract_tool_hint_from_json(&v) {
                    detail = Some(hint);
                    tool = is_tool;
                }
            }
        }
        if let Some((done, observed_ms)) = lifecycle {
            let hook_id = hook_activity_id(source, session_id);
            if done {
                if session_id.is_some() {
                    res.completed_sessions.insert(hook_id, observed_ms);
                }
            } else if latest_ms >= cutoff_active {
                res.active_files += 1;
                if latest_ms > res.latest_active_ms {
                    res.latest_active_ms = latest_ms;
                    res.latest_active_signal_ms = observed_ms;
                    res.latest_active_id = hook_id;
                    res.latest_detail = detail;
                    res.latest_had_tool_call = tool;
                }
            }
        }
        let file_tokens = file_cumulative_max.max(file_delta_tokens);
        if latest_ms / 1000 >= cutoff_7d {
            res.tokens_7d = res.tokens_7d.saturating_add(file_tokens);
        }
        if latest_ms / 1000 >= cutoff_5h {
            res.tokens_5h = res.tokens_5h.saturating_add(file_tokens);
        }
    }
    res
}

/// Runs a fast, read-only passive discovery pass (AgentBoard + Agent Monitor + AgentPulse):
/// 1. Discovers running agent processes and top-level window HWNDs.
/// 2. Reads recent local session logs (Claude Code, Codex) for status & 5h/7d token usage.
/// 3. Updates the durable session history file under `%APPDATA%\Kaze\agent_sessions.json`.
pub fn discover_agent_snapshot() -> AgentDiscoverySnapshot {
    let running = discover_running_agent_windows();
    let now = now_unix();
    let mut hints = Vec::new();
    let mut usage = Vec::new();
    let mut completed_sessions = HashMap::new();
    let mut native_sessions = HashSet::new();
    let mut native_sources = HashSet::new();
    let mut latest_hook_states = HashMap::new();
    for entry in read_recent_hook_events(512) {
        // A delayed tool result cannot reopen a turn that already stopped.
        if matches!(entry.event.to_ascii_lowercase().as_str(), "posttooluse" | "posttoolusefailure") { continue; }
        if let (Some(id), Some(state)) = (entry.activity_id, entry.state) {
            latest_hook_states.entry(id).or_insert((state, entry.ts_ms.max(entry.ts_unix * 1000)));
        }
    }
    for (id, (state, ts)) in &latest_hook_states {
        if state == "done" {
            completed_sessions.insert(id.clone(), *ts);
        }
    }

    if let Some(home) = home_dir() {
        for (src, dir, depth) in [
            (LiveSource::Claude, home.join(".claude").join("projects"), 3),
            (LiveSource::Codex, home.join(".codex").join("sessions"), 4),
        ] {
            if !dir.is_dir() {
                continue;
            }
            let scan = scan_jsonl_dir(&dir, depth, src);
            if let Some((_, Some(hwnd))) = running.get(&src) {
                hints.extend(scan.native_requests.iter().cloned().map(|mut hint| { hint.target_hwnd = Some(*hwnd); hint }));
            }
            if !scan.native_sessions.is_empty() {
                native_sources.insert(src);
                native_sessions.extend(scan.native_sessions.iter().cloned());
            }
            for (id, time) in &scan.completed_sessions {
                completed_sessions.entry(id.clone()).and_modify(|old| *old = (*old).max(*time)).or_insert(*time);
            }
            let mut primary_limit = scan.primary_limit;
            let mut secondary_limit = scan.secondary_limit;
            // Optional Claude statusline / local rate-limit snapshot (never credentials)
            if src == LiveSource::Claude && primary_limit.is_none() && secondary_limit.is_none() {
                for candidate in [
                    home.join(".claude").join("rate_limits.json"),
                    home.join(".claude").join("kaze-usage.json"),
                ] {
                    if let Ok(raw) = std::fs::read_to_string(&candidate) {
                        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                            let (p, s) = extract_rate_limits_from_json(&v);
                            if p.is_some() || s.is_some() {
                                primary_limit = p;
                                secondary_limit = s;
                                break;
                            }
                        }
                    }
                }
            }
            // Drop expired rate-limit windows so closed agents never show stale or bogus 0% quotas.
            let is_fresh = |w: &RateLimitWindow| w.resets_at_unix.is_none_or(|at| at > now);
            primary_limit = primary_limit.filter(is_fresh);
            secondary_limit = secondary_limit.filter(is_fresh);
            let has_real_data = scan.tokens_5h > 0
                || scan.tokens_7d > 0
                || primary_limit.is_some()
                || secondary_limit.is_some();
            if has_real_data {
                usage.push(AgentUsageSnapshot {
                    source: source_key(src).to_string(),
                    tokens_5h: scan.tokens_5h,
                    tokens_7d: scan.tokens_7d,
                    active_sessions: scan.active_files,
                    primary_limit,
                    secondary_limit,
                });
            }
            // Only emit a passive WORKING/WAITING card when a session log was updated recently
            // AND its latest event is NOT a turn completion!
            let is_actively_writing = scan.latest_active_ms != 0
                && !completed_sessions.get(&scan.latest_active_id).is_some_and(|time| *time >= scan.latest_active_signal_ms);
            if is_actively_writing {
                let (surface, hwnd) = running
                    .get(&src)
                    .cloned()
                    .unwrap_or_else(|| ("Session".to_string(), None));
                let age = now.saturating_sub(scan.latest_active_ms / 1000);
                let state = if scan.latest_had_tool_call && age >= APPROVAL_WAIT_SECS {
                    LiveItemState::Waiting
                } else {
                    LiveItemState::Working
                };
                let detail = if state == LiveItemState::Waiting {
                    "Approve? (waiting on tool)".to_string()
                } else if let Some(d) = scan.latest_detail {
                    d
                } else {
                    "Working…".to_string()
                };
                let id = format!("{}-passive", source_key(src));
                record_session_update(&id, src, &surface, state, &detail, scan.tokens_5h, hwnd);
                hints.push(DiscoveredAgentHint {
                    id,
                    source: src,
                    state,
                    title: src.label().to_string(),
                    detail,
                    tokens: scan.tokens_5h,
                    target_hwnd: hwnd,
                    hook_id: scan.latest_active_id,
                    observed_ms: scan.latest_active_signal_ms,
                });
            }
        }
    }

    let sessions = load_session_history();
    // Compatibility with hook helpers that recorded completion as a separate :done ID.
    for record in &sessions {
        if record.state != "done" || !record.id.starts_with("hook:") { continue; }
        let id = record.id.strip_suffix(":done").unwrap_or(&record.id);
        if !latest_hook_states.contains_key(id) {
            completed_sessions.entry(id.to_string()).and_modify(|old| *old = (*old).max(record.updated_unix * 1000)).or_insert(record.updated_unix * 1000);
        }
    }
    let verified_sources: HashSet<String> = last_hook_timestamps().into_keys().collect();
    AgentDiscoverySnapshot {
        hints,
        usage,
        verified_sources,
        completed_sessions,
        native_sessions,
        native_sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_native_input_recovery_tracks_unanswered_calls_only() {
        let call = |id: &str, name: &str| serde_json::json!({"timestamp":"2026-12-28T00:00:00Z", "payload":{"type":"function_call","name":name,"call_id":id}}).to_string();
        let response = serde_json::json!({"timestamp":"2026-12-28T00:00:01Z", "payload":{"type":"function_call_output","call_id":"answered"}}).to_string();
        let now = record_timestamp_ms(&serde_json::json!({"timestamp":"2026-12-28T00:00:02Z"})).unwrap();
        let tail = [call("answered", "request_permissions"), response, call("pending", "request_user_input"), call("ordinary", "exec_command")].join("\n");
        let pending = codex_pending_input_calls(&tail, "hook:codex:t", now);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "hook:codex:t:approval:native:pending");
        assert!(codex_pending_input_calls(&format!("{tail}\n{{\"payload\":{{\"type\":\"turn_completed\"}}}}"), "hook:codex:t", now).is_empty());
    }

    #[test]
    fn readable_session_name_is_deterministic_and_short() {
        let a = readable_session_name("claude-1");
        let b = readable_session_name("claude-1");
        let c = readable_session_name("codex-2");
        assert_eq!(a, b);
        assert!(a.contains('-'));
        assert_ne!(a, c);
    }

    #[test]
    fn extracts_tokens_from_claude_and_codex_payloads() {
        let claude = serde_json::json!({
            "message": {
                "usage": { "input_tokens": 120, "output_tokens": 30, "cache_read_input_tokens": 50 }
            }
        });
        assert_eq!(extract_tokens_from_json(&claude), (200, false));

        let codex = serde_json::json!({
            "payload": {
                "info": { "total_token_usage": { "total_tokens": 450 } }
            }
        });
        assert_eq!(extract_tokens_from_json(&codex), (450, true));

        let codex_done = serde_json::json!({
            "payload": { "type": "task_complete" }
        });
        assert_eq!(event_signals_completion(&codex_done), Some(true));
        let codex_start = serde_json::json!({
            "payload": { "type": "function_call", "name": "shell" }
        });
        assert_eq!(event_signals_completion(&codex_start), Some(false));
    }

    #[test]
    fn parses_codex_and_claude_rate_limits_and_resets() {
        let codex_rl = serde_json::json!({
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "primary": { "used_percent": 42.5, "window_minutes": 300, "resets_at": 2000000 },
                    "secondary": { "used_percent": 18.0, "window_minutes": 10080, "resets_at": 2500000 }
                }
            }
        });
        let (p, s) = extract_rate_limits_from_json(&codex_rl);
        let p = p.expect("primary limit");
        let s = s.expect("secondary limit");
        assert_eq!(p.label, "5h");
        assert!((p.used_percent - 42.5).abs() < 0.01);
        assert_eq!(p.resets_at_unix, Some(2000000));
        assert_eq!(s.label, "7d");
        assert_eq!(format_reset_countdown(1000 + 2 * 3600 + 14 * 60, 1000), "2h 14m");
        assert_eq!(format_reset_countdown(1000 + 3 * 86400 + 5 * 3600, 1000), "3d 5h");

        let codex_free = serde_json::json!({
            "rate_limits": {
                "primary": { "used_percent": 60.0, "window_minutes": 43200, "resets_at": 3000000 }
            }
        });
        let (pf, sf) = extract_rate_limits_from_json(&codex_free);
        assert_eq!(pf.unwrap().label, "30d");
        assert!(sf.is_none());

        let claude_rl = serde_json::json!({
            "rate_limits": {
                "five_hour": { "used_percentage": 22.0, "resets_at": 1700000 },
                "seven_day": { "used_percentage": 9.5, "resets_at": 1900000 }
            }
        });
        let (cp, cs) = extract_rate_limits_from_json(&claude_rl);
        assert_eq!(cp.unwrap().label, "5h");
        assert_eq!(cs.unwrap().label, "7d");
    }

    #[test]
    fn session_scan_recognizes_completion_in_every_file_and_keeps_other_turns_active() {
        let dir = std::env::temp_dir().join(format!("kaze_lifecycle_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = "11111111-1111-1111-1111-111111111111";
        let second = "22222222-2222-2222-2222-222222222222";
        let finished = dir.join(format!("rollout-{first}.jsonl"));
        let active = dir.join(format!("rollout-{second}.jsonl"));
        std::fs::write(&active, "{\"payload\":{\"type\":\"task_started\"}}\n").unwrap();
        std::fs::write(&finished, "{\"payload\":{\"type\":\"task_started\"}}\n{\"payload\":{\"type\":\"task_complete\"}}\n{\"payload\":{\"type\":\"token_count\"}}\n").unwrap();
        let scan = scan_jsonl_dir(&dir, 2, LiveSource::Codex);
        assert_eq!(scan.active_files, 1);
        assert_eq!(scan.latest_active_id, hook_activity_id(LiveSource::Codex, Some(second)));
        assert!(scan.completed_sessions.contains_key(&hook_activity_id(LiveSource::Codex, Some(first))));
        std::fs::write(&active, "{\"payload\":{\"type\":\"turn_aborted\"}}\n").unwrap();
        let scan = scan_jsonl_dir(&dir, 2, LiveSource::Codex);
        assert_eq!(scan.active_files, 0);
        assert_eq!(scan.completed_sessions.len(), 2);
        let _ = std::fs::remove_file(finished);
        let _ = std::fs::remove_file(active);
        let _ = std::fs::remove_dir(dir);
        assert_eq!(record_timestamp_ms(&serde_json::json!({"timestamp":"1970-01-01T00:00:01.234Z"})), Some(1234));
    }

    #[test]
    fn newest_rate_limit_is_never_overwritten_by_older_files() {
        let dir = std::env::temp_dir().join(format!("kaze_rl_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old_path = dir.join("old.jsonl");
        let new_path = dir.join("new.jsonl");
        std::fs::write(
            &old_path,
            r#"{"payload":{"rate_limits":{"primary":{"used_percent":100.0,"window_minutes":300},"secondary":{"used_percent":16.0,"window_minutes":10080}}}}"#,
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(
            &new_path,
            r#"{"payload":{"rate_limits":{"primary":{"used_percent":95.0,"window_minutes":300},"secondary":{"used_percent":99.0,"window_minutes":10080}}}}"#,
        )
        .unwrap();
        let scan = scan_jsonl_dir(&dir, 2, LiveSource::Codex);
        let _ = std::fs::remove_dir_all(&dir);
        assert!((scan.primary_limit.unwrap().used_percent - 95.0).abs() < 0.01);
        assert!((scan.secondary_limit.unwrap().used_percent - 99.0).abs() < 0.01);
    }
}
