use crate::state::{AgentTelemetry, LiveAction, LiveActivity, LiveEvent, LiveItemState, LiveSource};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, IsIconic, IsWindow, PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_APP,
};

pub const PIPE_NAME: &str = r"\\.\pipe\kaze-ipc";
pub const WM_LIVE_IPC: u32 = WM_APP + 24;
pub const PERMISSION_HOOK_TIMEOUT_SECS: u64 = 120;
static APPROVAL_SEQUENCE: AtomicU64 = AtomicU64::new(0);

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
        #[serde(default)]
        telemetry: AgentTelemetry,
        #[serde(default)]
        observed_ms: Option<u64>,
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
    ReplyFinished {
        id: String,
        action: Option<String>,
        delivered: bool,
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
                        32,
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

    pub fn clear_hook_replies(&self, id: &str) {
        if let Ok(mut map) = self.replies.lock() {
            map.retain(|key, _| key != id && crate::sys::agents::hook_session_id(key) != id);
        }
    }

    pub fn clear_orphan_hook_replies(&self, active: &[LiveActivity]) {
        if let Ok(mut map) = self.replies.lock() {
            map.retain(|id, _| !id.contains(":approval:") || active.iter().any(|activity| activity.id == *id));
        }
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
        let reply_id = match &cmd {
            IpcCommand::Activity { activity, .. } => Some(activity.id.clone()),
            IpcCommand::Event { event, .. } => Some(event.id.clone()),
            _ => None,
        };
        enqueue_ipc_command(&queue, hwnd_raw, cmd);
        if wait_reply {
            if let (Some(rx), Some(id)) = (rx, reply_id) {
                let deadline = Instant::now() + Duration::from_secs(PERMISSION_HOOK_TIMEOUT_SECS - 5);
                let reply = loop {
                    match rx.recv_timeout(Duration::from_millis(200)) {
                        Ok(reply) => break Some(reply),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // The agent may have timed out, answered in its own UI, or cancelled.
                            if Instant::now() >= deadline || unsafe { PeekNamedPipe(handle, None, 0, None, None, None).is_err() } {
                                break None;
                            }
                        }
                    }
                };
                let action = reply.as_ref().map(|reply| reply.action.clone());
                let delivered = if let Some(reply) = reply {
                    if let Ok(mut payload) = serde_json::to_vec(&reply) {
                        payload.push(b'\n');
                        write_pipe_response(handle, &payload)
                    } else { false }
                } else { false };
                if !delivered { crate::sys::agents::log_approval_transport(if action.is_some() { "reply_delivery_failed" } else { "reply_expired_or_cancelled" }, None); }
                enqueue_ipc_command(&queue, hwnd_raw, IpcCommand::ReplyFinished { id, action, delivered });
            }
        } else {
            write_pipe_response(handle, b"{\"ok\":true}\n");
        }
    }
    unsafe {
        let _ = DisconnectNamedPipe(handle);
        let _ = CloseHandle(handle);
    }
}

fn enqueue_ipc_command(queue: &Mutex<VecDeque<IpcCommand>>, hwnd_raw: isize, command: IpcCommand) {
    if let Ok(mut queue) = queue.lock() {
        queue.push_back(command);
    }
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut core::ffi::c_void), WM_LIVE_IPC, WPARAM(0), LPARAM(0));
    }
}

fn write_pipe_response(handle: HANDLE, payload: &[u8]) -> bool {
    let mut written = 0u32;
    unsafe {
        if WriteFile(handle, Some(payload), Some(&mut written), None).is_err() || written as usize != payload.len() {
            return false;
        }
        // DisconnectNamedPipe discards unread bytes. Flush on this background thread
        // before disconnecting so the waiting hook actually receives its decision.
        FlushFileBuffers(handle).is_ok()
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
            telemetry,
            observed_ms,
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
                telemetry,
                id,
                source: parse_source(source.as_deref()),
                state: parse_state(state.as_deref()),
                title,
                detail,
                progress: progress.map(|p| p.clamp(0.0, 1.0)),
                started: now,
                updated: now,
                started_unix_ms: observed_ms.unwrap_or_else(crate::sys::agents::now_unix_ms),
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
    if args.first().map(String::as_str) == Some("--hook-stdin") {
        let mut source: Option<String> = None;
        let mut event_hint: Option<String> = None;
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--source" if i + 1 < args.len() => {
                    i += 1;
                    source = Some(args[i].clone());
                }
                "--hook-event" if i + 1 < args.len() => {
                    i += 1;
                    event_hint = Some(args[i].clone());
                }
                _ => {}
            }
            i += 1;
        }
        let mut raw = String::new();
        let _ = std::io::stdin().read_to_string(&mut raw);
        let msgs = parse_hook_stdin_messages(source.as_deref(), event_hint.as_deref(), &raw);
        let src_label = source.as_deref().unwrap_or("custom");
        let parsed = serde_json::from_str::<serde_json::Value>(&raw).unwrap_or_default();
        let ev_label = hook_event_name(&parsed, event_hint.as_deref());
        let mut expected_reply_id = None;
        let mut pipe_reply: Option<String> = None;
        for msg in msgs {
            let wants_reply = matches!(
                &msg,
                IpcMessage::Activity { wait_reply: true, .. }
                    | IpcMessage::Event { wait_reply: true, .. }
            );
            if wants_reply {
                if let IpcMessage::Activity { id, .. } = &msg {
                    expected_reply_id = Some(id.clone());
                }
            }
            // Durable fail-open JSONL log + session history update (Agent Monitor + AgentPulse-style)
            match &msg {
                IpcMessage::Activity { id, source: s, state, detail, hwnd, .. } => {
                    let d = detail.as_deref().unwrap_or("");
                    crate::sys::agents::append_hook_event_log(s.as_deref().unwrap_or(src_label), &ev_label, d, crate::sys::agents::hook_session_id(id), parse_state(state.as_deref()));
                    crate::sys::agents::record_session_update(
                        crate::sys::agents::hook_session_id(id),
                        parse_source(s.as_deref().or(source.as_deref())),
                        "Hook",
                        parse_state(state.as_deref()),
                        d,
                        0,
                        *hwnd,
                    );
                }
                IpcMessage::Event { id, source: s, state, detail, hwnd, .. } => {
                    let d = detail.as_deref().unwrap_or("");
                    if let Some(ev_id) = id {
                        let activity_id = ev_id.strip_suffix(":done").unwrap_or(ev_id);
                        crate::sys::agents::append_hook_event_log(s.as_deref().unwrap_or(src_label), &ev_label, d, activity_id, parse_state(state.as_deref()));
                        crate::sys::agents::record_session_update(
                            activity_id,
                            parse_source(s.as_deref().or(source.as_deref())),
                            "Hook",
                            parse_state(state.as_deref()),
                            d,
                            0,
                            *hwnd,
                        );
                    }
                }
                IpcMessage::Clear { .. } => {}
            }
            let approval = matches!(&msg, IpcMessage::Activity { actions, .. } if actions.iter().any(|action| matches!(action.id.as_str(), "allow" | "open_codex")));
            match send_to_pipe(&msg, wants_reply) {
                Ok(Some(resp)) if wants_reply => pipe_reply = Some(resp),
                Ok(None) if wants_reply => crate::sys::agents::log_approval_transport("native_fallback_no_reply", None),
                Err(error) if approval => crate::sys::agents::log_approval_transport("approval_ipc_failed", error.raw_os_error()),
                _ => {}
            }
        }
        if let (Some(raw_reply), Some(expected_id)) = (pipe_reply, expected_reply_id) {
            if let Some(out) = permission_hook_reply(parse_source(source.as_deref()), &ev_label, &expected_id, &raw_reply) {
                println!("{out}");
                return true;
            }
        }
        // Always output valid non-blocking JSON so agent hook parsers allow/fall back cleanly.
        let reply = hook_stdout_reply(source.as_deref(), Some(&ev_label));
        println!("{reply}");
        return true;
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
                    telemetry: AgentTelemetry::default(),
                    observed_ms: None,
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
    send_to_pipe_at(PIPE_NAME, msg, wait_reply)
}

