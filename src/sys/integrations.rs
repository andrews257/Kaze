use crate::state::LiveSource;
use serde_json::{json, Value};
use std::path::PathBuf;

pub const INTEGRATIONS_AGENTS: [LiveSource; 8] = [
    LiveSource::Claude,
    LiveSource::Codex,
    LiveSource::Antigravity,
    LiveSource::Cursor,
    LiveSource::Gemini,
    LiveSource::Copilot,
    LiveSource::Windsurf,
    LiveSource::Terminal,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrationMode {
    /// One-click automatic hook installation into the agent's config file.
    AutoHook,
    /// Copyable rule / wrapper snippet (user pastes once).
    CopySnippet,
}

pub fn integration_mode(source: LiveSource) -> IntegrationMode {
    match source {
        LiveSource::Claude
        | LiveSource::Codex
        | LiveSource::Antigravity
        | LiveSource::Cursor
        | LiveSource::Gemini
        | LiveSource::Copilot
        | LiveSource::Windsurf => IntegrationMode::AutoHook,
        _ => IntegrationMode::CopySnippet,
    }
}

pub fn agent_summary(source: LiveSource) -> &'static str {
    match source {
        LiveSource::Claude => "1-click installs live tool, todo & approval hooks in ~/.claude/settings.json",
        LiveSource::Codex => "1-click installs live tool, plan & turn hooks in ~/.codex/hooks.json",
        LiveSource::Antigravity => "1-click installs live tool, step & progress hooks in ~/.gemini/config/hooks.json",
        LiveSource::Cursor => "1-click installs live prompt, edit & shell hooks in ~/.cursor/hooks.json",
        LiveSource::Gemini => "1-click installs live tool, alert & turn hooks in ~/.gemini/settings.json",
        LiveSource::Copilot => "1-click installs live prompt, tool & session hooks in ~/.copilot/hooks/kaze.json",
        LiveSource::Windsurf => "1-click installs live Cascade hooks in ~/.codeium/windsurf/hooks.json",
        LiveSource::Terminal => "Paste once into your PowerShell profile to get `kaze-run <cmd>`",
        _ => "Send live events over \\\\.\\pipe\\kaze-ipc",
    }
}

/// Capabilities actually exposed by each integration on Windows (never overstates support).
pub fn agent_capabilities(source: LiveSource) -> &'static [&'static str] {
    match source {
        LiveSource::Antigravity => &["Live tools", "Progress", "Focus"],
        LiveSource::Claude => &["Live tools", "Progress", "Tokens", "Limits*", "Focus"],
        LiveSource::Codex => &["Live tools", "Progress", "Tokens", "Limits", "Focus"],
        LiveSource::Cursor => &["Live tools", "Focus"],
        LiveSource::Gemini => &["Live tools", "Focus"],
        LiveSource::Copilot => &["Live tools", "Focus"],
        LiveSource::Windsurf => &["Live tools", "Focus"],
        LiveSource::Terminal => &["Command status", "Alerts"],
        _ => &["IPC events"],
    }
}

pub fn kaze_exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "kaze.exe".to_string())
}

const CODEX_PACKAGE_FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";
const CODEX_EVENTS: [&str; 7] = ["UserPromptSubmit", "PreToolUse", "PostToolUse", "PermissionRequest", "Stop", "Interrupt", "SessionEnd"];

fn codex_package_registered() -> bool {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let family: Vec<u16> = CODEX_PACKAGE_FAMILY.encode_utf16().chain(Some(0)).collect();
    let mut count = 0;
    let mut len = 0;
    unsafe { GetPackagesByPackageFamily(PCWSTR(family.as_ptr()), &mut count, None, &mut len, PWSTR::null()) == ERROR_INSUFFICIENT_BUFFER && count > 0 }
}

/// Resolve the registered Store package without relying on a versioned WindowsApps path or PATH.
fn codex_package_cli() -> Option<PathBuf> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily};
    let family: Vec<u16> = CODEX_PACKAGE_FAMILY.encode_utf16().chain(Some(0)).collect();
    let mut count = 0;
    let mut len = 0;
    unsafe {
        let result = GetPackagesByPackageFamily(PCWSTR(family.as_ptr()), &mut count, None, &mut len, PWSTR::null());
        if result != ERROR_INSUFFICIENT_BUFFER || count == 0 || len == 0 { return None; }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buffer = vec![0u16; len as usize];
        if GetPackagesByPackageFamily(PCWSTR(family.as_ptr()), &mut count, Some(names.as_mut_ptr()), &mut len, PWSTR(buffer.as_mut_ptr())) != ERROR_SUCCESS { return None; }
        for name in names.into_iter().take(count as usize) {
            let mut path_len = 0;
            if GetPackagePathByFullName(PCWSTR(name.0), &mut path_len, PWSTR::null()) != ERROR_INSUFFICIENT_BUFFER || path_len == 0 { continue; }
            let mut path = vec![0u16; path_len as usize];
            if GetPackagePathByFullName(PCWSTR(name.0), &mut path_len, PWSTR(path.as_mut_ptr())) == ERROR_SUCCESS {
                let root = String::from_utf16_lossy(&path[..path_len.saturating_sub(1) as usize]);
                let cli = PathBuf::from(root).join("app").join("resources").join("codex.exe");
                if cli.is_file() { return Some(cli); }
            }
        }
    }
    None
}

