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
        LiveSource::Claude | LiveSource::Codex | LiveSource::Antigravity => {
            IntegrationMode::AutoHook
        }
        _ => IntegrationMode::CopySnippet,
    }
}

pub fn agent_summary(source: LiveSource) -> &'static str {
    match source {
        LiveSource::Claude => "1-click installs live tool, step & approval hooks in ~/.claude/settings.json",
        LiveSource::Codex => "1-click adds Kaze notify hook in ~/.codex/config.toml",
        LiveSource::Antigravity => "1-click installs live tool, step & progress hooks in ~/.gemini/config/hooks.json",
        LiveSource::Cursor => "Copy prompt into Cursor — it sets up live task & step progress updates",
        LiveSource::Gemini => "Copy prompt into Gemini CLI — it sets up live task & step progress updates",
        LiveSource::Copilot => "Copy prompt into Copilot — it sets up live task & step progress updates",
        LiveSource::Windsurf => "Copy prompt into Windsurf — it sets up live task & step progress updates",
        LiveSource::Terminal => "Paste once into your PowerShell profile to get `kaze-run <cmd>`",
        _ => "Send live events over \\\\.\\pipe\\kaze-ipc",
    }
}

pub fn kaze_exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "kaze.exe".to_string())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn claude_settings_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".claude").join("settings.json"))
}

fn codex_config_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".codex").join("config.toml"))
}

fn antigravity_hooks_path() -> Option<PathBuf> {
    Some(home_dir()?.join(".gemini").join("config").join("hooks.json"))
}

pub fn is_connected(source: LiveSource) -> bool {
    match source {
        LiveSource::Claude => claude_settings_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|s| s.contains("kaze-hook") || s.contains("--source claude")),
        LiveSource::Codex => codex_config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|s| s.contains("--source codex")),
        LiveSource::Antigravity => antigravity_hooks_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|s| s.contains("kaze-overlay") || s.contains("--source antigravity")),
        _ => false,
    }
}

/// Returns a ready-to-paste self-setup prompt for agents without auto-hooks,
/// or a hook/helper snippet for Claude, Codex, and Terminal.
pub fn snippet_for(source: LiveSource) -> String {
    let exe = kaze_exe_path();
    let id = match source {
        LiveSource::Claude => "claude",
        LiveSource::Codex => "codex",
        LiveSource::Antigravity => "antigravity",
        LiveSource::Cursor => "cursor",
        LiveSource::Gemini => "gemini",
        LiveSource::Copilot => "copilot",
        LiveSource::Windsurf => "windsurf",
        LiveSource::Terminal => "terminal",
        _ => "custom",
    };
    let name = source.label();
    match source {
        LiveSource::Terminal => format!(
            "function kaze-run {{ param([Parameter(ValueFromRemainingArguments)]$cmd); & \"{exe}\" --activity --id cli --source terminal --state working --title \"Terminal\" --detail ($cmd -join ' '); & $cmd[0] $cmd[1..($cmd.Length-1)]; $ok = $?; & \"{exe}\" --clear cli; & \"{exe}\" --event --source terminal --state $(if($ok){{'done'}}else{{'error'}}) --title \"Terminal\" --detail $(if($ok){{'Command finished'}}else{{'Command failed'}}) }}"
        ),
        LiveSource::Antigravity
        | LiveSource::Cursor
        | LiveSource::Windsurf
        | LiveSource::Gemini
        | LiveSource::Copilot => format!(
            "Please set up a persistent global rule/instruction (or hook, if you support one) so that from now on you send live tool, step & progress updates to my Kaze overlay:\n\
- On each step change (planned steps & progress bar):\n  & \"{exe}\" --activity --id {id}-1 --source {id} --state working --title \"{name}\" --detail \"Step X/Y: <current step>\" --progress <0.0..1.0>\n\
- Before running a tool/edit/command, send a short detail:\n  & \"{exe}\" --activity --id {id}-1 --source {id} --state working --title \"{name}\" --detail \"Editing <file> / Running <cmd>\"\n\
- If you need my input or approval:\n  & \"{exe}\" --activity --id {id}-1 --source {id} --state waiting --title \"{name}\" --detail \"Needs your input\"\n\
- When finished:\n  & \"{exe}\" --clear {id}-1; & \"{exe}\" --event --source {id} --state done --title \"{name}\" --detail \"Task complete\""
        ),
        _ => format!(
            "& \"{exe}\" --event --source {id} --state done --title \"{name}\" --detail \"Finished task\""
        ),
    }
}