fn send_to_pipe_at(pipe_name: &str, msg: &IpcMessage, wait_reply: bool) -> std::io::Result<Option<String>> {
    let mut payload = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    payload.push(b'\n');

    let mut attempts = 0;
    let mut file = loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(file) => break file,
            Err(error) if attempts < (if wait_reply { 20 } else { 8 }) && matches!(error.raw_os_error(), Some(2 | 231)) => {
                // The listener may still be creating its next pipe instance.
                attempts += 1;
                thread::sleep(Duration::from_millis(40));
            }
            Err(error) => return Err(error),
        }
    };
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

pub fn focus_window_or_open_url(hwnd: Option<isize>, url: Option<&str>) -> bool {
    if let Some(raw) = hwnd {
        let target = HWND(raw as *mut core::ffi::c_void);
        unsafe {
            if IsWindow(target).as_bool() {
                if IsIconic(target).as_bool() {
                    let _ = ShowWindow(target, SW_RESTORE);
                }
                let _ = BringWindowToTop(target);
                let _ = SetForegroundWindow(target);
                return true;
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
            return true;
        }
    }
    false
}

fn short_file_label(path: &str) -> String {
    let norm = path.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else if let Some(last) = parts.last() {
        (*last).to_string()
    } else {
        path.to_string()
    }
}

fn truncate_detail(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let trimmed = clean.trim();
    if trimmed.chars().count() > max_chars {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    } else {
        trimmed.to_string()
    }
}

// Codex hooks do not normally carry usage. Read a bounded tail of the matching
// local session log, retaining only usage and model fields.
fn codex_session_telemetry(session: &str) -> AgentTelemetry {
    use std::io::{Seek, SeekFrom};
    let mut result = AgentTelemetry::default();
    if session.len() > 80 || session.len() < 8 ||
        !session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return result;
    }
    let home = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| std::path::PathBuf::from(p).join(".codex")));
    let Some(root) = home.map(|p| p.join("sessions")) else { return result; };
    let Ok(root) = root.canonicalize() else { return result; };
    fn newest_dirs(path: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut dirs: Vec<_> = std::fs::read_dir(path).into_iter().flatten()
            .filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path()).collect();
        dirs.sort_by(|a, b| b.cmp(a));
        dirs
    }
    let suffix = format!("{session}.jsonl");
    let mut found = None;
    let mut days_left = 7;
    'search: for year in newest_dirs(&root).into_iter().take(2) {
        for month in newest_dirs(&year).into_iter().take(2) {
            for day in newest_dirs(&month).into_iter().take(days_left) {
                days_left -= 1;
                let Ok(files) = std::fs::read_dir(day) else { continue; };
                for entry in files.flatten() {
                    if entry.file_name().to_string_lossy().ends_with(&suffix) {
                        if let Ok(path) = entry.path().canonicalize() {
                            if path.starts_with(&root) { found = Some(path); break 'search; }
                        }
                    }
                }
            }
        }
    }
    let Some(path) = found else { return result; };
    let Ok(mut file) = std::fs::File::open(path) else { return result; };
    let Ok(meta) = file.metadata() else { return result; };
    if file.seek(SeekFrom::Start(meta.len().saturating_sub(256 * 1024))).is_err() { return result; }
    let mut bytes = Vec::new();
    if file.take(256 * 1024).read_to_end(&mut bytes).is_err() { return result; }
    let tail = String::from_utf8_lossy(&bytes);
    for line in tail.lines() {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else { continue; };
        let payload = &entry["payload"];
        if entry["type"] == "turn_context" {
            if let Some(model) = payload["model"].as_str() { result.model = Some(model.to_owned()); }
        }
        if entry["type"] != "event_msg" || payload["type"] != "token_count" { continue; }
        let info = &payload["info"];
        let total = &info["total_token_usage"];
        result.input_tokens = total["input_tokens"].as_u64().or(result.input_tokens);
        result.output_tokens = total["output_tokens"].as_u64().or(result.output_tokens);
        result.cached_tokens = total["cached_input_tokens"].as_u64().or(result.cached_tokens);
        if let (Some(used), Some(window)) = (info["last_token_usage"]["total_tokens"].as_f64(), info["model_context_window"].as_f64()) {
            if window > 0.0 && used >= 0.0 { result.context_percent = Some((used / window * 100.0).clamp(0.0, 100.0) as f32); }
        }
        for (key, secondary) in [("primary", false), ("secondary", true)] {
            let limit = &payload["rate_limits"][key];
            let percent = limit["used_percent"].as_f64().filter(|v| (0.0..=100.0).contains(v)).map(|v| v as f32);
            let reset = limit["resets_at"].as_u64().map(|v| format!("Unix time {v}"));
            if secondary {
                result.secondary_limit_percent = percent.or(result.secondary_limit_percent);
                result.secondary_limit_reset = reset.or(result.secondary_limit_reset);
            } else {
                result.limit_percent = percent.or(result.limit_percent);
                result.limit_reset = reset.or(result.limit_reset);
            }
        }
    }
    result
}