pub fn is_codex_package_process(pid: u32) -> bool {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false; };
        let mut family = [0u16; 256];
        let mut len = family.len() as u32;
        let result = GetPackageFamilyName(process, &mut len, PWSTR(family.as_mut_ptr()));
        let _ = CloseHandle(process);
        result == ERROR_SUCCESS && String::from_utf16_lossy(&family[..len.saturating_sub(1) as usize]).eq_ignore_ascii_case(CODEX_PACKAGE_FAMILY)
    }
}

/// Plain-English, accurate step-by-step setup instructions for every supported agent.
pub fn agent_setup_steps(source: LiveSource) -> &'static str {
    match source {
        LiveSource::Antigravity => {
            "1. Click Connect.\n2. Done — Antigravity loads Kaze hooks right away (no restart or approval needed)."
        }
        LiveSource::Codex => {
            "1. Click Connect.\n2. In ChatGPT / Codex Desktop: Settings → Hooks, review and trust Kaze (or run /hooks in Codex CLI).\n3. Run one task — Kaze switches to Verified automatically.\n\nActive status & 5h/7d limit rings work automatically from local logs even without hooks."
        }
        LiveSource::Claude => {
            "1. Click Connect.\n2. Restart Claude Code or start a new session.\n3. Run a prompt — Kaze switches to Verified and shows Allow / Deny prompts.\n\nToken logs are read automatically from local session files."
        }
        LiveSource::Cursor => {
            "1. Click Connect.\n2. Reload Cursor (Ctrl+Shift+P → Reload Window).\n3. Send a prompt — Kaze switches to Verified automatically."
        }
        LiveSource::Gemini => {
            "1. Click Connect.\n2. Restart Gemini CLI.\n3. Run a prompt — Kaze switches to Verified automatically."
        }
        LiveSource::Copilot => {
            "1. Click Connect.\n2. Start a new Copilot CLI or VS Code session.\n3. Run a prompt — Kaze switches to Verified automatically."
        }
        LiveSource::Windsurf => {
            "1. Click Connect.\n2. Reload Windsurf (Ctrl+Shift+P → Reload Window).\n3. Send a Cascade prompt — Kaze switches to Verified automatically."
        }
        LiveSource::Terminal => {
            "Paste once into your PowerShell $PROFILE:\nfunction kaze-run { param([Parameter(ValueFromRemainingArguments)]$cmd); ... }"
        }
        _ => "Send live events over \\\\.\\pipe\\kaze-ipc",
    }
}

/// Short, plain-English next-step line shown directly under the agent title.
pub fn next_step_hint(source: LiveSource, connected: bool, verified: bool, stale_exe: bool) -> &'static str {
    if stale_exe {
        return "Kaze hook needs repair. Click Repair to update its configuration.";
    }
    if verified {
        return "Connected and receiving live hook events.";
    }
    if !connected {
        return agent_summary(source);
    }
    match source {
        LiveSource::Antigravity => "Ready — run one prompt to verify.",
        LiveSource::Codex => "Review and trust Kaze in Codex Settings → Hooks.",
        LiveSource::Cursor | LiveSource::Windsurf => "Reload the app window once to finish.",
        LiveSource::Claude | LiveSource::Gemini | LiveSource::Copilot => {
            "Start a new session once to finish."
        }
        _ => "Configured.",
    }
}

/// Returns true if `codex` CLI is reachable on `PATH` (cached once per process so UI stays 60fps).
pub fn codex_cli_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        if codex_package_cli().is_some() { return true; }
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("where.exe")
            .arg("codex")
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Open an interactive Codex CLI for the user to review hook trust themselves.
pub fn open_codex_review_terminal() -> Result<(), String> {
    if !codex_cli_available() {
        return Err(
            "Codex CLI unavailable. Review and trust Kaze in Codex Desktop Settings → Hooks."
                .to_string(),
        );
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x00000010;
    let mut command = if let Some(cli) = codex_package_cli() {
        std::process::Command::new(cli)
    } else {
        let mut command = std::process::Command::new("cmd.exe");
        command.args(["/k", "codex"]);
        command
    };
    command
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open Codex terminal: {e}"))
}

/// Best-effort installation detection. Configuration files alone are not evidence of installation.
pub fn agent_install_detected(source: LiveSource) -> bool {
    if source == LiveSource::Codex && (codex_package_registered() || crate::sys::agents::discover_running_agent_windows().contains_key(&source)) { return true; }
    if detect_running_agent_apps().contains(&source) { return true; }
    let names: &[&str] = match source {
        LiveSource::Claude => &["claude"],
        LiveSource::Codex => &["codex"],
        LiveSource::Antigravity => &["antigravity"],
        LiveSource::Cursor => &["cursor"],
        LiveSource::Gemini => &["gemini"],
        LiveSource::Copilot => &["copilot"],
        LiveSource::Windsurf => &["windsurf"],
        _ => return false,
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        for app in ["Cursor", "Windsurf", "Antigravity"] {
            dirs.push(PathBuf::from(&local).join("Programs").join(app));
        }
        dirs.push(PathBuf::from(local).join("Programs").join("Microsoft VS Code"));
    }
    dirs.iter().any(|dir| names.iter().any(|name| ["exe", "cmd", "bat", "ps1"].iter()
        .any(|ext| dir.join(format!("{name}.{ext}")).is_file())))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn claude_settings_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".claude").join("settings.json"))
}

