use crate::state::{LiveAction, LiveActivity, LiveEvent, LiveItemState, LiveSource};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsWindow, PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_APP,
};

pub const PIPE_NAME: &str = r"\\.\pipe\kaze-ipc";
pub const WM_LIVE_IPC: u32 = WM_APP + 24;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub destructive: bool,
}

impl From<IpcAction> for LiveAction {
    fn from(a: IpcAction) -> Self {
        Self {
            id: a.id,
            label: a.label,
            is_primary: a.primary,
            is_destructive: a.destructive,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IpcMessage {
    Event {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        state: Option<String>,
        title: String,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        progress: Option<f32>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        ttl_ms: Option<u64>,
        #[serde(default)]
        sticky: bool,
        #[serde(default)]
        actions: Vec<IpcAction>,
        #[serde(default)]
        hwnd: Option<isize>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        wait_reply: bool,
    },
    Activity {
        id: String,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        state: Option<String>,
        title: String,
        #[serde(default)]
        detail: Option<String>,
        #[serde(default)]
        progress: Option<f32>,
        #[serde(default)]
        actions: Vec<IpcAction>,
        #[serde(default)]
        hwnd: Option<isize>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        wait_reply: bool,
    },
    Clear {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcReply {
    pub id: String,
    pub action: String,
}

pub enum IpcCommand {
    Event {
        event: LiveEvent,
        reply_tx: Option<Sender<IpcReply>>,
    },
    Activity {
        activity: LiveActivity,
        reply_tx: Option<Sender<IpcReply>>,
    },
    Clear {
        id: String,
    },
}

#[derive(Clone)]
pub struct IpcBridge {
    queue: Arc<Mutex<VecDeque<IpcCommand>>>,
    replies: Arc<Mutex<HashMap<String, Sender<IpcReply>>>>,
}

impl IpcBridge {
    pub fn new() -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::new())),
            replies: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn spawn_listener(&self, hwnd: HWND) {
        let hwnd_raw = hwnd.0 as isize;
        let queue = self.queue.clone();
        thread::Builder::new()
            .name("kaze-ipc-pipe".into())
            .spawn(move || loop {
                unsafe {
                    let handle = CreateNamedPipeW(
                        w!(r"\\.\pipe\kaze-ipc"),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        8,
                        8192,
                        8192,
                        0,
                        None,
                    );
                    if handle == INVALID_HANDLE_VALUE {
                        thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                    let connected = ConnectNamedPipe(handle, None).is_ok()
                        || windows::Win32::Foundation::GetLastError().0 == 535; // ERROR_PIPE_CONNECTED
                    if !connected {
                        let _ = CloseHandle(handle);
                        continue;
                    }
                    let q = queue.clone();
                    let handle_raw = handle.0 as isize;
                    thread::spawn(move || {
                        handle_pipe_client(
                            HANDLE(handle_raw as *mut core::ffi::c_void),
                            hwnd_raw,
                            q,
                        );
                    });
                }
            })
            .ok();
    }

    pub fn drain(&self) -> Vec<IpcCommand> {
        let mut out = Vec::new();
        if let Ok(mut q) = self.queue.lock() {
            while let Some(cmd) = q.pop_front() {
                out.push(cmd);
            }
        }
        out
    }

    pub fn register_reply(&self, id: String, tx: Sender<IpcReply>) {
        if let Ok(mut map) = self.replies.lock() {
            map.insert(id, tx);
        }
    }

    pub fn send_reply(&self, id: &str, action: &str) -> bool {
        let tx = self.replies.lock().ok().and_then(|mut m| m.remove(id));
        if let Some(tx) = tx {
            return tx
                .send(IpcReply {
                    id: id.to_string(),
                    action: action.to_string(),
                })
                .is_ok();
        }
        false
    }

    pub fn clear_reply(&self, id: &str) {
        if let Ok(mut map) = self.replies.lock() {
            if id == "all" {
                map.clear();
            } else {
                map.remove(id);
            }
        }
    }
}

fn handle_pipe_client(handle: HANDLE, hwnd_raw: isize, queue: Arc<Mutex<VecDeque<IpcCommand>>>) {
    let mut buf = vec![0u8; 8192];
    let mut data = Vec::new();
    loop {
        let mut read = 0u32;
        let ok = unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read), None).is_ok() };
        if !ok || read == 0 {
            break;
        }
        data.extend_from_slice(&buf[..read as usize]);
        if data.contains(&b'\n') || data.len() > 64 * 1024 {
            break;
        }
    }
    let line = String::from_utf8_lossy(&data);
    let line = line.trim();
    if let Ok(msg) = serde_json::from_str::<IpcMessage>(line) {
        let (wait_reply, cmd, rx) = ipc_message_to_command(msg);
        if let Ok(mut q) = queue.lock() {
            q.push_back(cmd);
        }
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut core::ffi::c_void),
                WM_LIVE_IPC,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if wait_reply {
            if let Some(rx) = rx {
                // Wait up to 5 minutes for the user to click Approve / Deny
                if let Ok(reply) = rx.recv_timeout(Duration::from_secs(300)) {
                    if let Ok(mut payload) = serde_json::to_vec(&reply) {
                        payload.push(b'\n');
                        let mut written = 0u32;
                        unsafe {
                            let _ = WriteFile(handle, Some(&payload), Some(&mut written), None);
                        }
                    }
                }
            }
        } else {
            let ack = b"{\"ok\":true}\n";
            let mut written = 0u32;
            unsafe {
                let _ = WriteFile(handle, Some(ack), Some(&mut written), None);
            }
        }
    }
    unsafe {
        let _ = DisconnectNamedPipe(handle);
        let _ = CloseHandle(handle);
    }
}