fn hook_event_name(parsed: &serde_json::Value, event_hint: Option<&str>) -> String {
    event_hint.or_else(|| {
        ["hook_event_name", "hookEventName", "agent_action_name", "event"]
            .iter().find_map(|key| parsed.get(*key).and_then(|v| v.as_str()))
    }).unwrap_or("").trim().to_ascii_lowercase()
}

/// These calls can require structured input or scoped grants that the binary hook
/// response cannot express. Let Codex present its native controls.
pub fn codex_native_input_tool(tool: &str) -> bool {
    let name = tool.rsplit("__").next().unwrap_or(tool).to_ascii_lowercase();
    matches!(name.as_str(), "request_permissions" | "request_user_input" | "request_user_input_async" | "exit_plan_mode" | "request_user_confirmation")
}

fn native_approval_id(session: &str, parsed: &serde_json::Value, tool: &str) -> String {
    let key = parsed.get("tool_use_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(tool);
    format!("{session}:approval:native:{key}")
}

fn codex_native_input_action() -> IpcAction {
    IpcAction { id: "open_codex".into(), label: "Open Codex".into(), primary: false, destructive: false }
}

fn permission_hook_reply(source: LiveSource, event: &str, expected_id: &str, raw_reply: &str) -> Option<String> {
    if !matches!(source, LiveSource::Codex | LiveSource::Claude) || !event.eq_ignore_ascii_case("permissionrequest") { return None; }
    let reply: IpcReply = serde_json::from_str(raw_reply).ok()?;
    if reply.id != expected_id { return None; }
    let decision = match reply.action.as_str() {
        "allow" => serde_json::json!({ "behavior": "allow" }),
        "deny" => serde_json::json!({ "behavior": "deny", "message": "Denied from Kaze" }),
        _ => return None,
    };
    Some(serde_json::json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } }).to_string())
}

/// Returns a valid non-blocking JSON response for `--hook-stdin` so gating hooks
/// (e.g., Cursor `beforeShellExecution`, Gemini CLI `BeforeTool`) always allow execution.
pub fn hook_stdout_reply(source_opt: Option<&str>, event_hint: Option<&str>) -> &'static str {
    let source = parse_source(source_opt);
    let ev = event_hint.unwrap_or("").trim().to_ascii_lowercase();
    match source {
        LiveSource::Cursor => match ev.as_str() {
            "beforeshellexecution" | "beforereadfile" | "pretooluse" => r#"{"permission":"allow"}"#,
            "beforesubmitprompt" => r#"{"continue":true}"#,
            _ => "{}",
        },
        LiveSource::Gemini => match ev.as_str() {
            "beforetool" => r#"{"decision":"allow"}"#,
            _ => "{}",
        },
        _ => "{}",
    }
}