fn codex_hooks_path() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from)
        .or_else(|| home_dir().map(|p| p.join(".codex")))?;
    Some(home.join("hooks.json"))
}

fn antigravity_hooks_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".gemini").join("config").join("hooks.json"))
}

fn cursor_hooks_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".cursor").join("hooks.json"))
}

fn gemini_settings_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".gemini").join("settings.json"))
}

fn copilot_hooks_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".copilot").join("hooks").join("kaze.json"))
}

fn windsurf_hooks_path() -> Option<PathBuf> {
    Some(
        home_dir()?
            .join(".codeium")
            .join("windsurf")
            .join("hooks.json"),
    )
}

#[cfg(test)]
fn is_legacy_kaze_codex_notify_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("notify")
        && lower.contains("kaze")
        && lower.contains("--source")
        && lower.contains("codex")
}

fn read_json_object(path: &PathBuf) -> Result<Value, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let root: Value = if path.exists() {
        let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON in {}: {e}. File left unchanged.", path.display()))?
    } else {
        json!({})
    };
    if !root.is_object() {
        return Err(format!("Expected a JSON object in {}. File left unchanged.", path.display()));
    }
    Ok(root)
}

fn write_json(path: &PathBuf, root: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let pretty = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    if path.exists() {
        // Keep a single rolling backup per config file instead of accumulating unlimited copies.
        let backup = PathBuf::from(format!("{}.kaze-backup", path.display()));
        std::fs::copy(path, &backup)
            .map_err(|e| format!("Could not back up {}: {e}", path.display()))?;
    }
    std::fs::write(path, pretty).map_err(|e| e.to_string())
}

fn is_kaze_hook_item(item: &Value, marker: &str) -> bool {
    let s = item.to_string();
    s.contains("kaze-hook") || s.contains(marker)
}

fn remove_kaze_hooks_from_object(hooks_obj: &mut serde_json::Map<String, Value>, marker: &str) {
    for (_, val) in hooks_obj.iter_mut() {
        if let Some(list) = val.as_array_mut() {
            list.retain(|item| !is_kaze_hook_item(item, marker));
        }
    }
}

fn config_path_for(source: LiveSource) -> Option<PathBuf> {
    match source {
        LiveSource::Claude => claude_settings_path(),
        LiveSource::Codex => codex_hooks_path(),
        LiveSource::Antigravity => antigravity_hooks_path(),
        LiveSource::Cursor => cursor_hooks_path(),
        LiveSource::Gemini => gemini_settings_path(),
        LiveSource::Copilot => copilot_hooks_path(),
        LiveSource::Windsurf => windsurf_hooks_path(),
        _ => None,
    }
}

fn json_contains_kaze_hook(root: &Value, marker: &str) -> bool {
    let Some(obj) = root.as_object() else {
        return false;
    };
    if obj.contains_key("kaze-overlay") && marker == "--source antigravity" {
        return true;
    }
    if let Some(hooks) = obj.get("hooks").and_then(|v| v.as_object()) {
        for val in hooks.values() {
            if let Some(list) = val.as_array() {
                if list.iter().any(|item| is_kaze_hook_item(item, marker)) {
                    return true;
                }
            }
        }
    }
    false
}

fn codex_kaze_handler(handler: &Value) -> bool {
    handler.get("type").and_then(Value::as_str) == Some("command")
        && (handler.get("_kaze").and_then(Value::as_str) == Some("kaze-hook")
            || ["command", "commandWindows"].iter().any(|key| handler.get(key).and_then(Value::as_str).is_some_and(|s| s.contains("--hook-stdin") && s.contains("--source codex") && s.to_ascii_lowercase().contains("kaze.exe"))))
}

fn codex_hook_target(handler: &Value, event: &str) -> Option<PathBuf> {
    if !codex_kaze_handler(handler) { return None; }
    let command = handler.get("commandWindows").or_else(|| handler.get("command"))?.as_str()?;
    let args = format!("--hook-stdin --source codex --hook-event {event}");
    let trimmed = command.trim().trim_start_matches('&').trim();
    let path = if let Some(rest) = trimmed.strip_prefix('"') {
        let (path, suffix) = rest.split_once('"')?;
        if suffix.trim() != args { return None; }
        path.to_string()
    } else if let Some(rest) = trimmed.strip_prefix('\'') {
        let (path, suffix) = rest.split_once('\'')?;
        if suffix.trim() != args { return None; }
        path.to_string()
    } else {
        // Older Windows integrations used a ProcessStartInfo wrapper to forward raw streams.
        let rest = trimmed.strip_prefix("$info = New-Object System.Diagnostics.ProcessStartInfo; $info.FileName = '")?;
        let (path, suffix) = rest.split_once("'; $info.Arguments = '")?;
        if !suffix.starts_with(&format!("{args}';")) { return None; }
        path.replace("''", "'")
    };
    let path = PathBuf::from(path);
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.eq_ignore_ascii_case("kaze.exe")).then_some(path)
}

