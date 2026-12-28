use super::*;

impl AppState {
    pub fn pending_agent_approval(&self) -> Option<&LiveActivity> {
        self.live_activities.iter().filter(|activity| activity.is_unresolved_agent_approval())
            .min_by_key(|activity| activity.started)
    }

    pub fn pending_approval_count(&self, session_id: Option<&str>) -> usize {
        self.live_activities.iter().filter(|activity| {
            activity.is_unresolved_agent_approval()
                && session_id.is_none_or(|id| activity.session_id() == id)
        }).count()
    }

    pub fn resolve_approval_notice(&mut self, id: &str, action: Option<&str>, delivered: bool) {
        let notice = format!("{id}:notice");
        if let Some(event) = self.recent_live_events.iter_mut().find(|event| event.id == notice && event.state == LiveItemState::Waiting) {
            let result = match (action, delivered) {
                (Some("allow"), true) => "Allowed",
                (Some("deny"), true) => "Denied",
                (Some(_), false) => "Delivery failed",
                _ => "Approval expired or cancelled",
            };
            event.detail = Some(match event.detail.take() {
                Some(detail) => format!("{result} · {detail}"),
                None => result.to_string(),
            });
            event.state = if delivered { LiveItemState::Done } else { LiveItemState::Info };
            event.actions.clear();
            self.dirty = true;
        }
    }

    pub fn active_live_event(&self) -> Option<&LiveEvent> {
        let now = Instant::now();
        self.live_events
            .iter()
            .filter(|e| !e.is_expired(now) && (self.config.live_agents_enabled || !e.source.is_agent()))
            .max_by_key(|e| (e.priority, e.started))
    }

    pub fn is_live_event_banner_active(&self) -> bool {
        self.active_live_event().is_some()
    }

    pub fn push_live_event(&mut self, event: LiveEvent) {
        if event.source.is_agent() && !self.config.live_agents_enabled {
            return;
        }
        if event.state == LiveItemState::Done && event.source.is_agent() {
            if let Some(id) = event.id.strip_suffix(":done").filter(|id| id.starts_with("hook:")) {
                self.finish_hook_activity(id, event.source, crate::sys::agents::now_unix_ms());
            }
        }
        if event.id.starts_with("hook:") && !event.id.contains(":approval:native:") {
            self.last_agent_hook.insert(event.source, Instant::now());
        }
        if event.state == LiveItemState::Done && event.source != LiveSource::System {
            let key = (event.source as usize).min(self.agent_done_until.len() - 1);
            self.agent_done_until[key] = Some(Instant::now() + Duration::from_secs(60));
        }
        // Only non-system events (agents, IPC, CLI) belong in Today -> Live recent history.
        if event.system_icon.is_none() {
            if let Some(pos) = self.recent_live_events.iter().position(|e| e.id == event.id) {
                self.recent_live_events.remove(pos);
            }
            self.recent_live_events.insert(0, event.clone());
            self.recent_live_events.truncate(MAX_RECENT_LIVE_EVENTS);
        }

        if let Some(pos) = self.live_events.iter().position(|e| e.id == event.id) {
            self.live_events[pos] = event;
        } else {
            self.live_events.push(event);
        }
        self.dirty = true;
    }