/// Converts a hook JSON payload (Antigravity, Claude Code, Codex, Cursor, Gemini CLI,
/// GitHub Copilot, or Windsurf Cascade stdin) into one or more rich `IpcMessage` updates
/// with real tool/file details and step/todo/plan progress.
pub fn parse_hook_stdin_messages(
    source_opt: Option<&str>,
    event_hint: Option<&str>,
    raw_json: &str,
) -> Vec<IpcMessage> {
    let observed_ms = Some(crate::sys::agents::now_unix_ms());
    let source = parse_source(source_opt);
    let src_id = match source {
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
    };
    let title = source.label().to_string();

    let parsed: serde_json::Value =
        serde_json::from_str(raw_json.trim()).unwrap_or(serde_json::Value::Null);
    // Keep concurrent conversations from the same provider independent.
    let session = ["session_id", "sessionId", "conversation_id", "conversationId", "thread_id", "threadId", "trajectory_id", "trajectoryId", "cascade_id", "cascadeId"]
        .iter().find_map(|k| parsed.get(*k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
        .or_else(|| parsed.get("telemetry").and_then(|v| v.get("session")).and_then(|v| v.as_str()).filter(|s| !s.is_empty()));
    let act_id = crate::sys::agents::hook_activity_id(source, session);
    let event_name = hook_event_name(&parsed, event_hint);
    let codex_native_tool = (source == LiveSource::Codex).then(|| parsed.get("tool_name").and_then(|v| v.as_str()).filter(|tool| codex_native_input_tool(tool))).flatten();

    if let Some(tool) = codex_native_tool.filter(|_| matches!(event_name.as_str(), "pretooluse" | "permissionrequest")) {
        return vec![IpcMessage::Activity {
            telemetry: AgentTelemetry { session: session.map(str::to_string), hook_event: Some(event_name.clone()), tool: Some(tool.to_string()), ..AgentTelemetry::default() },
            observed_ms,
            id: native_approval_id(&act_id, &parsed, tool),
            source: Some(src_id.to_string()), state: Some("waiting".into()), title,
            detail: Some(if tool.ends_with("request_permissions") { "Review requested permissions in Codex" } else { "Respond in Codex" }.into()),
            progress: None, actions: vec![codex_native_input_action()], hwnd: None, url: None, wait_reply: false,
        }];
    }

    // Stop / finish -> clear active card & any passive card, then pop done banner
    if matches!(
        event_name.as_str(),
        "stop" | "agentstop" | "sessionend" | "session_end" | "interrupt" | "afteragent" | "post_cascade_response" | "post_cascade_response_with_transcript"
    ) {
        return vec![
            IpcMessage::Clear { id: act_id.clone() },
            IpcMessage::Clear {
                id: format!("{src_id}-passive"),
            },
            IpcMessage::Event {
                id: Some(format!("{act_id}:done")),
                source: Some(src_id.to_string()),
                state: Some("done".to_string()),
                title,
                detail: Some("Task complete".to_string()),
                progress: None,
                priority: Some(5),
                ttl_ms: Some(4500),
                sticky: false,
                actions: Vec::new(),
                hwnd: None,
                url: None,
                wait_reply: false,
            },
        ];
    }

    // Notification / permission approval / waiting for user input
    if matches!(
        event_name.as_str(),
        "notification" | "ask" | "permissionrequest"
    ) {
        let tool_hint = parsed
            .get("tool_name")
            .or_else(|| parsed.get("toolName"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let requires_native_input = source == LiveSource::Claude
            && tool_hint.is_some_and(|tool| matches!(tool.to_ascii_lowercase().as_str(), "askuserquestion" | "exitplanmode"));
        let is_permission = event_name == "permissionrequest" && matches!(source, LiveSource::Codex | LiveSource::Claude) && !requires_native_input;
        let msg = parsed
            .get("message")
            .or_else(|| parsed.get("detail"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| truncate_detail(s, 48))
            .or_else(|| {
                let request = parsed.get("tool_input").and_then(|input| {
                    input.get("description").or_else(|| input.get("command")).or_else(|| input.get("file_path")).and_then(|v| v.as_str())
                });
                tool_hint.map(|tool| match request {
                    Some(request) => truncate_detail(&format!("{tool}: {request}"), 120),
                    None => format!("Approve {tool}?"),
                })
            })
            .unwrap_or_else(|| {
                if is_permission {
                    "Permission requested".to_string()
                } else {
                    "Needs your input".to_string()
                }
            });
        let msg = if requires_native_input { "Answer the question or review the plan in Claude".into() } else { msg };
        let actions = if is_permission {
            vec![
                IpcAction {
                    id: "allow".to_string(),
                    label: "Allow".to_string(),
                    primary: true,
                    destructive: false,
                },
                IpcAction {
                    id: "deny".to_string(),
                    label: "Deny".to_string(),
                    primary: false,
                    destructive: true,
                },
            ]
        } else {
            Vec::new()
        };
        let request_id = if is_permission {
            format!("{act_id}:approval:{}:{}:{}", std::process::id(), crate::sys::agents::now_unix_ms(), APPROVAL_SEQUENCE.fetch_add(1, Ordering::Relaxed))
        } else { act_id };
        return vec![IpcMessage::Activity {
            telemetry: AgentTelemetry { session: session.map(str::to_string), hook_event: Some(event_name.clone()), tool: tool_hint.map(str::to_string), ..AgentTelemetry::default() },
            observed_ms,
            id: request_id,
            source: Some(src_id.to_string()),
            state: Some("waiting".to_string()),
            title,
            detail: Some(msg),
            progress: None,
            actions,
            hwnd: None,
            url: None,
            wait_reply: is_permission,
        }];
    }

    // Extract tool call details across all supported agents:
    // - Antigravity: `toolCall.name` / `toolCall.args`
    // - Claude / Codex: `tool_name` / `tool_input`
    // - Gemini CLI: `toolName` / `toolInput`
    // - Copilot: `toolName` / `toolArgs` (may be a JSON string or object)
    // - Windsurf Cascade: `tool_info` (`FilePath`, `CommandLine`, etc.)
    // - Cursor: top-level `file_path` / `command`
    let tool_call_obj = parsed.get("toolCall");
    let tool_info_obj = parsed.get("tool_info");
    let tool_name = tool_call_obj
        .and_then(|tc| tc.get("name"))
        .or_else(|| parsed.get("toolName"))
        .or_else(|| parsed.get("tool_name"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let parsed_tool_args: Option<serde_json::Value> = parsed
        .get("toolArgs")
        .and_then(|v| match v {
            serde_json::Value::String(s) => serde_json::from_str(s).ok(),
            other => Some(other.clone()),
        });
    let tool_input = tool_call_obj
        .and_then(|tc| tc.get("args"))
        .or_else(|| parsed.get("toolInput"))
        .or_else(|| parsed.get("tool_input"))
        .or(tool_info_obj)
        .or(parsed_tool_args.as_ref())
        .unwrap_or(&parsed);

    let parse_step_progress = |arr: &[serde_json::Value], title_keys: &[&str]| -> (Option<f32>, String) {
        let total = arr.len().max(1);
        let done = arr
            .iter()
            .filter(|s| {
                matches!(
                    s.get("status").and_then(|x| x.as_str()),
                    Some("done" | "skipped" | "completed")
                )
            })
            .count();
        let prog = (done as f32 / total as f32).clamp(0.0, 1.0);
        let active = arr
            .iter()
            .enumerate()
            .find(|(_, s)| s.get("status").and_then(|x| x.as_str()) == Some("in_progress"));
        let label = if let Some((idx, s)) = active {
            let st = title_keys
                .iter()
                .find_map(|k| s.get(*k).and_then(|x| x.as_str()))
                .unwrap_or("Working");
            truncate_detail(&format!("Step {}/{total}: {st}", idx + 1), 48)
        } else if done == total {
            "All steps complete".to_string()
        } else {
            format!("{done}/{total} steps done")
        };
        (Some(if done == total { 1.0 } else { prog }), label)
    };

    let tn = tool_name.to_ascii_lowercase();
    let path = tool_input
        .get("Path")
        .or_else(|| tool_input.get("FilePath"))
        .or_else(|| tool_input.get("file_path"))
        .or_else(|| tool_input.get("filePath"))
        .or_else(|| tool_input.get("path"))
        .or_else(|| parsed.get("file_path"))
        .and_then(|v| v.as_str());
    let summary = tool_input
        .get("toolSummary")
        .or_else(|| tool_input.get("description"))
        .and_then(|v| v.as_str());
    let cmd = tool_input
        .get("CommandLine")
        .or_else(|| tool_input.get("command_line"))
        .or_else(|| tool_input.get("command"))
        .or_else(|| parsed.get("command"))
        .and_then(|v| v.as_str());
    let query = tool_input
        .get("query")
        .or_else(|| tool_input.get("pattern"))
        .and_then(|v| v.as_str());

    let mut progress: Option<f32> = None;
    let mut state_str = "working";
    let mut detail = if tn == "update_steps" {
        if let Some(steps) = tool_input.get("steps").and_then(|v| v.as_array()) {
            let (p, label) = parse_step_progress(steps, &["title", "content", "step"]);
            progress = p;
            label
        } else {
            "Updating plan…".to_string()
        }
    } else if tn == "todowrite" {
        if let Some(todos) = tool_input.get("todos").and_then(|v| v.as_array()) {
            let (p, label) = parse_step_progress(todos, &["content", "title", "step"]);
            progress = p;
            label
        } else {
            "Updating plan…".to_string()
        }
    } else if tn == "update_plan" {
        if let Some(plan) = tool_input.get("plan").and_then(|v| v.as_array()) {
            let (p, label) = parse_step_progress(plan, &["step", "title", "content"]);
            progress = p;
            label
        } else {
            "Updating plan…".to_string()
        }
    } else if !tn.is_empty() {
        if tn.contains("read_file") || tn == "read" || tn == "view_file" || tn == "view" {
            path.map(|p| format!("Reading {}", short_file_label(p)))
                .unwrap_or_else(|| "Reading file…".to_string())
        } else if tn.contains("edit_file")
            || tn == "edit"
            || tn.contains("multiedit")
            || tn == "replace"
            || tn == "apply_patch"
            || tn == "str_replace"
        {
            path.map(|p| format!("Editing {}", short_file_label(p)))
                .unwrap_or_else(|| "Editing file…".to_string())
        } else if tn.contains("write_file") || tn == "write" || tn == "create_file" {
            path.map(|p| format!("Writing {}", short_file_label(p)))
                .unwrap_or_else(|| "Writing file…".to_string())
        } else if tn.contains("run_command")
            || tn.contains("run_shell_command")
            || tn == "bash"
            || tn == "shell"
            || tn == "exec_command"
            || tn == "powershell"
            || tn == "terminal"
        {
            if let Some(s) = summary {
                truncate_detail(&format!("Running: {s}"), 48)
            } else if let Some(c) = cmd {
                truncate_detail(&format!("Running {c}"), 48)
            } else {
                "Running command…".to_string()
            }
        } else if tn.contains("grep") || tn.contains("ripgrep") {
            query
                .map(|q| truncate_detail(&format!("Searching: {q}"), 48))
                .unwrap_or_else(|| "Searching code…".to_string())
        } else if tn.contains("glob") || tn.contains("find_files") || tn.contains("list_dir") {
            query
                .or(path)
                .map(|q| truncate_detail(&format!("Finding {q}"), 48))
                .unwrap_or_else(|| "Scanning files…".to_string())
        } else if tn.contains("search_web") || tn.contains("websearch") || tn.contains("web_search")
        {
            query
                .map(|q| truncate_detail(&format!("Searching: {q}"), 48))
                .unwrap_or_else(|| "Searching the web…".to_string())
        } else if tn.contains("webfetch") || tn.contains("web_fetch") {
            "Fetching web page…".to_string()
        } else if tn.contains("ask_question") || tn.contains("ask_user") {
            state_str = "waiting";
            "Waiting for your answer".to_string()
        } else {
            truncate_detail(&format!("Using {tool_name}"), 48)
        }
    } else {
        match event_name.as_str() {
            "beforeshellexecution" | "pre_run_command" => {
                if let Some(c) = cmd {
                    truncate_detail(&format!("Running {c}"), 48)
                } else {
                    "Running command…".to_string()
                }
            }
            "beforereadfile" | "pre_read_code" => path
                .map(|p| format!("Reading {}", short_file_label(p)))
                .unwrap_or_else(|| "Reading file…".to_string()),
            "afterfileedit" | "pre_write_code" => path
                .map(|p| format!("Editing {}", short_file_label(p)))
                .unwrap_or_else(|| "Editing file…".to_string()),
            "pre_mcp_tool_use" => "Using MCP tool…".to_string(),
            _ => "Working…".to_string(),
        }
    };

    if matches!(event_name.as_str(), "posttooluse" | "posttoolusefailure") {
        let failed = event_name == "posttoolusefailure"
            || parsed.get("tool_response").and_then(|v| v.get("is_error")).and_then(|v| v.as_bool()) == Some(true);
        state_str = if failed { "error" } else { "working" };
        detail = if tool_name.is_empty() {
            if failed { "Tool failed" } else { "Tool finished" }.to_string()
        } else {
            truncate_detail(&format!("{} {tool_name}", if failed { "Failed" } else { "Finished" }), 48)
        };
        progress = None;
    }

    let string_field = |keys: &[&str]| keys.iter().find_map(|k| parsed.get(*k).and_then(|v| v.as_str())).map(str::to_string);
    let usage = parsed.get("usage").unwrap_or(&serde_json::Value::Null);
    let number = |keys: &[&str]| keys.iter().find_map(|k| usage.get(*k).and_then(|v| v.as_u64()));
    let mut telemetry = AgentTelemetry {
        session: session.map(str::to_string),
        hook_event: Some(event_name.clone()),
        project: string_field(&["cwd", "workspaceRoot", "workspace_root"]),
        model: string_field(&["model", "model_name"]),
        tool: if tool_name.is_empty() { None } else { Some(tool_name.to_string()) },
        input_tokens: number(&["input_tokens", "inputTokens"]),
        output_tokens: number(&["output_tokens", "outputTokens"]),
        cached_tokens: number(&["cached_input_tokens", "cache_read_input_tokens", "cachedTokens"]),
        ..AgentTelemetry::default()
    };
    if source == LiveSource::Codex && event_name == "pretooluse" {
        if let Some(session) = session {
            let local = codex_session_telemetry(session);
            telemetry.model = telemetry.model.or(local.model);
            telemetry.input_tokens = telemetry.input_tokens.or(local.input_tokens);
            telemetry.output_tokens = telemetry.output_tokens.or(local.output_tokens);
            telemetry.cached_tokens = telemetry.cached_tokens.or(local.cached_tokens);
            telemetry.context_percent = local.context_percent;
            telemetry.limit_percent = local.limit_percent;
            telemetry.limit_reset = local.limit_reset;
            telemetry.secondary_limit_percent = local.secondary_limit_percent;
            telemetry.secondary_limit_reset = local.secondary_limit_reset;
        }
    }
    // Integrations may provide explicit normalized metrics in addition to native hook fields.
    if let Some(metrics) = parsed.get("telemetry") {
        if let Ok(reported) = serde_json::from_value::<AgentTelemetry>(metrics.clone()) {
            telemetry.session = reported.session.or(telemetry.session);
            telemetry.project = reported.project.or(telemetry.project);
            telemetry.model = reported.model.or(telemetry.model);
            telemetry.tool = reported.tool.or(telemetry.tool);
            telemetry.input_tokens = reported.input_tokens.or(telemetry.input_tokens);
            telemetry.output_tokens = reported.output_tokens.or(telemetry.output_tokens);
            telemetry.cached_tokens = reported.cached_tokens.or(telemetry.cached_tokens);
            telemetry.context_percent = reported.context_percent.filter(|v| v.is_finite() && (0.0..=100.0).contains(v));
            telemetry.limit_percent = reported.limit_percent.filter(|v| v.is_finite() && (0.0..=100.0).contains(v));
            telemetry.limit_reset = reported.limit_reset;
            telemetry.secondary_limit_percent = reported.secondary_limit_percent.filter(|v| v.is_finite() && (0.0..=100.0).contains(v));
            telemetry.secondary_limit_reset = reported.secondary_limit_reset;
        }
    }
    let activity = IpcMessage::Activity {
        telemetry,
        observed_ms,
        id: act_id.clone(),
        source: Some(src_id.to_string()),
        state: Some(state_str.to_string()),
        title,
        detail: Some(detail),
        progress,
        actions: Vec::new(),
        hwnd: None,
        url: None,
        wait_reply: false,
    };
    if let Some(tool) = codex_native_tool.filter(|_| matches!(event_name.as_str(), "posttooluse" | "posttoolusefailure")) {
        let id = native_approval_id(&act_id, &parsed, tool);
        let fallback = format!("{act_id}:approval:native:{tool}");
        let mut messages = vec![IpcMessage::Clear { id: id.clone() }];
        if id != fallback { messages.push(IpcMessage::Clear { id: fallback }); }
        messages.push(activity);
        messages
    } else { vec![activity] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_structured_requests_open_native_controls_without_a_hook_decision() {
        for tool in ["request_permissions", "request_user_input", "request_user_input_async", "exit_plan_mode"] {
            let payload = serde_json::json!({"session_id":"thread", "tool_name": tool, "tool_use_id":"call-1"}).to_string();
            for event in ["PreToolUse", "PermissionRequest"] {
                let messages = parse_hook_stdin_messages(Some("codex"), Some(event), &payload);
                assert!(matches!(&messages[0], IpcMessage::Activity { id, actions, wait_reply: false, state: Some(state), .. } if id.ends_with(":approval:native:call-1") && state == "waiting" && actions.len() == 1 && actions[0].id == "open_codex"));
            }
            let messages = parse_hook_stdin_messages(Some("codex"), Some("PostToolUse"), &payload);
            assert!(matches!(&messages[0], IpcMessage::Clear { id } if id.ends_with(":approval:native:call-1")));
            assert!(matches!(messages.last(), Some(IpcMessage::Activity { state: Some(state), .. }) if state == "working"));
        }
        assert_eq!(hook_stdout_reply(Some("codex"), Some("PermissionRequest")), "{}");
    }

    #[test]
    fn hook_sessions_are_distinct_and_report_available_metrics() {
        let a = parse_hook_stdin_messages(Some("codex"), Some("PreToolUse"),
            r#"{"session_id":"one","cwd":"D:/repo","model":"test","tool_name":"Bash","tool_input":{"command":"cargo test"},"telemetry":{"limit_percent":75,"context_percent":42}}"#);
        let b = parse_hook_stdin_messages(Some("codex"), Some("Stop"), r#"{"session_id":"two"}"#);
        let c = parse_hook_stdin_messages(Some("codex"), Some("Stop"), r#"{"session_id":"one"}"#);
        match (&a[0], &b[0], &c[0]) {
            (IpcMessage::Activity { id, telemetry, .. }, IpcMessage::Clear { id: other }, IpcMessage::Clear { id: same }) => {
                assert_ne!(id, other);
                assert_eq!(id, same);
                assert_eq!(telemetry.limit_percent, Some(75.0));
                assert_eq!(telemetry.model.as_deref(), Some("test"));
            }
            _ => panic!("unexpected hook messages"),
        }
    }

    #[test]
    fn permission_requests_are_independent_even_within_one_session() {
        let input = r#"{"session_id":"shared","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"echo test"}}"#;
        let mut first = parse_hook_stdin_messages(Some("codex"), None, input);
        let mut second = parse_hook_stdin_messages(Some("codex"), None, input);
        let IpcMessage::Activity { id: a, .. } = first.remove(0) else { panic!("expected activity") };
        let IpcMessage::Activity { id: b, .. } = second.remove(0) else { panic!("expected activity") };
        assert_ne!(a, b);
        assert_eq!(crate::sys::agents::hook_session_id(&a), crate::sys::agents::hook_session_id(&b));
        let raw = serde_json::to_string(&IpcReply { id: a.clone(), action: "allow".into() }).unwrap();
        assert!(permission_hook_reply(LiveSource::Codex, "permissionrequest", &b, &raw).is_none());
        assert!(permission_hook_reply(LiveSource::Codex, "notification", &a, &raw).is_none());
    }

    // Run the real Windows named-pipe server and client against a unique private pipe.
    // The request is synthetic; no connected agent or running overlay is involved.
    #[test]
    fn permission_decisions_traverse_the_named_pipe_for_both_agents() {
        for (source, action) in [("codex", "allow"), ("codex", "deny"), ("claude", "allow"), ("claude", "deny")] {
            let payload = r#"{"session_id":"synthetic","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"description":"Synthetic approval test"}}"#;
            let mut messages = parse_hook_stdin_messages(Some(source), None, payload);
            let message = messages.remove(0);
            let IpcMessage::Activity { id, .. } = &message else { panic!("expected activity") };
            let expected_id = id.clone();
            let pipe_name = format!(r"\\.\pipe\kaze-test-{}-{}", std::process::id(), APPROVAL_SEQUENCE.fetch_add(1, Ordering::Relaxed));
            let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = unsafe {
                CreateNamedPipeW(windows::core::PCWSTR(wide.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 8192, 8192, 0, None)
            };
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            let bridge = IpcBridge::new();
            let queue = bridge.queue.clone();
            let raw_handle = handle.0 as isize;
            let server = thread::spawn(move || {
                let handle = HANDLE(raw_handle as *mut core::ffi::c_void);
                let connected = unsafe { ConnectNamedPipe(handle, None).is_ok() || windows::Win32::Foundation::GetLastError().0 == 535 };
                assert!(connected);
                handle_pipe_client(handle, 0, queue);
            });
            let client = thread::spawn(move || send_to_pipe_at(&pipe_name, &message, true).unwrap());
            let deadline = Instant::now() + Duration::from_secs(5);
            let request = loop {
                if let Some(command) = bridge.drain().pop() { break command; }
                assert!(Instant::now() < deadline, "permission request did not reach the UI queue");
                thread::sleep(Duration::from_millis(10));
            };
            let IpcCommand::Activity { activity, reply_tx: Some(tx) } = request else { panic!("expected pending approval") };
            assert_eq!(activity.id, expected_id);
            bridge.register_reply(activity.id.clone(), tx);
            assert!(bridge.send_reply(&activity.id, action));
            let response = client.join().unwrap().expect("hook did not receive the decision");
            server.join().unwrap();
            assert!(bridge.drain().iter().any(|command| matches!(command, IpcCommand::ReplyFinished { id, action: Some(sent), delivered: true } if id == &expected_id && sent == action)));
            let output = permission_hook_reply(parse_source(Some(source)), "permissionrequest", &expected_id, &response).expect("decision JSON missing");
            let parsed: serde_json::Value = serde_json::from_str(&output).unwrap();
            assert_eq!(parsed["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
            assert_eq!(parsed["hookSpecificOutput"]["decision"]["behavior"], action);
        }
    }

    #[test]
    fn disconnected_permission_client_expires_without_a_decision() {
        let message = parse_hook_stdin_messages(Some("codex"), Some("PermissionRequest"), r#"{"session_id":"expired","tool_name":"Bash"}"#).remove(0);
        let IpcMessage::Activity { id, .. } = &message else { panic!("expected activity") };
        let expected_id = id.clone();
        let pipe_name = format!(r"\\.\pipe\kaze-test-expiry-{}-{}", std::process::id(), APPROVAL_SEQUENCE.fetch_add(1, Ordering::Relaxed));
        let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateNamedPipeW(windows::core::PCWSTR(wide.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 8192, 8192, 0, None)
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        let bridge = IpcBridge::new();
        let queue = bridge.queue.clone();
        let raw_handle = handle.0 as isize;
        let server = thread::spawn(move || {
            let handle = HANDLE(raw_handle as *mut core::ffi::c_void);
            assert!(unsafe { ConnectNamedPipe(handle, None).is_ok() || windows::Win32::Foundation::GetLastError().0 == 535 });
            handle_pipe_client(handle, 0, queue);
        });
        // Closing this client simulates Codex cancelling or timing out its hook.
        let mut client = std::fs::OpenOptions::new().read(true).write(true).open(&pipe_name).unwrap();
        let mut payload = serde_json::to_vec(&message).unwrap();
        payload.push(b'\n');
        client.write_all(&payload).unwrap();
        client.flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let request = loop {
            if let Some(cmd) = bridge.drain().pop() { break cmd; }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        let IpcCommand::Activity { activity, reply_tx: Some(tx) } = request else { panic!("expected approval") };
        bridge.register_reply(activity.id.clone(), tx);
        drop(client);
        let completed = loop {
            if let Some(cmd) = bridge.drain().pop() { break cmd; }
            assert!(Instant::now() < deadline, "disconnected client was not detected");
            thread::sleep(Duration::from_millis(10));
        };
        assert!(matches!(completed, IpcCommand::ReplyFinished { id, action: None, delivered: false } if id == expected_id));
        assert!(!bridge.send_reply(&expected_id, "allow"));
        server.join().unwrap();
    }

    #[test]
    fn claude_tools_requiring_structured_input_keep_the_native_prompt() {
        for tool in ["AskUserQuestion", "ExitPlanMode"] {
            let payload = format!(r#"{{"session_id":"claude-session","tool_name":"{tool}"}}"#);
            let messages = parse_hook_stdin_messages(Some("claude"), Some("PermissionRequest"), &payload);
            assert!(matches!(&messages[0], IpcMessage::Activity { wait_reply: false, actions, state: Some(state), .. } if actions.is_empty() && state == "waiting"));
        }
    }

    #[test]
    fn each_agent_turn_completion_clears_its_own_activity() {
        for (source, start, stop, key) in [
            ("codex", "UserPromptSubmit", "Stop", "session_id"),
            ("codex", "PreToolUse", "Interrupt", "session_id"),
            ("claude", "PreToolUse", "SessionEnd", "session_id"),
            ("antigravity", "PreInvocation", "Stop", "conversationId"),
            ("cursor", "beforeSubmitPrompt", "stop", "conversation_id"),
            ("gemini", "BeforeAgent", "AfterAgent", "session_id"),
            ("copilot", "userPromptSubmitted", "agentStop", "sessionId"),
            ("windsurf", "pre_user_prompt", "post_cascade_response", "trajectory_id"),
        ] {
            let payload = format!(r#"{{"{key}":"session-one"}}"#);
            let begin = parse_hook_stdin_messages(Some(source), Some(start), &payload);
            let end = parse_hook_stdin_messages(Some(source), Some(stop), &payload);
            assert!(matches!((&begin[0], &end[0]), (IpcMessage::Activity { id: a, .. }, IpcMessage::Clear { id: b }) if a == b), "{source} {stop}");
            assert!(matches!(&end[2], IpcMessage::Event { state: Some(state), .. } if state == "done"));
        }
    }

    #[test]
    fn permission_and_tool_failure_are_distinct() {
        let waiting = parse_hook_stdin_messages(Some("codex"), Some("PermissionRequest"), r#"{"tool_name":"Bash"}"#);
        let failed = parse_hook_stdin_messages(Some("claude"), Some("PostToolUseFailure"), r#"{"tool_name":"Bash"}"#);
        assert!(matches!(
            &waiting[0],
            IpcMessage::Activity { state: Some(s), wait_reply: true, actions, detail: Some(d), .. }
                if s == "waiting" && actions.len() == 2 && actions[0].id == "allow" && actions[1].id == "deny" && d.contains("Bash")
        ));
        assert!(matches!(&failed[0], IpcMessage::Activity { state: Some(s), .. } if s == "error"));
    }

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

    #[test]
    fn parses_antigravity_and_claude_hook_stdin_details_and_steps() {
        let edit_json = r#"{"hookEventName":"PreToolUse","toolName":"edit_file","toolInput":{"Path":"D:\\repo\\src\\render\\today.rs"}}"#;
        let msgs = parse_hook_stdin_messages(Some("antigravity"), Some("PreToolUse"), edit_json);
        assert_eq!(msgs.len(), 1);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, state, .. } => {
                assert_eq!(title, "Antigravity");
                assert_eq!(detail.as_deref(), Some("Editing render/today.rs"));
                assert_eq!(state.as_deref(), Some("working"));
            }
            _ => panic!("expected activity"),
        }

        let steps_json = r#"{"toolName":"update_steps","toolInput":{"steps":[{"title":"Inspect","status":"done"},{"title":"Fix UI","status":"in_progress"},{"title":"Test","status":"pending"},{"title":"Ship","status":"pending"}]}}"#;
        let msgs = parse_hook_stdin_messages(Some("antigravity"), Some("PreToolUse"), steps_json);
        match &msgs[0] {
            IpcMessage::Activity { detail, progress, .. } => {
                assert_eq!(detail.as_deref(), Some("Step 2/4: Fix UI"));
                assert_eq!(*progress, Some(0.25));
            }
            _ => panic!("expected activity"),
        }

        let claude_bash = r#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"cargo test --release"}}"#;
        let msgs = parse_hook_stdin_messages(Some("claude"), None, claude_bash);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Claude");
                assert_eq!(detail.as_deref(), Some("Running cargo test --release"));
            }
            _ => panic!("expected activity"),
        }

        let stop = parse_hook_stdin_messages(Some("antigravity"), Some("Stop"), "{}");
        assert_eq!(stop.len(), 3);
        assert!(matches!(&stop[0], IpcMessage::Clear { id } if id == "hook:antigravity:default"));
        assert!(matches!(&stop[1], IpcMessage::Clear { id } if id == "antigravity-passive"));
        assert!(matches!(&stop[2], IpcMessage::Event { state: Some(s), .. } if s == "done"));

        // Exact Antigravity docs/hooks.md PreToolUse schema: `toolCall.name` + `toolCall.args`
        let real_ag = r#"{"hookEventName":"PreToolUse","lastUserInput":"Fix the lag bug","toolCall":{"id":"toolu_01","name":"run_command","args":{"CommandLine":"cargo test --release --locked","toolSummary":"Run release unit tests"}}}"#;
        let msgs = parse_hook_stdin_messages(Some("antigravity"), Some("PreToolUse"), real_ag);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Antigravity");
                assert_eq!(detail.as_deref(), Some("Running: Run release unit tests"));
            }
            _ => panic!("expected activity"),
        }

        let real_ag_steps = r#"{"hookEventName":"PreToolUse","toolCall":{"name":"update_steps","args":{"steps":[{"title":"Inspect","status":"done"},{"title":"Fix schema","status":"in_progress"},{"title":"Verify","status":"pending"}]}}}"#;
        let msgs = parse_hook_stdin_messages(Some("antigravity"), Some("PreToolUse"), real_ag_steps);
        match &msgs[0] {
            IpcMessage::Activity { detail, progress, .. } => {
                assert_eq!(detail.as_deref(), Some("Step 2/3: Fix schema"));
                assert!((progress.unwrap_or(0.0) - 1.0 / 3.0).abs() < 0.01);
            }
            _ => panic!("expected activity"),
        }

        let real_ag_pre = r#"{"hookEventName":"PreInvocation","lastUserInput":"Refactor Live page"}"#;
        let msgs = parse_hook_stdin_messages(Some("antigravity"), Some("PreInvocation"), real_ag_pre);
        match &msgs[0] {
            IpcMessage::Activity { detail, .. } => {
                assert_eq!(detail.as_deref(), Some("Working…"));
            }
            _ => panic!("expected activity"),
        }
    }

    #[test]
    fn parses_all_other_agent_hook_payloads_and_replies() {
        // Claude TodoWrite progress bar
        let claude_todo = r#"{"tool_name":"TodoWrite","tool_input":{"todos":[{"content":"Audit","status":"completed"},{"content":"Fix","status":"in_progress"}]}}"#;
        let msgs = parse_hook_stdin_messages(Some("claude"), Some("PreToolUse"), claude_todo);
        match &msgs[0] {
            IpcMessage::Activity { detail, progress, .. } => {
                assert_eq!(detail.as_deref(), Some("Step 2/2: Fix"));
                assert_eq!(*progress, Some(0.5));
            }
            _ => panic!("expected activity"),
        }

        // Codex update_plan progress bar
        let codex_plan = r#"{"tool_name":"update_plan","tool_input":{"plan":[{"step":"Read","status":"completed"},{"step":"Patch","status":"in_progress"},{"step":"Verify","status":"pending"},{"step":"Done","status":"pending"}]}}"#;
        let msgs = parse_hook_stdin_messages(Some("codex"), Some("PreToolUse"), codex_plan);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, progress, .. } => {
                assert_eq!(title, "Codex");
                assert_eq!(detail.as_deref(), Some("Step 2/4: Patch"));
                assert_eq!(*progress, Some(0.25));
            }
            _ => panic!("expected activity"),
        }

        // Cursor beforeShellExecution & allow reply
        let cursor_cmd = r#"{"hook_event_name":"beforeShellExecution","command":"npm test"}"#;
        let msgs = parse_hook_stdin_messages(Some("cursor"), Some("beforeShellExecution"), cursor_cmd);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Cursor");
                assert_eq!(detail.as_deref(), Some("Running npm test"));
            }
            _ => panic!("expected activity"),
        }
        assert_eq!(
            hook_stdout_reply(Some("cursor"), Some("beforeShellExecution")),
            r#"{"permission":"allow"}"#
        );

        // Gemini CLI BeforeTool & AfterAgent
        let gem_tool = r#"{"hookEventName":"BeforeTool","toolName":"run_shell_command","toolInput":{"command":"cargo check"}}"#;
        let msgs = parse_hook_stdin_messages(Some("gemini"), Some("BeforeTool"), gem_tool);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Gemini");
                assert_eq!(detail.as_deref(), Some("Running cargo check"));
            }
            _ => panic!("expected activity"),
        }
        assert_eq!(
            hook_stdout_reply(Some("gemini"), Some("BeforeTool")),
            r#"{"decision":"allow"}"#
        );
        let gem_done = parse_hook_stdin_messages(Some("gemini"), Some("AfterAgent"), "{}");
        assert!(matches!(&gem_done[0], IpcMessage::Clear { id } if id == "hook:gemini:default"));

        // GitHub Copilot preToolUse with stringified toolArgs
        let copilot = r#"{"toolName":"bash","toolArgs":"{\"command\":\"git status\"}"}"#;
        let msgs = parse_hook_stdin_messages(Some("copilot"), Some("preToolUse"), copilot);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Copilot");
                assert_eq!(detail.as_deref(), Some("Running git status"));
            }
            _ => panic!("expected activity"),
        }

        // Windsurf Cascade pre_write_code & post_cascade_response
        let ws = r#"{"tool_info":{"FilePath":"D:\\repo\\src\\main.rs"}}"#;
        let msgs = parse_hook_stdin_messages(Some("windsurf"), Some("pre_write_code"), ws);
        match &msgs[0] {
            IpcMessage::Activity { title, detail, .. } => {
                assert_eq!(title, "Windsurf");
                assert_eq!(detail.as_deref(), Some("Editing src/main.rs"));
            }
            _ => panic!("expected activity"),
        }
        let ws_done = parse_hook_stdin_messages(Some("windsurf"), Some("post_cascade_response"), "{}");
        assert!(matches!(&ws_done[0], IpcMessage::Clear { id } if id == "hook:windsurf:default"));
    }
}