fn codex_hook_healthy(group: &Value, handler: &Value, event: &str) -> bool {
    let matcher = group.get("matcher").and_then(Value::as_str).unwrap_or("");
    matches!(matcher, "" | "*" | ".*") && codex_hook_target(handler, event).is_some_and(|path| path.is_file())
        && codex_hook_transport_healthy(handler)
}

fn codex_hook_transport_healthy(handler: &Value) -> bool {
    // PowerShell writes the Task<VoidTaskResult> return value unless explicitly discarded.
    // This invalidates the JSON response even though Kaze returned exit code zero.
    !handler.get("commandWindows").and_then(Value::as_str).is_some_and(|command| {
        command.contains("$output.GetAwaiter().GetResult()") && !command.contains("[void]$output.GetAwaiter().GetResult()")
    })
}

fn codex_hooks_healthy(root: &Value) -> bool {
    CODEX_EVENTS.iter().all(|event| {
        let Some(groups) = root.get("hooks").and_then(|hooks| hooks.get(*event)).and_then(Value::as_array) else { return false; };
        let mut handlers = groups.iter().flat_map(|group| group.get("hooks").and_then(Value::as_array).into_iter().flatten().map(move |handler| (group, handler))).filter(|(_, handler)| codex_kaze_handler(handler));
        handlers.next().is_some_and(|(group, handler)| codex_hook_healthy(group, handler, event)) && handlers.next().is_none()
    })
}

fn codex_hook_entry(exe: &str, event: &str) -> Value {
    let timeout = match event { "PermissionRequest" => crate::sys::ipc::PERMISSION_HOOK_TIMEOUT_SECS, "Interrupt" | "SessionEnd" => 3, _ => 5 };
    let args = format!("--hook-stdin --source codex --hook-event {event}");
    let ps_exe = exe.replace('\'', "''");
    json!({
        "type": "command",
        "command": format!("\"{exe}\" {args}"),
        "commandWindows": format!("$info = New-Object System.Diagnostics.ProcessStartInfo; $info.FileName = '{ps_exe}'; $info.Arguments = '{args}'; $info.UseShellExecute = $false; $info.CreateNoWindow = $true; $info.RedirectStandardInput = $true; $info.RedirectStandardOutput = $true; $p = [System.Diagnostics.Process]::Start($info); $output = $p.StandardOutput.BaseStream.CopyToAsync([Console]::OpenStandardOutput()); [Console]::OpenStandardInput().CopyTo($p.StandardInput.BaseStream); $p.StandardInput.Close(); $p.WaitForExit(); [void]$output.GetAwaiter().GetResult(); exit $p.ExitCode"),
        "timeout": timeout
    })
}

fn merge_codex_hooks(root: &mut Value, exe: &str) -> Result<(), String> {
    let hooks = root.as_object_mut().ok_or("Invalid Codex configuration")?.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().ok_or("Invalid hooks object. File left unchanged.")?;
    // Retain an existing location across development and installed builds. A rebuild at the
    // same path or launching a different Kaze copy must not invalidate Codex's trust hash.
    let target = CODEX_EVENTS.iter().filter_map(|event| hooks.get(*event).and_then(Value::as_array).map(|groups| (*event, groups)))
        .flat_map(|(event, groups)| groups.iter().flat_map(move |group| group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter_map(move |handler| codex_hook_target(handler, event))))
        .find(|path| path.is_file());
    let target = target.as_deref().and_then(|path| path.to_str()).unwrap_or(exe);
    for event in CODEX_EVENTS {
        let groups = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut().ok_or_else(|| format!("Invalid {event} hooks. File left unchanged."))?;
        let mut installed = false;
        for group in groups.iter_mut() {
            let wildcard = matches!(group.get("matcher").and_then(Value::as_str).unwrap_or(""), "" | "*" | ".*");
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else { continue; };
            handlers.retain_mut(|handler| {
                if !codex_kaze_handler(handler) { return true; }
                if installed || !wildcard { return false; }
                if !codex_hook_target(handler, event).is_some_and(|path| path.is_file()) {
                    let replacement = codex_hook_entry(target, event);
                    handler["command"] = replacement["command"].clone();
                    handler["commandWindows"] = replacement["commandWindows"].clone();
                } else if !codex_hook_transport_healthy(handler) {
                    if let Some(command) = handler["commandWindows"].as_str() {
                        handler["commandWindows"] = json!(command.replace("; $output.GetAwaiter().GetResult();", "; [void]$output.GetAwaiter().GetResult();"));
                    }
                }
                installed = true;
                true
            });
        }
        if !installed { groups.push(json!({"hooks": [codex_hook_entry(target, event)]})); }
    }
    Ok(())
}