    pub fn dismiss_active_live_event(&mut self) -> bool {
        let Some(id) = self.active_live_event().map(|e| e.id.clone()) else {
            return false;
        };
        let prev_len = self.live_events.len();
        self.live_events.retain(|e| e.id != id);
        if self.live_events.len() != prev_len {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn refresh_live_events(&mut self) -> bool {
        let hovered = !self.expanded && self.is_compact_hovered();
        self.set_active_live_event_hovered(hovered);
        let now = Instant::now();
        let prev_len = self.live_events.len();
        self.live_events.retain(|e| !e.is_expired(now));
        if self.live_events.len() != prev_len {
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn set_active_live_event_hovered(&mut self, hovered: bool) {
        let now = Instant::now();
        let Some(active_id) = self.active_live_event().map(|e| e.id.clone()) else {
            return;
        };
        if let Some(ev) = self.live_events.iter_mut().find(|e| e.id == active_id) {
            if ev.sticky {
                return;
            }
            if hovered && ev.paused_remaining.is_none() {
                if let Some(until) = ev.until {
                    ev.paused_remaining = Some(until.saturating_duration_since(now));
                }
            } else if !hovered {
                if let Some(rem) = ev.paused_remaining.take() {
                    ev.until = Some(now + rem);
                    let total = ev
                        .until
                        .unwrap()
                        .saturating_duration_since(ev.started)
                        .max(rem);
                    ev.started = (now + rem)
                        .checked_sub(total)
                        .unwrap_or(now);
                }
            }
        }
    }

    fn finish_hook_activity(&mut self, id: &str, source: LiveSource, completed_ms: u64) -> bool {
        self.agent_completion_times.entry(id.to_string()).and_modify(|old| *old = (*old).max(completed_ms)).or_insert(completed_ms);
        if self.pending_agent_prompts.remove(id).is_some() { return false; }
        let exact = self.live_activities.iter().any(|a| crate::sys::agents::hook_session_id(&a.id) == id && a.source == source);
        if exact {
            return self.remove_live_activity(id);
        }
        // Some integrations omit the session identifier on one lifecycle event.
        // Only reconcile an anonymous identifier when there is exactly one candidate.
        let candidates: std::collections::HashSet<_> = self.live_activities.iter().filter(|a| a.source == source && a.id.starts_with("hook:")).map(|a| crate::sys::agents::hook_session_id(&a.id).to_string()).collect();
        if candidates.len() == 1 {
            if let Some(fallback) = candidates.iter().next().filter(|candidate| id.ends_with(":default") || candidate.ends_with(":default")) {
                self.agent_completion_times.insert(fallback.clone(), completed_ms);
                return self.remove_live_activity(fallback);
            }
        }
        false
    }

    pub fn upsert_live_activity(&mut self, mut activity: LiveActivity) {
        if activity.source.is_agent() && !self.config.live_agents_enabled {
            return;
        }
        let was_pending = self.live_activities.iter().any(|existing| {
            existing.id == activity.id && existing.is_unresolved_agent_approval()
        });
        if activity.is_unresolved_agent_approval() && !was_pending {
            // A new or newly-requested pending approval must be discoverable even if Live was on a later page or details view.
            self.agent_session_page = 0;
            self.selected_agent_activity = None;
            self.compact_activity_id = Some(activity.session_id().to_string());
            self.compact_focus_selected = false;
        }
        if activity.source.is_agent() && activity.id.starts_with("hook:") {
            let parent_id = crate::sys::agents::hook_session_id(&activity.id);
            if parent_id != activity.id {
                self.pending_agent_prompts.remove(parent_id);
            }
            let prompt_only = matches!(activity.telemetry.hook_event.as_deref(), Some("userpromptsubmit" | "userpromptsubmitted"))
                || (activity.telemetry.hook_event.is_none() && activity.telemetry.tool.is_none() && activity.detail.as_deref() == Some("Working…"));
            let known_session = self.live.agents.native_sessions.contains(&activity.id);
            let already_active = self.live_activities.iter().any(|a| a.id == activity.id);
            if prompt_only && activity.state == LiveItemState::Working && !activity.id.ends_with(":default")
                && self.live.agents.native_sources.contains(&activity.source) && !known_session && !already_active
            {
                // Codex can submit short internal prompts that never become a user turn.
                // Wait for a transcript or subsequent tool hook before displaying them.
                if self.pending_agent_prompts.len() >= MAX_LIVE_ACTIVITIES {
                    if let Some(oldest) = self.pending_agent_prompts.values().min_by_key(|a| a.started).map(|a| a.id.clone()) {
                        self.pending_agent_prompts.remove(&oldest);
                    }
                }
                self.pending_agent_prompts.entry(activity.id.clone()).or_insert(activity);
                return;
            }
            if let Some(pending) = self.pending_agent_prompts.remove(&activity.id) {
                activity.started = pending.started;
                activity.started_unix_ms = pending.started_unix_ms;
            }
        }
        if activity.source.is_agent() && activity.id.starts_with("hook:") {
            let post_tool = matches!(activity.telemetry.hook_event.as_deref(), Some("posttooluse" | "posttoolusefailure"));
            if post_tool {
                let existing = self.live_activities.iter().find(|a| a.id == activity.id);
                let from_previous_turn = existing.is_some_and(|current| activity.started_unix_ms < current.started_unix_ms);
                if from_previous_turn || (existing.is_none() && self.agent_completion_times.contains_key(&activity.id)) {
                    return;
                }
            }
        }
        if activity.source != LiveSource::System {
            let previous = self.live_activities.iter().find(|a| a.id == activity.id).or_else(|| self.live_activities.iter().find(|a| a.source == activity.source && a.id.ends_with("-passive"))).map(|a| a.state);
            let notify = match activity.state {
                LiveItemState::Working => matches!(previous, None | Some(LiveItemState::Done | LiveItemState::Info)),
                LiveItemState::Waiting | LiveItemState::Error | LiveItemState::Done => previous != Some(activity.state),
                LiveItemState::Info => false,
            };
            if previous == Some(LiveItemState::Waiting) && activity.state == LiveItemState::Working {
                let notice_id = format!("{}:notice", activity.id);
                self.live_events.retain(|e| e.id != notice_id);
            }
            if notify {
                let now = Instant::now();
                self.push_live_event(LiveEvent {
                    id: format!("{}:notice", activity.id), source: activity.source, state: activity.state,
                    title: activity.source.label().to_string(),
                    detail: Some(match activity.state {
                        LiveItemState::Working => "Started working".into(),
                        _ => activity.detail.clone().unwrap_or_else(|| activity.title.clone()),
                    }), progress: None,
                    priority: if activity.state == LiveItemState::Waiting { 7 } else { 5 },
                    started: now, until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: activity.target_hwnd,
                    target_url: activity.target_url.clone(), system_icon: None,
                });
            }
            let session_id = activity.session_id().to_string();
            if self.agent_history.len() >= 64 && !self.agent_history.contains_key(&session_id) {
                if let Some(oldest) = self.agent_history.iter().min_by_key(|(_, entries)| entries.last().map(|e| e.at)).map(|(id, _)| id.clone()) {
                    self.agent_history.remove(&oldest);
                }
            }
            let entries = self.agent_history.entry(session_id).or_default();
            let detail = activity.detail.clone().unwrap_or_else(|| activity.title.clone());
            if !entries.last().is_some_and(|e| e.state == activity.state && e.detail == detail) {
                entries.push(AgentHistoryEntry { at: activity.updated, state: activity.state, detail });
                if entries.len() > 40 { entries.remove(0); }
            }
        }
        if activity.id.starts_with("hook:") && activity.telemetry.hook_event.as_deref() != Some("native_log") {
            self.last_agent_hook.insert(activity.source, Instant::now());
        }
        if let Some(pos) = self.live_activities.iter().position(|a| a.id == activity.id) {
            let old = &self.live_activities[pos];
            let mut activity = activity;
            let starts_turn = matches!(activity.telemetry.hook_event.as_deref(), Some("userpromptsubmit" | "userpromptsubmitted" | "preinvocation" | "beforesubmitprompt" | "beforeagent" | "pre_user_prompt"));
            if !starts_turn {
                activity.started = old.started;
                activity.started_unix_ms = old.started_unix_ms;
            }
            if activity.telemetry.session.is_some() || activity.id.starts_with("hook:") {
                activity.telemetry.fill_missing(&old.telemetry);
                if activity.progress.is_none() { activity.progress = old.progress; }
            }
            self.live_activities[pos] = activity;
        } else {
            self.live_activities.push(activity);
            // Keep list bounded; drop oldest non-waiting item if over cap
            while self.live_activities.len() > MAX_LIVE_ACTIVITIES {
                if let Some(drop_idx) = self
                    .live_activities
                    .iter()
                    .position(|a| a.state != LiveItemState::Waiting)
                {
                    self.live_activities.remove(drop_idx);
                } else {
                    self.live_activities.remove(0);
                }
            }
        }
        self.sync_compact_pages();
        self.dirty = true;
    }

    pub fn remove_live_activity(&mut self, id: &str) -> bool {
        let mut removed = self.remove_one_live_activity(id);
        if id.starts_with("hook:") && crate::sys::agents::hook_session_id(id) == id {
            let approvals: Vec<_> = self.live_activities.iter().filter(|activity| {
                crate::sys::agents::hook_session_id(&activity.id) == id
            }).map(|activity| activity.id.clone()).collect();
            for approval in approvals {
                removed |= self.remove_one_live_activity(&approval);
            }
        }
        removed
    }

    fn remove_one_live_activity(&mut self, id: &str) -> bool {
        self.pending_agent_prompts.remove(id);
        let removed_src = self
            .live_activities
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.source);
        let prev_len = self.live_activities.len();
        self.live_activities.retain(|a| a.id != id);
        if self.live_activities.len() != prev_len {
            let notice_id = format!("{id}:notice");
            self.live_events.retain(|e| e.id != notice_id);
            if let Some(src) = removed_src {
                if src != LiveSource::System {
                    let key = (src as usize).min(self.agent_done_until.len() - 1);
                    self.agent_done_until[key] = Some(Instant::now() + Duration::from_secs(60));
                }
            }
            let session_id = crate::sys::agents::hook_session_id(id);
            if !self.live_activities.iter().any(|a| a.session_id() == session_id) {
                self.live_card_alpha.remove(session_id);
                self.live_card_y_spring.remove(session_id);
                self.live_card_y_targets.remove(session_id);
                self.live_card_enter_spring.remove(session_id);
                if self.compact_activity_id.as_deref() == Some(session_id) {
                    self.compact_activity_id = None;
                }
            }
            self.sync_compact_pages();
            self.dirty = true;
            return true;
        }
        false
    }

    /// Desired ambient repaint interval in milliseconds, or `None` when nothing ambient needs ticking.
    /// Active working/waiting/error blobs & banners tick at ~30 FPS (`33 ms`); calm/sleeping blobs tick
    /// at ~10 FPS (`100 ms`) to cut idle full-panel repaints with no visible loss.
    pub fn ambient_anim_interval_ms(&self) -> Option<u32> {
        if self.is_live_event_banner_active()
            || (!self.expanded && self.config.live_agents_enabled && self.pending_agent_approval().is_some())
            || (self.expanded && self.release_notice_active)
        {
            return Some(33);
        }
        if !self.expanded && matches!(self.compact_page(), CompactPage::Activity(_)) {
            if !self.config.live_agents_enabled {
                return None;
            }
            let active = self.live_activities.iter().any(|a| {
                matches!(
                    a.state,
                    LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
                )
            });
            return Some(if active { 33 } else { 100 });
        }
        if self.expanded && !self.settings_open && self.active_tab == TabId::Today {
            if !self.config.live_agents_enabled {
                return None;
            }
            let active = self.visible_activity_indices().iter().any(|&i| {
                matches!(
                    self.live_activities[i].state,
                    LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
                )
            });
            return Some(if active { 33 } else { 100 });
        }
        if self.expanded && self.settings_open && self.settings_section == SettingsSection::Integrations {
            if !self.config.live_agents_enabled {
                return None;
            }
            let connected = self.is_integration_connected(self.selected_integration_agent);
            return Some(if connected { 50 } else { 100 });
        }
        None
    }

    pub fn has_live_animation(&self) -> bool {
        self.ambient_anim_interval_ms().is_some()
    }

    pub fn refresh_integration_status(&mut self) {
        self.integrations_claude_connected = crate::sys::integrations::is_connected(LiveSource::Claude);
        self.integrations_codex_connected = crate::sys::integrations::is_connected(LiveSource::Codex);
        self.integrations_antigravity_connected = crate::sys::integrations::is_connected(LiveSource::Antigravity);
        self.integrations_cursor_connected = crate::sys::integrations::is_connected(LiveSource::Cursor);
        self.integrations_gemini_connected = crate::sys::integrations::is_connected(LiveSource::Gemini);
        self.integrations_copilot_connected = crate::sys::integrations::is_connected(LiveSource::Copilot);
        self.integrations_windsurf_connected = crate::sys::integrations::is_connected(LiveSource::Windsurf);
    }

    pub fn is_integration_connected(&self, source: LiveSource) -> bool {
        match source {
            LiveSource::Claude => self.integrations_claude_connected,
            LiveSource::Codex => self.integrations_codex_connected,
            LiveSource::Antigravity => self.integrations_antigravity_connected,
            LiveSource::Cursor => self.integrations_cursor_connected,
            LiveSource::Gemini => self.integrations_gemini_connected,
            LiveSource::Copilot => self.integrations_copilot_connected,
            LiveSource::Windsurf => self.integrations_windsurf_connected,
            _ => false,
        }
    }

    fn is_real_audio_name(name: &str, placeholder: &str) -> bool {
        !name.is_empty() && !name.eq_ignore_ascii_case(placeholder)
    }

    /// Compares the latest `LiveSnapshot` against previously seen **real** values and emits
    /// icon-only system alert banners (not shown in Today -> Live):
    /// - Audio output / input device switches
    /// - Wi-Fi disconnect / reconnect
    /// - Bluetooth device connect / disconnect
    /// Silently ignores defaults/placeholders and seeds on the first real reading so startup never spams.
    pub fn sync_first_party_live_events(&mut self) -> bool {
        let cur_out = self.live.audio.device_name.trim().to_string();
        let cur_in = self.live.audio.mic_device_name.trim().to_string();
        let cur_wifi_on = self.live.controls.wifi_on;
        let cur_ssid = self
            .live
            .wifi_networks
            .iter()
            .find(|n| n.connected)
            .map(|n| n.ssid.clone());
        let cur_bt: Vec<(u64, String)> = self
            .live
            .bt_devices
            .iter()
            .filter(|d| d.connected)
            .map(|d| (d.address, d.name.clone()))
            .collect();

        let now = Instant::now();
        let mut emitted = false;

        // Audio output: seed on first real device name, notify only on subsequent switches.
        if Self::is_real_audio_name(&cur_out, "Default Audio") {
            if let Some(prev) = self.live_prev_output_device.as_ref() {
                if prev != &cur_out {
                    self.push_live_event(LiveEvent {
                        id: "fp-audio-out".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Info,
                        title: "Audio Output".into(),
                        detail: Some(cur_out.clone()),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(3200)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::AudioOut),
                    });
                    emitted = true;
                }
            }
            self.live_prev_output_device = Some(cur_out);
        }

        // Audio input: seed on first real device name, notify only on subsequent switches.
        if Self::is_real_audio_name(&cur_in, "No Microphone") {
            if let Some(prev) = self.live_prev_input_device.as_ref() {
                if prev != &cur_in {
                    self.push_live_event(LiveEvent {
                        id: "fp-audio-in".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Info,
                        title: "Microphone".into(),
                        detail: Some(cur_in.clone()),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(3200)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::AudioIn),
                    });
                    emitted = true;
                }
            }
            self.live_prev_input_device = Some(cur_in);
        }

        // Wi-Fi state change: seed on first known Some(bool).
        if let Some(on) = cur_wifi_on {
            if let Some(prev_on) = self.live_prev_wifi_on {
                if prev_on != on {
                    let (st, detail) = if on {
                        (
                            LiveItemState::Done,
                            cur_ssid.clone().unwrap_or_else(|| "Connected".into()),
                        )
                    } else {
                        (LiveItemState::Error, "Disconnected".into())
                    };
                    self.push_live_event(LiveEvent {
                        id: "fp-wifi".into(),
                        source: LiveSource::System,
                        state: st,
                        title: "Wi-Fi".into(),
                        detail: Some(detail),
                        progress: None,
                        priority: 5,
                        started: now,
                        until: Some(now + Duration::from_millis(3800)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::Wifi),
                    });
                    emitted = true;
                }
            }
            self.live_prev_wifi_on = Some(on);
        }
        self.live_prev_wifi_ssid = cur_ssid;

        // Bluetooth: seed silently on first non-empty snapshot or after initial poll.
        if !self.live_bt_seeded {
            if !self.live.bt_devices.is_empty() || self.live_fp_seeded {
                self.live_bt_seeded = true;
                self.live_prev_bt_connected = cur_bt;
            }
            self.live_fp_seeded = true;
            return emitted;
        }

        let prev_bt = std::mem::take(&mut self.live_prev_bt_connected);
        for (addr, name) in &cur_bt {
            if !prev_bt.iter().any(|(a, _)| a == addr) {
                self.push_live_event(LiveEvent {
                    id: format!("fp-bt-{addr:x}"),
                    source: LiveSource::System,
                    state: LiveItemState::Done,
                    title: name.clone(),
                    detail: Some("Connected".into()),
                    progress: None,
                    priority: 5,
                    started: now,
                    until: Some(now + Duration::from_millis(4000)),
                    sticky: false,
                    paused_remaining: None,
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                    system_icon: Some(SystemAlertIcon::Bluetooth),
                });
                emitted = true;
            }
        }
        for (addr, name) in &prev_bt {
            if !cur_bt.iter().any(|(a, _)| a == addr) {
                self.push_live_event(LiveEvent {
                    id: format!("fp-bt-{addr:x}"),
                    source: LiveSource::System,
                    state: LiveItemState::Info,
                    title: name.clone(),
                    detail: Some("Disconnected".into()),
                    progress: None,
                    priority: 4,
                    started: now,
                    until: Some(now + Duration::from_millis(3400)),
                    sticky: false,
                    paused_remaining: None,
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                    system_icon: Some(SystemAlertIcon::Bluetooth),
                });
                emitted = true;
            }
        }
        self.live_prev_bt_connected = cur_bt;

        emitted
    }

    /// Updates or clears the active browser download `LiveActivity` and emits a quick
    /// completion banner when a tracked download finishes.
    pub fn sync_discovered_agents(&mut self) -> bool {
        let now = Instant::now();
        let snap = self.live.agents.clone();
        let mut changed = false;
        let mut keep_passive_ids = std::collections::HashSet::new();
        let now_ms = crate::sys::agents::now_unix_ms();
        self.agent_completion_times.retain(|_, ts| now_ms.saturating_sub(*ts) < 30 * 60 * 1000);
        // Reconcile lost Stop messages and native turn-completion records even when a hook card exists.
        let completed: Vec<_> = self.live_activities.iter().filter_map(|activity| {
            if !activity.source.is_agent() || !activity.id.starts_with("hook:") { return None; }
            let session_id = crate::sys::agents::hook_session_id(&activity.id);
            let default_id = crate::sys::agents::hook_activity_id(activity.source, None);
            let completed_ms = snap.completed_sessions.get(session_id).or_else(|| {
                let unique = self.live_activities.iter().filter(|a| a.source == activity.source && a.id.starts_with("hook:")).all(|a| a.session_id() == session_id);
                if unique { snap.completed_sessions.get(&default_id) } else { None }
            }).copied()?;
            let started_ms = activity.started_unix_ms;
            let has_newer_activity = self.live_activities.iter().any(|other| {
                crate::sys::agents::hook_session_id(&other.id) == session_id
                    && other.started_unix_ms > completed_ms
            });
            (completed_ms >= started_ms && !has_newer_activity).then(|| (session_id.to_string(), activity.source, completed_ms))
        }).collect();
        for (id, source, completed_ms) in completed {
            if self.finish_hook_activity(&id, source, completed_ms) {
                self.push_live_event(LiveEvent {
                    id: format!("{id}:recovered"), source, state: LiveItemState::Done,
                    title: source.label().to_string(), detail: Some("Task complete".into()),
                    progress: None, priority: 5, started: now,
                    until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: None,
                    target_url: None, system_icon: None,
                });
                changed = true;
            }
        }
        for (id, completed_ms) in &snap.completed_sessions {
            if now_ms.saturating_sub(*completed_ms) < 30 * 60 * 1000 {
                self.agent_completion_times.entry(id.clone()).and_modify(|old| *old = (*old).max(*completed_ms)).or_insert(*completed_ms);
            }
        }

        let confirmed: Vec<_> = self.pending_agent_prompts.iter().filter_map(|(id, activity)| {
            if snap.native_sessions.contains(id) && !snap.completed_sessions.get(id).is_some_and(|completed| {
                *completed >= activity.started_unix_ms
            }) {
                Some(id.clone())
            } else {
                None
            }
        }).collect();
        for id in confirmed {
            if let Some(activity) = self.pending_agent_prompts.remove(&id) {
                self.upsert_live_activity(activity);
                changed = true;
            }
        }
        self.pending_agent_prompts.retain(|_, activity| now.saturating_duration_since(activity.started) < Duration::from_secs(15));

        for hint in &snap.hints {
            if hint.id.contains(":approval:native:") {
                if self.agent_completion_times.get(&hint.hook_id).is_some_and(|completed| *completed >= hint.observed_ms) { continue; }
                keep_passive_ids.insert(hint.id.clone());
                if !self.live_activities.iter().any(|a| a.id == hint.id) {
                    self.upsert_live_activity(LiveActivity {
                        id: hint.id.clone(), source: hint.source, state: hint.state, title: hint.title.clone(), detail: Some(hint.detail.clone()),
                        progress: None, started: now, updated: now, started_unix_ms: hint.observed_ms,
                        actions: vec![LiveAction { id: "open_codex".into(), label: "Open Codex".into(), is_primary: false, is_destructive: false }],
                        target_hwnd: hint.target_hwnd, target_url: None,
                        telemetry: AgentTelemetry { hook_event: Some("native_log".into()), ..Default::default() },
                    });
                    changed = true;
                }
                continue;
            }
            // Only truly active/waiting/errored sessions become working cards; idle apps stay resting.
            if !matches!(
                hint.state,
                LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
            ) {
                continue;
            }
            let default_id = crate::sys::agents::hook_activity_id(hint.source, None);
            if self.agent_completion_times.get(&hint.hook_id).into_iter().chain(self.agent_completion_times.get(&default_id)).any(|completed| *completed >= hint.observed_ms) {
                continue;
            }
            // If an instant hook card is already active for this agent, prefer it and keep passive hidden.
            let has_hook_card = self
                .live_activities
                .iter()
                .any(|a| a.source == hint.source && !a.id.ends_with("-passive"));
            if has_hook_card {
                continue;
            }
            keep_passive_ids.insert(hint.id.clone());
            let detail = if hint.tokens >= 1000 {
                format!("{} · {}k tok", hint.detail, hint.tokens / 1000)
            } else if hint.tokens > 0 {
                format!("{} · {} tok", hint.detail, hint.tokens)
            } else {
                hint.detail.clone()
            };
            let started = self
                .live_activities
                .iter()
                .find(|a| a.id == hint.id)
                .map(|a| a.started)
                .unwrap_or(now);
            let existing = self.live_activities.iter().find(|a| a.id == hint.id);
            let same = existing.is_some_and(|a| {
                a.state == hint.state
                    && a.detail.as_deref() == Some(detail.as_str())
                    && a.target_hwnd == hint.target_hwnd
            });
            if !same {
                self.upsert_live_activity(LiveActivity {
                    id: hint.id.clone(),
                    source: hint.source,
                    state: hint.state,
                    title: hint.title.clone(),
                    detail: Some(detail),
                    progress: None,
                    started,
                    updated: now,
                    started_unix_ms: now_ms,
                    actions: Vec::new(),
                    target_hwnd: hint.target_hwnd,
                    target_url: None,
                    telemetry: AgentTelemetry::default(),
                });
                changed = true;
            }
        }

        let finished: Vec<_> = self.live_activities.iter()
            .filter(|a| (a.id.ends_with("-passive") || a.telemetry.hook_event.as_deref() == Some("native_log")) && !keep_passive_ids.contains(&a.id))
            .map(|a| (a.id.clone(), a.source)).collect();
        for (id, source) in finished {
            self.remove_live_activity(&id);
            let still_working = self.live_activities.iter().any(|a| a.source == source && matches!(a.state, LiveItemState::Working | LiveItemState::Waiting));
            if !still_working {
                self.push_live_event(LiveEvent {
                    id: format!("{id}:done"), source, state: LiveItemState::Done,
                    title: source.label().to_string(), detail: Some("Activity ended".into()),
                    progress: None, priority: 5, started: now,
                    until: Some(now + Duration::from_secs(5)), sticky: false,
                    paused_remaining: None, actions: Vec::new(), target_hwnd: None,
                    target_url: None, system_icon: None,
                });
            }
            changed = true;
        }
        changed
    }

    pub fn sync_active_downloads(&mut self, found: Option<crate::sys::downloads::ActiveDownload>) -> bool {
        let now = Instant::now();
        match found {
            Some(dl) => {
                let size = crate::sys::downloads::format_bytes(dl.bytes);
                let detail = if dl.active_count > 1 {
                    format!("{size}  ·  +{} more", dl.active_count - 1)
                } else {
                    size
                };
                let started = self
                    .live_activities
                    .iter()
                    .find(|a| a.id == "downloads-active")
                    .map(|a| a.started)
                    .unwrap_or(now);
                self.live_prev_download_name = Some(dl.display_name.clone());
                self.upsert_live_activity(LiveActivity {
                    telemetry: AgentTelemetry::default(),
                    id: "downloads-active".into(),
                    source: LiveSource::System,
                    state: LiveItemState::Working,
                    title: dl.display_name,
                    detail: Some(detail),
                    progress: None,
                    started,
                    updated: now,
                    started_unix_ms: crate::sys::agents::now_unix_ms(),
                    actions: Vec::new(),
                    target_hwnd: None,
                    target_url: None,
                });
                true
            }
            None => {
                let removed = self.remove_live_activity("downloads-active");
                if let Some(prev_name) = self.live_prev_download_name.take() {
                    self.push_live_event(LiveEvent {
                        id: "fp-download-done".into(),
                        source: LiveSource::System,
                        state: LiveItemState::Done,
                        title: "Download complete".into(),
                        detail: Some(prev_name),
                        progress: None,
                        priority: 4,
                        started: now,
                        until: Some(now + Duration::from_millis(4000)),
                        sticky: false,
                        paused_remaining: None,
                        actions: Vec::new(),
                        target_hwnd: None,
                        target_url: None,
                        system_icon: Some(SystemAlertIcon::Download),
                    });
                    return true;
                }
                removed
            }
        }
    }
}