/// Installs Kaze hooks for Claude Code (`~/.claude/settings.json`) or Codex (`~/.codex/config.toml`).
pub fn connect_agent(source: LiveSource) -> Result<String, String> {
    let exe = kaze_exe_path();
    match source {
        LiveSource::Claude => {
            let path = claude_settings_path().ok_or("USERPROFILE not found")?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut root: Value = if path.exists() {
                let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
            } else {
                json!({})
            };
            if !root.is_object() {
                root = json!({});
            }
            let hooks = root
                .as_object_mut()
                .unwrap()
                .entry("hooks")
                .or_insert_with(|| json!({}));
            if !hooks.is_object() {
                *hooks = json!({});
            }
            let hooks_obj = hooks.as_object_mut().unwrap();
            let make_entry = |cmd: String| {
                json!({
                    "matcher": "",
                    "hooks": [{
                        "type": "command",
                        "command": cmd,
                        "_kaze": "kaze-hook"
                    }]
                })
            };
            let specs = [
                (
                    "UserPromptSubmit",
                    format!(
                        "\"{exe}\" --hook-stdin --source claude --hook-event UserPromptSubmit"
                    ),
                ),
                (
                    "PreToolUse",
                    format!(
                        "\"{exe}\" --hook-stdin --source claude --hook-event PreToolUse"
                    ),
                ),
                (
                    "Notification",
                    format!(
                        "\"{exe}\" --hook-stdin --source claude --hook-event Notification"
                    ),
                ),
                (
                    "Stop",
                    format!(
                        "\"{exe}\" --hook-stdin --source claude --hook-event Stop"
                    ),
                ),
            ];
            for (event_name, cmd) in specs {
                let arr = hooks_obj
                    .entry(event_name)
                    .or_insert_with(|| json!([]));
                if let Some(list) = arr.as_array_mut() {
                    list.retain(|item| !item.to_string().contains("kaze-hook") && !item.to_string().contains("--source claude"));
                    list.push(make_entry(cmd));
                }
            }
            let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
            std::fs::write(&path, pretty).map_err(|e| e.to_string())?;
            Ok("Connected Claude Code live hooks!".to_string())
        }
        LiveSource::Antigravity => {
            let path = antigravity_hooks_path().ok_or("USERPROFILE not found")?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut root: Value = if path.exists() {
                let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
            } else {
                json!({})
            };
            if !root.is_object() {
                root = json!({});
            }
            let entry = json!({
                "PreInvocation": [{
                    "type": "command",
                    "command": format!("\"{exe}\" --hook-stdin --source antigravity --hook-event PreInvocation"),
                    "timeout": 5
                }],
                "PreToolUse": [{
                    "matcher": "*",
                    "hooks": [{
                        "type": "command",
                        "command": format!("\"{exe}\" --hook-stdin --source antigravity --hook-event PreToolUse"),
                        "timeout": 5
                    }]
                }],
                "Stop": [{
                    "type": "command",
                    "command": format!("\"{exe}\" --hook-stdin --source antigravity --hook-event Stop"),
                    "timeout": 5
                }]
            });
            root.as_object_mut()
                .unwrap()
                .insert("kaze-overlay".to_string(), entry);
            let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
            std::fs::write(&path, pretty).map_err(|e| e.to_string())?;
            Ok("Connected Antigravity live hooks!".to_string())
        }
        LiveSource::Codex => {
            let path = codex_config_path().ok_or("USERPROFILE not found")?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut content = if path.exists() {
                std::fs::read_to_string(&path).unwrap_or_default()
            } else {
                String::new()
            };
            content.retain(|c| c != '\r');
            let filtered: Vec<&str> = content
                .lines()
                .filter(|line| !line.contains("--source codex"))
                .collect();
            let mut next = filtered.join("\n");
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            let escaped = exe.replace('\\', "\\\\");
            next.push_str(&format!(
                "notify = [\"{escaped}\", \"--event\", \"--source\", \"codex\", \"--state\", \"done\", \"--title\", \"Codex\", \"--detail\", \"Turn finished\"]\n"
            ));
            std::fs::write(&path, next).map_err(|e| e.to_string())?;
            Ok("Connected Codex notify hook!".to_string())
        }
        _ => Err("Copy the snippet for this agent to connect it.".to_string()),
    }
}

/// Removes Kaze's hook entries from Claude Code or Codex config files without touching other settings.
pub fn disconnect_agent(source: LiveSource) -> Result<String, String> {
    match source {
        LiveSource::Claude => {
            let path = claude_settings_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let mut root: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
                for (_, val) in hooks_obj.iter_mut() {
                    if let Some(list) = val.as_array_mut() {
                        list.retain(|item| {
                            !item.to_string().contains("kaze-hook")
                                && !item.to_string().contains("--source claude")
                        });
                    }
                }
            }
            let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
            std::fs::write(&path, pretty).map_err(|e| e.to_string())?;
            Ok("Disconnected Claude Code".to_string())
        }
        LiveSource::Antigravity => {
            let path = antigravity_hooks_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let mut root: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if let Some(obj) = root.as_object_mut() {
                obj.remove("kaze-overlay");
            }
            let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
            std::fs::write(&path, pretty).map_err(|e| e.to_string())?;
            Ok("Disconnected Antigravity".to_string())
        }
        LiveSource::Codex => {
            let path = codex_config_path().ok_or("USERPROFILE not found")?;
            if !path.exists() {
                return Ok("Already disconnected".to_string());
            }
            let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let filtered: Vec<&str> = raw
                .lines()
                .filter(|line| !line.contains("--source codex"))
                .collect();
            let mut out = filtered.join("\n");
            if !out.is_empty() {
                out.push('\n');
            }
            std::fs::write(&path, out).map_err(|e| e.to_string())?;
            Ok("Disconnected Codex".to_string())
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
        assert_eq!(integration_mode(LiveSource::Cursor), IntegrationMode::CopySnippet);
    }
}