/// Extracts quoted executable paths from Kaze hook commands and checks if they exist on disk.
pub fn has_stale_hook_exe(source: LiveSource) -> bool {
    let Some(path) = config_path_for(source) else {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    if source == LiveSource::Codex { return !codex_hooks_healthy(&root); }
    let cur = kaze_exe_path().to_ascii_lowercase();
    let mut found_cmd = false;
    let mut check_str = |s: &str| {
        if !s.contains("--hook-stdin") {
            return false;
        }
        found_cmd = true;
        let trimmed = s.trim_start_matches('&').trim();
        let exe_part = if let Some(rest) = trimmed.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else if let Some(rest) = trimmed.strip_prefix('\'') {
            rest.split('\'').next().unwrap_or("")
        } else {
            trimmed.split_whitespace().next().unwrap_or("")
        };
        if exe_part.is_empty() {
            return false;
        }
        !PathBuf::from(exe_part).exists()
            || (!cur.is_empty() && exe_part.to_ascii_lowercase() != cur)
    };
    let mut stale = false;
    fn walk(v: &Value, check: &mut dyn FnMut(&str) -> bool, stale: &mut bool) {
        match v {
            Value::String(s) => {
                if check(s) {
                    *stale = true;
                }
            }
            Value::Array(arr) => {
                for x in arr {
                    walk(x, check, stale);
                }
            }
            Value::Object(map) => {
                for x in map.values() {
                    walk(x, check, stale);
                }
            }
            _ => {}
        }
    }
    walk(&root, &mut check_str, &mut stale);
    found_cmd && stale
}

pub fn is_connected(source: LiveSource) -> bool {
    let marker = match source {
        LiveSource::Claude => "--source claude",
        LiveSource::Codex => "--source codex",
        LiveSource::Antigravity => "--source antigravity",
        LiveSource::Cursor => "--source cursor",
        LiveSource::Gemini => "--source gemini",
        LiveSource::Copilot => "--source copilot",
        LiveSource::Windsurf => "--source windsurf",
        _ => return false,
    };
    let Some(path) = config_path_for(source) else {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    json_contains_kaze_hook(&root, marker)
}

/// Lightweight snapshot of which supported agent desktop/CLI apps are currently running.
/// Uses Win32 ToolHelp (already linked by Kaze) — takes ~0.3ms on Windows.
/// Returns agents that currently have a real visible top-level window (never headless helper processes).
pub fn detect_running_agent_apps() -> Vec<LiveSource> {
    crate::sys::agents::discover_running_agent_windows()
        .into_iter()
        .filter_map(|(src, (_, hwnd))| hwnd.map(|_| src))
        .collect()
}

/// Returns a ready-to-paste self-setup prompt for agents without auto-hooks,
/// or a hook/helper snippet for Claude, Codex, and Terminal.
pub fn snippet_for(source: LiveSource) -> String {
    let exe = kaze_exe_path();
    if source == LiveSource::Terminal {
        return format!(
            "function kaze-run {{ param([Parameter(ValueFromRemainingArguments)]$cmd); if (!$cmd.Count) {{ return }}; $id = [guid]::NewGuid().ToString(); & \"{exe}\" --activity --id $id --source terminal --state working --title \"Terminal\" --detail ($cmd -join ' '); try {{ & $cmd[0] @($cmd | Select-Object -Skip 1); $ok = $? }} finally {{ & \"{exe}\" --clear $id }}; & \"{exe}\" --event --source terminal --state $(if($ok){{'done'}}else{{'error'}}) --title \"Terminal\" --detail \"Command finished\" }}"
        );
    }
    let events = match source {
        LiveSource::Claude => "UserPromptSubmit, PreToolUse, PostToolUse, PostToolUseFailure, PermissionRequest, Notification, Stop, SessionEnd",
        LiveSource::Codex => "UserPromptSubmit, PreToolUse, PostToolUse, PermissionRequest, Stop, Interrupt, SessionEnd",
        LiveSource::Antigravity => "PreInvocation, PreToolUse, Stop",
        LiveSource::Cursor => "beforeSubmitPrompt, beforeShellExecution, beforeReadFile, afterFileEdit, preToolUse, stop",
        LiveSource::Gemini => "BeforeAgent, BeforeTool, Notification, AfterAgent, SessionEnd",
        LiveSource::Copilot => "userPromptSubmitted, preToolUse, agentStop, sessionEnd",
        LiveSource::Windsurf => "pre_user_prompt, pre_read_code, pre_write_code, pre_run_command, pre_mcp_tool_use, post_cascade_response",
        _ => "supported lifecycle events",
    };
    let id = match source {
        LiveSource::Claude => "claude", LiveSource::Codex => "codex",
        LiveSource::Antigravity => "antigravity", LiveSource::Cursor => "cursor",
        LiveSource::Gemini => "gemini", LiveSource::Copilot => "copilot",
        LiveSource::Windsurf => "windsurf", _ => "custom",
    };
    format!("Set up Kaze integration for {} on Windows. Check your installed version's official hook schema first. Back up existing configuration and merge only Kaze entries, preserving other hooks. For each supported event ({events}), invoke \"{exe}\" --hook-stdin --source {id} --hook-event EVENT with the original JSON on stdin. Replace EVENT with the actual event name. Preserve the hook's JSON stdout and do not change permission policies. Tell me which hooks were installed and how to review them for trust. Do not claim verification until Kaze receives an event.", source.label())

}

/// Installs Kaze live hooks for supported agents without touching unrelated settings.
pub fn connect_agent(source: LiveSource) -> Result<String, String> {
    if !agent_install_detected(source) {
        return Err(format!("Could not detect {}. Install it or use the setup prompt if it is installed elsewhere.", source.label()));
    }
    let exe = kaze_exe_path();
    let hook_cmd = |src: &str, event: &str| {
        format!("\"{exe}\" --hook-stdin --source {src} --hook-event {event}")
    };
    match source {
        LiveSource::Claude => {
            let path = claude_settings_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let hooks = root
                .as_object_mut()
                .unwrap()
                .entry("hooks")
                .or_insert_with(|| json!({}));
            if !hooks.is_object() {
                return Err("Invalid hooks object. File left unchanged.".to_string());
            }
            let hooks_obj = hooks.as_object_mut().unwrap();
            for event_name in ["UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionRequest", "Notification", "Stop", "SessionEnd"] {
                let timeout = if event_name == "PermissionRequest" { crate::sys::ipc::PERMISSION_HOOK_TIMEOUT_SECS } else { 5 };
                let entry = json!({
                    "matcher": "",
                    "hooks": [{
                        "type": "command",
                        "command": hook_cmd("claude", event_name),
                        "timeout": timeout,
                        "_kaze": "kaze-hook"
                    }]
                });
                let arr = hooks_obj.entry(event_name).or_insert_with(|| json!([]));
                if let Some(list) = arr.as_array_mut() {
                    list.retain(|item| !is_kaze_hook_item(item, "--source claude"));
                    list.push(entry);
                }
            }
            write_json(&path, &root)?;
            Ok("Configured Claude Code hooks.".to_string())
        }
        LiveSource::Codex => {
            let path = codex_hooks_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let original = root.clone();
            merge_codex_hooks(&mut root, &exe)?;
            if root != original { write_json(&path, &root)?; }
            Ok("Codex hooks configured. Review Kaze hooks in Codex Settings → Hooks.".to_string())
        }
        LiveSource::Antigravity => {
            let path = antigravity_hooks_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let entry = json!({
                "PreInvocation": [{
                    "type": "command",
                    "command": hook_cmd("antigravity", "PreInvocation"),
                    "timeout": 5
                }],
                "PreToolUse": [{
                    "matcher": "*",
                    "hooks": [{
                        "type": "command",
                        "command": hook_cmd("antigravity", "PreToolUse"),
                        "timeout": 5
                    }]
                }],
                "Stop": [{
                    "type": "command",
                    "command": hook_cmd("antigravity", "Stop"),
                    "timeout": 5
                }]
            });
            root.as_object_mut()
                .unwrap()
                .insert("kaze-overlay".to_string(), entry);
            write_json(&path, &root)?;
            Ok("Configured Antigravity hooks.".to_string())
        }
        LiveSource::Cursor => {
            let path = cursor_hooks_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let obj = root.as_object_mut().unwrap();
            obj.entry("version").or_insert_with(|| json!(1));
            let hooks = obj.entry("hooks").or_insert_with(|| json!({}));
            if !hooks.is_object() {
                return Err("Invalid hooks object. File left unchanged.".to_string());
            }
            let hooks_obj = hooks.as_object_mut().unwrap();
            for event_name in [
                "beforeSubmitPrompt",
                "beforeShellExecution",
                "beforeReadFile",
                "afterFileEdit",
                "preToolUse",
                "stop",
            ] {
                let entry = json!({
                    "command": hook_cmd("cursor", event_name),
                    "timeout": 5,
                    "_kaze": "kaze-hook"
                });
                let arr = hooks_obj.entry(event_name).or_insert_with(|| json!([]));
                if let Some(list) = arr.as_array_mut() {
                    list.retain(|item| !is_kaze_hook_item(item, "--source cursor"));
                    list.push(entry);
                }
            }
            write_json(&path, &root)?;
            Ok("Configured Cursor hooks.".to_string())
        }
        LiveSource::Gemini => {
            let path = gemini_settings_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let hooks = root
                .as_object_mut()
                .unwrap()
                .entry("hooks")
                .or_insert_with(|| json!({}));
            if !hooks.is_object() {
                return Err("Invalid hooks object. File left unchanged.".to_string());
            }
            let hooks_obj = hooks.as_object_mut().unwrap();
            let specs = [
                ("BeforeAgent", ""),
                ("BeforeTool", "*"),
                ("Notification", "*"),
                ("AfterAgent", ""),
                ("SessionEnd", ""),
            ];
            for (event_name, matcher) in specs {
                let entry = json!({
                    "matcher": matcher,
                    "hooks": [{
                        "name": "kaze-hook",
                        "type": "command",
                        "command": hook_cmd("gemini", event_name),
                        "timeout": 5000
                    }]
                });
                let arr = hooks_obj.entry(event_name).or_insert_with(|| json!([]));
                if let Some(list) = arr.as_array_mut() {
                    list.retain(|item| !is_kaze_hook_item(item, "--source gemini"));
                    list.push(entry);
                }
            }
            write_json(&path, &root)?;
            Ok("Configured Gemini CLI hooks.".to_string())
        }
        LiveSource::Copilot => {
            let path = copilot_hooks_path().ok_or("USERPROFILE not found")?;
            let make_entry = |event: &str| {
                let bash = hook_cmd("copilot", event);
                let powershell = format!("& {bash}");
                json!({
                    "type": "command",
                    "powershell": powershell,
                    "bash": bash,
                    "timeoutSec": 5
                })
            };
            let mut root = read_json_object(&path)?;
            let obj = root.as_object_mut().unwrap();
            obj.entry("version").or_insert_with(|| json!(1));
            let hooks = obj.entry("hooks").or_insert_with(|| json!({})).as_object_mut()
                .ok_or("Invalid Copilot hooks object. File left unchanged.")?;
            for event in ["userPromptSubmitted", "preToolUse", "agentStop", "sessionEnd"] {
                let list = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut()
                    .ok_or("Invalid Copilot hook list. File left unchanged.")?;
                list.retain(|item| !is_kaze_hook_item(item, "--source copilot"));
                list.push(make_entry(event));
            }
            write_json(&path, &root)?;
            Ok("Configured Copilot hooks.".to_string())
        }
        LiveSource::Windsurf => {
            let path = windsurf_hooks_path().ok_or("USERPROFILE not found")?;
            let mut root = read_json_object(&path)?;
            let hooks = root
                .as_object_mut()
                .unwrap()
                .entry("hooks")
                .or_insert_with(|| json!({}));
            if !hooks.is_object() {
                return Err("Invalid hooks object. File left unchanged.".to_string());
            }
            let hooks_obj = hooks.as_object_mut().unwrap();
            for event_name in [
                "pre_user_prompt",
                "pre_read_code",
                "pre_write_code",
                "pre_run_command",
                "pre_mcp_tool_use",
                "post_cascade_response",
            ] {
                let entry = json!({
                    "command": hook_cmd("windsurf", event_name),
                    "show_output": false,
                    "_kaze": "kaze-hook"
                });
                let arr = hooks_obj.entry(event_name).or_insert_with(|| json!([]));
                if let Some(list) = arr.as_array_mut() {
                    list.retain(|item| !is_kaze_hook_item(item, "--source windsurf"));
                    list.push(entry);
                }
            }
            write_json(&path, &root)?;
            Ok("Configured Windsurf hooks.".to_string())
        }
        _ => Err("Copy the snippet for this agent to connect it.".to_string()),
    }
}

/// Removes Kaze's hook entries from an agent's config file without touching other settings.
pub fn disconnect_agent(source: LiveSource) -> Result<String, String> {
    match source {
        LiveSource::Claude => {
            let path = claude_settings_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                remove_kaze_hooks_from_object(hooks_obj, "--source claude");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Claude Code".to_string())
        }
        LiveSource::Codex => {
            let path = codex_hooks_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Disconnected Codex".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                remove_kaze_hooks_from_object(hooks_obj, "--source codex");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Codex".to_string())
        }
        LiveSource::Antigravity => {
            let path = antigravity_hooks_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(obj) = root.as_object_mut() {
                obj.remove("kaze-overlay");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Antigravity".to_string())
        }
        LiveSource::Cursor => {
            let path = cursor_hooks_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                remove_kaze_hooks_from_object(hooks_obj, "--source cursor");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Cursor".to_string())
        }
        LiveSource::Gemini => {
            let path = gemini_settings_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                remove_kaze_hooks_from_object(hooks_obj, "--source gemini");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Gemini CLI".to_string())
        }
        LiveSource::Copilot => {
            let path = copilot_hooks_path().ok_or("USERPROFILE not found")?;
            if path.exists() {
                let mut root = read_json_object(&path)?;
                if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                    remove_kaze_hooks_from_object(hooks, "--source copilot");
                }
                write_json(&path, &root)?;
            }
            Ok("Disconnected GitHub Copilot".to_string())
        }
        LiveSource::Windsurf => {
            let path = windsurf_hooks_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let mut root = read_json_object(&path)?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                remove_kaze_hooks_from_object(hooks_obj, "--source windsurf");
            }
            write_json(&path, &root)?;
            Ok("Disconnected Windsurf".to_string())
        }
        _ => Ok("Already disconnected".to_string()),
    }
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        let ok = SetClipboardData(CF_UNICODETEXT, windows::Win32::Foundation::HANDLE(hmem.0)).is_ok();
        let _ = CloseClipboard();
        let _ = HGLOBAL(hmem.0);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_configuration_is_rejected_and_backups_preserve_original() {
        let dir = std::env::temp_dir().join(format!("kaze-config-test-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hooks.json");
        std::fs::write(&path, "{broken").unwrap();
        assert!(read_json_object(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
        write_json(&path, &json!({"hooks": {}})).unwrap();
        let backup = std::fs::read_dir(&dir).unwrap().flatten()
            .find(|e| e.file_name().to_string_lossy().ends_with("kaze-backup")).unwrap();
        assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), "{broken");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn json_connected_check_rejects_broken_or_empty_hooks() {
        assert!(!json_contains_kaze_hook(&json!({"hooks": {"PreToolUse": []}}), "--source claude"));
        assert!(json_contains_kaze_hook(
            &json!({"hooks": {"PreToolUse": [{"_kaze": "kaze-hook"}]}}),
            "--source claude"
        ));
        assert!(json_contains_kaze_hook(&json!({"kaze-overlay": {}}), "--source antigravity"));
    }

    #[test]
    fn codex_repair_preserves_valid_windows_wrappers_and_unrelated_handlers() {
        let dir = std::env::temp_dir().join(format!("kaze-codex-repair-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("kaze.exe");
        std::fs::write(&exe, []).unwrap();
        let path = exe.to_str().unwrap();
        let other = json!({"type": "command", "command": "other-hook", "timeout": 20});
        let mut root = json!({"description":"user hooks", "hooks":{"PreToolUse":[{"matcher":"", "hooks":[other.clone(), codex_hook_entry(path, "PreToolUse")]}]}});
        merge_codex_hooks(&mut root, path).unwrap();
        assert!(codex_hooks_healthy(&root));
        assert_eq!(root["hooks"]["PreToolUse"][0]["hooks"][0], other);
        let original = root.clone();
        merge_codex_hooks(&mut root, "C:\\a different build\\kaze.exe").unwrap();
        assert_eq!(root, original);
        let old_wrapper = root["hooks"]["PermissionRequest"][0]["hooks"][0]["commandWindows"].as_str().unwrap().replace("[void]$output.GetAwaiter().GetResult()", "$output.GetAwaiter().GetResult()");
        root["hooks"]["PermissionRequest"][0]["hooks"][0]["commandWindows"] = json!(old_wrapper);
        assert!(!codex_hooks_healthy(&root));
        merge_codex_hooks(&mut root, path).unwrap();
        assert_eq!(root, original);
        root["hooks"]["Stop"][0]["hooks"][0]["command"] = json!("old non-Windows command");
        assert!(codex_hooks_healthy(&root));
        root["hooks"]["Stop"][0]["hooks"][0]["commandWindows"] = json!("& 'C:\\missing\\kaze.exe' --hook-stdin --source codex --hook-event Stop");
        assert!(!codex_hooks_healthy(&root));
        merge_codex_hooks(&mut root, path).unwrap();
        assert!(codex_hooks_healthy(&root));
        assert_eq!(root["hooks"]["PreToolUse"][0]["hooks"][0], other);
        std::fs::remove_file(exe).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn setup_guides_mention_codex_desktop_hook_review() {
        let guide = agent_setup_steps(LiveSource::Codex);
        assert!(guide.contains("review and trust Kaze"));
        assert!(guide.contains("Hooks"));
        assert!(next_step_hint(LiveSource::Codex, true, false, false).contains("trust Kaze"));
        assert!(next_step_hint(LiveSource::Antigravity, true, true, false).contains("live hook"));
    }

    #[test]
    fn snippets_include_expected_agent_source() {
        let ag = snippet_for(LiveSource::Antigravity);
        assert!(ag.contains("--source antigravity"));
        let term = snippet_for(LiveSource::Terminal);
        assert!(term.contains("kaze-run"));
        assert!(term.contains("--source terminal"));
    }

    #[test]
    fn auto_hook_modes_match_supported_agents() {
        assert_eq!(integration_mode(LiveSource::Claude), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Codex), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Antigravity), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Cursor), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Gemini), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Copilot), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Windsurf), IntegrationMode::AutoHook);
        assert_eq!(integration_mode(LiveSource::Terminal), IntegrationMode::CopySnippet);
    }

    #[test]
    fn legacy_codex_notify_matcher_only_drops_kaze_lines() {
        let kaze_toml_array = r#"notify = ["D:\\My creations\\Athena\\target\\release\\kaze.exe", "--event", "--source", "codex", "--state", "done"]"#;
        let kaze_legacy = r#"notify = "kaze.exe --source codex""#;
        let openai_builtin = r#"notify = [ "C:\\Program Files\\WindowsApps\\OpenAI.Codex\\codex-computer-use.exe", "turn-ended" ]"#;
        assert!(is_legacy_kaze_codex_notify_line(kaze_toml_array));
        assert!(is_legacy_kaze_codex_notify_line(kaze_legacy));
        assert!(!is_legacy_kaze_codex_notify_line(openai_builtin));
    }
}