fn ipc_message_to_command(
    msg: IpcMessage,
) -> (bool, IpcCommand, Option<mpsc::Receiver<IpcReply>>) {
    let now = Instant::now();
    match msg {
        IpcMessage::Event {
            id,
            source,
            state,
            title,
            detail,
            progress,
            priority,
            ttl_ms,
            sticky,
            actions,
            hwnd,
            url,
            wait_reply,
        } => {
            let (reply_tx, reply_rx) = if wait_reply {
                let (tx, rx) = mpsc::channel();
                (Some(tx), Some(rx))
            } else {
                (None, None)
            };
            let ev_state = parse_state(state.as_deref());
            let sticky = sticky || wait_reply || ev_state == LiveItemState::Waiting;
            let ttl = ttl_ms.unwrap_or(5000).clamp(1000, 60_000);
            let until = if sticky {
                None
            } else {
                Some(now + Duration::from_millis(ttl))
            };
            let prio = priority.unwrap_or(match ev_state {
                LiveItemState::Waiting | LiveItemState::Error => 8,
                LiveItemState::Done => 5,
                LiveItemState::Working | LiveItemState::Info => 3,
            });
            let id = id.unwrap_or_else(|| {
                format!(
                    "ev-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0)
                )
            });
            let event = LiveEvent {
                id,
                source: parse_source(source.as_deref()),
                state: ev_state,
                title,
                detail,
                progress: progress.map(|p| p.clamp(0.0, 1.0)),
                priority: prio,
                started: now,
                until,
                sticky,
                paused_remaining: None,
                actions: actions.into_iter().map(Into::into).collect(),
                target_hwnd: hwnd,
                target_url: url,
                system_icon: None,
            };
            (wait_reply, IpcCommand::Event { event, reply_tx }, reply_rx)
        }
        IpcMessage::Activity {
            id,
            source,
            state,
            title,
            detail,
            progress,
            actions,
            hwnd,
            url,
            wait_reply,
        } => {
            let (reply_tx, reply_rx) = if wait_reply {
                let (tx, rx) = mpsc::channel();
                (Some(tx), Some(rx))
            } else {
                (None, None)
            };
            let activity = LiveActivity {
                id,
                source: parse_source(source.as_deref()),
                state: parse_state(state.as_deref()),
                title,
                detail,
                progress: progress.map(|p| p.clamp(0.0, 1.0)),
                started: now,
                updated: now,
                actions: actions.into_iter().map(Into::into).collect(),
                target_hwnd: hwnd,
                target_url: url,
            };
            (
                wait_reply,
                IpcCommand::Activity { activity, reply_tx },
                reply_rx,
            )
        }
        IpcMessage::Clear { id } => (false, IpcCommand::Clear { id }, None),
    }
}

