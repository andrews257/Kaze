use std::time::{Duration, Instant};
pub const MAX_LIVE_ACTIVITIES: usize = 64;
pub const MAX_RECENT_LIVE_EVENTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiveSource {
    Antigravity,
    Claude,
    Codex,
    Cursor,
    Gemini,
    Copilot,
    Windsurf,
    Terminal,
    System,
    Custom,
}

impl LiveSource {
    pub fn is_agent(self) -> bool {
        matches!(self, Self::Antigravity | Self::Claude | Self::Codex | Self::Cursor | Self::Gemini | Self::Copilot | Self::Windsurf)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Gemini => "Gemini",
            Self::Copilot => "Copilot",
            Self::Windsurf => "Windsurf",
            Self::Terminal => "Terminal",
            Self::System => "System",
            Self::Custom => "Activity",
        }
    }

    pub fn mascot_color(
        self,
        fallback_accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    ) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        use crate::theme::rgba;
        match self {
            Self::Antigravity => rgba(77, 166, 255, 0.98), // Sky blue
            Self::Claude => rgba(232, 122, 74, 0.98),      // Orange
            Self::Codex => rgba(154, 163, 178, 0.98),      // Cool grey
            Self::Cursor => rgba(167, 139, 250, 0.98),     // Purple
            Self::Gemini => rgba(123, 140, 255, 0.98),     // Blue-violet
            Self::Copilot => rgba(56, 189, 248, 0.98),     // Cyan
            Self::Windsurf => rgba(45, 212, 191, 0.98),    // Teal
            Self::Terminal => rgba(110, 231, 183, 0.98),   // Mint-slate
            Self::System | Self::Custom => fallback_accent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveItemState {
    Info,
    Working,
    Waiting,
    Done,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveAction {
    pub id: String,
    pub label: String,
    pub is_primary: bool,
    pub is_destructive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAlertIcon {
    AudioOut,
    AudioIn,
    Wifi,
    Bluetooth,
    Download,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LiveEvent {
    pub id: String,
    pub source: LiveSource,
    pub state: LiveItemState,
    pub title: String,
    pub detail: Option<String>,
    pub progress: Option<f32>,
    pub priority: u8,
    pub started: Instant,
    pub until: Option<Instant>,
    pub sticky: bool,
    pub paused_remaining: Option<Duration>,
    pub actions: Vec<LiveAction>,
    pub target_hwnd: Option<isize>,
    pub target_url: Option<String>,
    pub system_icon: Option<SystemAlertIcon>,
}

impl LiveEvent {
    pub fn is_expired(&self, now: Instant) -> bool {
        if self.sticky || self.paused_remaining.is_some() {
            return false;
        }
        self.until.is_some_and(|u| now >= u)
    }

    pub fn remaining_frac(&self, now: Instant) -> Option<f32> {
        if self.sticky {
            return None;
        }
        let until = self.until?;
        let total = until.saturating_duration_since(self.started).as_secs_f32();
        if total <= 0.001 {
            return Some(0.0);
        }
        let rem = self
            .paused_remaining
            .unwrap_or_else(|| until.saturating_duration_since(now))
            .as_secs_f32();
        Some((rem / total).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LiveActivity {
    pub id: String,
    pub source: LiveSource,
    pub state: LiveItemState,
    pub title: String,
    pub detail: Option<String>,
    pub progress: Option<f32>,
    pub started: Instant,
    pub started_unix_ms: u64,
    pub updated: Instant,
    pub actions: Vec<LiveAction>,
    pub target_hwnd: Option<isize>,
    pub target_url: Option<String>,
    pub telemetry: AgentTelemetry,
}

impl LiveActivity {
    pub fn session_id(&self) -> &str {
        crate::sys::agents::hook_session_id(&self.id)
    }

    pub fn is_approval_request(&self) -> bool {
        self.source.is_agent() && self.session_id() != self.id
    }

    pub fn is_pending_agent_approval(&self) -> bool {
        self.source.is_agent()
            && self.state == LiveItemState::Waiting
            && self.actions.iter().any(|action| action.id == "allow")
            && self.actions.iter().any(|action| action.id == "deny")
    }

    /// Includes a permission decision that has been sent but not yet acknowledged.
    pub fn is_unresolved_agent_approval(&self) -> bool {
        self.is_pending_agent_approval() || (self.is_approval_request() && self.state == LiveItemState::Waiting)
    }

    pub fn is_working_station_item(&self) -> bool {
        matches!(
            self.state,
            LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
        )
    }

    /// Lower values surface first in Working Station (approvals always take Page 1).
    pub fn station_priority(&self) -> u8 {
        if self.is_unresolved_agent_approval() {
            0
        } else if matches!(self.state, LiveItemState::Waiting | LiveItemState::Error) {
            1
        } else {
            2
        }
    }

    pub fn has_token_telemetry(&self) -> bool {
        self.telemetry.input_tokens.is_some()
            || self.telemetry.output_tokens.is_some()
            || self.telemetry.cached_tokens.is_some()
    }

    pub fn has_context_telemetry(&self) -> bool {
        self.telemetry.context_percent.is_some_and(|p| p.is_finite())
            || self.progress.is_some_and(|p| p.is_finite())
    }

    /// Exact logical DIP height of this card in Today -> Live Working Station.
    pub fn working_card_height(&self, has_limits: bool) -> f32 {
        if self.is_unresolved_agent_approval() {
            return 102.0;
        }
        let has_telemetry = self.has_token_telemetry() || self.has_context_telemetry();
        // Top pad (10) + Header band (38) + Footer action row (21) + bottom pad (9)
        let mut h = 78.0;
        if has_telemetry {
            // Hairline gap (5) + divider/gap (6) + telemetry strip (36)
            h += 47.0;
        }
        if has_limits {
            // Gap before rate-limit meters (7) + paired meter row (24)
            h += 31.0;
        }
        // Gap before footer actions (6)
        h += 6.0;
        h
    }
}

/// Optional values reported by the agent. Missing values remain unknown.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AgentTelemetry {
    pub session: Option<String>,
    pub hook_event: Option<String>,
    pub project: Option<String>,
    pub model: Option<String>,
    pub tool: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub context_percent: Option<f32>,
    pub limit_percent: Option<f32>,
    pub limit_reset: Option<String>,
    pub secondary_limit_percent: Option<f32>,
    pub secondary_limit_reset: Option<String>,
}

impl AgentTelemetry {
    pub(super) fn fill_missing(&mut self, previous: &Self) {
        if self.project.is_none() { self.project = previous.project.clone(); }
        if self.model.is_none() { self.model = previous.model.clone(); }
        if self.session.is_none() { self.session = previous.session.clone(); }
        if self.input_tokens.is_none() { self.input_tokens = previous.input_tokens; }
        if self.output_tokens.is_none() { self.output_tokens = previous.output_tokens; }
        if self.cached_tokens.is_none() { self.cached_tokens = previous.cached_tokens; }
        if self.context_percent.is_none() { self.context_percent = previous.context_percent; }
        if self.limit_percent.is_none() { self.limit_percent = previous.limit_percent; }
        if self.limit_reset.is_none() { self.limit_reset = previous.limit_reset.clone(); }
        if self.secondary_limit_percent.is_none() { self.secondary_limit_percent = previous.secondary_limit_percent; }
        if self.secondary_limit_reset.is_none() { self.secondary_limit_reset = previous.secondary_limit_reset.clone(); }
    }
}

#[derive(Debug, Clone)]
pub struct AgentHistoryEntry {
    pub at: Instant,
    pub state: LiveItemState,
    pub detail: String,
}