pub fn parse_source(s: Option<&str>) -> LiveSource {
    match s.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "antigravity" | "ag" => LiveSource::Antigravity,
        "claude" | "claude-code" | "claudecode" | "anthropic" => LiveSource::Claude,
        "codex" | "openai" => LiveSource::Codex,
        "cursor" => LiveSource::Cursor,
        "gemini" | "gemini-cli" => LiveSource::Gemini,
        "copilot" | "github-copilot" | "gh-copilot" => LiveSource::Copilot,
        "windsurf" | "codeium" => LiveSource::Windsurf,
        "terminal" | "shell" | "pwsh" | "powershell" | "bash" | "build" | "cli" => {
            LiveSource::Terminal
        }
        "system" => LiveSource::System,
        _ => LiveSource::Custom,
    }
}

pub fn parse_state(s: Option<&str>) -> LiveItemState {
    match s.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "working" | "running" | "progress" | "active" => LiveItemState::Working,
        "waiting" | "approval" | "input" | "needs_input" => LiveItemState::Waiting,
        "done" | "ok" | "success" | "finished" | "completed" => LiveItemState::Done,
        "error" | "fail" | "failed" => LiveItemState::Error,
        _ => LiveItemState::Info,
    }
}

/// Parses `--event`, `--activity`, or `--clear` CLI invocations and sends them over
/// the named pipe to the running Kaze instance. Returns `true` if a CLI command was handled
/// and the process should exit without launching a second overlay.
pub fn try_handle_cli_args() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return false;
    }
    let Some(msg) = parse_cli_message(&args) else {
        return false;
    };
    let wait_reply = matches!(
        &msg,
        IpcMessage::Event { wait_reply: true, .. } | IpcMessage::Activity { wait_reply: true, .. }
    );
    match send_to_pipe(&msg, wait_reply) {
        Ok(Some(resp)) => {
            println!("{resp}");
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("kaze ipc error: {err}");
            std::process::exit(1);
        }
    }
    true
}

pub fn parse_cli_message(args: &[String]) -> Option<IpcMessage> {
    let mode = args.first()?.as_str();
    match mode {
        "--clear" => {
            let id = args.get(1).cloned().unwrap_or_else(|| "all".into());
            Some(IpcMessage::Clear { id })
        }
        "--event" | "--activity" => {
            let mut id: Option<String> = None;
            let mut source: Option<String> = None;
            let mut state: Option<String> = None;
            let mut title: Option<String> = None;
            let mut detail: Option<String> = None;
            let mut progress: Option<f32> = None;
            let mut priority: Option<u8> = None;
            let mut ttl_ms: Option<u64> = None;
            let mut sticky = false;
            let mut wait_reply = false;
            let mut hwnd: Option<isize> = None;
            let mut url: Option<String> = None;
            let mut actions: Vec<IpcAction> = Vec::new();

            let mut i = 1;
            while i < args.len() {
                let flag = args[i].as_str();
                let next_val = |idx: &mut usize| -> Option<String> {
                    if *idx + 1 < args.len() {
                        *idx += 1;
                        Some(args[*idx].clone())
                    } else {
                        None
                    }
                };
                match flag {
                    "--id" => id = next_val(&mut i),
                    "--source" => source = next_val(&mut i),
                    "--state" => state = next_val(&mut i),
                    "--title" => title = next_val(&mut i),
                    "--detail" | "--body" => detail = next_val(&mut i),
                    "--progress" => progress = next_val(&mut i).and_then(|v| v.parse().ok()),
                    "--priority" => priority = next_val(&mut i).and_then(|v| v.parse().ok()),
                    "--ttl" | "--ttl-ms" => ttl_ms = next_val(&mut i).and_then(|v| v.parse().ok()),
                    "--hwnd" => hwnd = next_val(&mut i).and_then(|v| v.parse().ok()),
                    "--url" => url = next_val(&mut i),
                    "--sticky" => sticky = true,
                    "--wait" | "--wait-reply" => wait_reply = true,
                    "--action" => {
                        if let Some(spec) = next_val(&mut i) {
                            let (aid, label) = match spec.split_once(':') {
                                Some((a, l)) => (a.trim(), l.trim()),
                                None => (spec.trim(), spec.trim()),
                            };
                            let lower = aid.to_ascii_lowercase();
                            actions.push(IpcAction {
                                id: aid.to_string(),
                                label: label.to_string(),
                                primary: matches!(lower.as_str(), "approve" | "allow" | "yes" | "open"),
                                destructive: matches!(lower.as_str(), "deny" | "reject" | "cancel"),
                            });
                        }
                    }
                    _ => {}
                }
                i += 1;
            }

            let title = title
                .or_else(|| source.as_deref().map(|s| parse_source(Some(s)).label().to_string()))
                .unwrap_or_else(|| "Activity".into());

            if mode == "--activity" {
                let id = id.unwrap_or_else(|| {
                    source
                        .as_deref()
                        .map(|s| format!("act-{}", s.to_ascii_lowercase()))
                        .unwrap_or_else(|| "act-default".into())
                });
                Some(IpcMessage::Activity {
                    id,
                    source,
                    state: state.or_else(|| Some("working".into())),
                    title,
                    detail,
                    progress,
                    actions,
                    hwnd,
                    url,
                    wait_reply,
                })
            } else {
                Some(IpcMessage::Event {
                    id,
                    source,
                    state,
                    title,
                    detail,
                    progress,
                    priority,
                    ttl_ms,
                    sticky,
                    actions,
                    hwnd,
                    url,
                    wait_reply,
                })
            }
        }
        _ => None,
    }
}

fn send_to_pipe(msg: &IpcMessage, wait_reply: bool) -> std::io::Result<Option<String>> {
    let mut payload = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    payload.push(b'\n');

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME)?;
    file.write_all(&payload)?;
    file.flush()?;

    if wait_reply {
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(trimmed.to_string()))
        }
    } else {
        let mut ack = [0u8; 64];
        let _ = file.read(&mut ack);
        Ok(None)
    }
}

pub fn focus_window_or_open_url(hwnd: Option<isize>, url: Option<&str>) {
    if let Some(raw) = hwnd {
        let target = HWND(raw as *mut core::ffi::c_void);
        unsafe {
            if IsWindow(target).as_bool() {
                if IsIconic(target).as_bool() {
                    let _ = ShowWindow(target, SW_RESTORE);
                }
                let _ = SetForegroundWindow(target);
                return;
            }
        }
    }
    if let Some(u) = url {
        let trimmed = u.trim();
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    windows::core::PCWSTR(wide.as_ptr()),
                    None,
                    None,
                    SW_RESTORE,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_source_aliases_and_states() {
        assert_eq!(parse_source(Some("claude-code")), LiveSource::Claude);
        assert_eq!(parse_source(Some("AG")), LiveSource::Antigravity);
        assert_eq!(parse_source(Some("openai")), LiveSource::Codex);
        assert_eq!(parse_source(Some("pwsh")), LiveSource::Terminal);
        assert_eq!(parse_source(Some("unknown")), LiveSource::Custom);

        assert_eq!(parse_state(Some("needs_input")), LiveItemState::Waiting);
        assert_eq!(parse_state(Some("running")), LiveItemState::Working);
        assert_eq!(parse_state(Some("success")), LiveItemState::Done);
        assert_eq!(parse_state(Some("failed")), LiveItemState::Error);
    }

    #[test]
    fn parses_cli_event_activity_and_clear() {
        let args: Vec<String> = [
            "--event",
            "--source",
            "claude",
            "--state",
            "waiting",
            "--title",
            "Claude Code",
            "--detail",
            "Approve rm",
            "--action",
            "approve:Approve",
            "--action",
            "deny:Deny",
            "--wait",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let msg = parse_cli_message(&args).expect("should parse event");
        match msg {
            IpcMessage::Event {
                title,
                wait_reply,
                actions,
                ..
            } => {
                assert_eq!(title, "Claude Code");
                assert!(wait_reply);
                assert_eq!(actions.len(), 2);
                assert!(actions[0].primary);
                assert!(actions[1].destructive);
            }
            _ => panic!("expected event"),
        }

        let clear_args = vec!["--clear".into(), "ag-1".into()];
        assert!(matches!(
            parse_cli_message(&clear_args),
            Some(IpcMessage::Clear { ref id }) if id == "ag-1"
        ));
    }
}
