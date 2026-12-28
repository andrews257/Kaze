use super::*;

impl AppState {
    pub fn sync_focus_remaining_total(&mut self) {
        match self.focus_phase {
            FocusPhase::Focus { segment } => {
                let mut rem = self.focus_phase_remaining_secs.max(0.0);
                for idx in (segment + 1)..=self.focus_break_count {
                    rem += Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        idx,
                    ) as f32;
                }
                self.focus_remaining_secs = rem.clamp(0.0, self.focus_duration_secs as f32);
            }
            FocusPhase::Break { index } => {
                let mut rem = 0.0;
                for idx in (index + 1)..=self.focus_break_count {
                    rem += Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        idx,
                    ) as f32;
                }
                self.focus_remaining_secs = rem.clamp(0.0, self.focus_duration_secs as f32);
            }
        }
    }

    pub fn set_focus_duration_secs(&mut self, secs: u32) {
        let prev_rem = self.focus_animated_display_secs();
        let clamped = secs.clamp(60, 6 * 3600 + 59 * 60);
        self.focus_duration_secs = clamped;
        let total_mins = (clamped as f32 / 60.0).round() as u32;
        self.focus_hour_wheel_target = (total_mins / 60).clamp(0, 6) as f32;
        self.focus_wheel_target = (total_mins % 60) as f32;
        self.reset_focus_timer();
        // Smoothly roll the displayed countdown clock from the previous preset duration.
        self.focus_clock_anim = prev_rem;
        self.focus_clock_sliding = (prev_rem - clamped as f32).abs() > 0.5;
    }

    pub fn sync_focus_wheels_instant(&mut self) {
        let total_mins = (self.focus_duration_secs as f32 / 60.0).round() as u32;
        let h = (total_mins / 60).clamp(0, 6) as f32;
        let m = (total_mins % 60) as f32;
        self.focus_hour_wheel_pos = h;
        self.focus_hour_wheel_target = h;
        self.focus_wheel_pos = m;
        self.focus_wheel_target = m;
    }

    pub fn set_focus_hours_mins(&mut self, hours: u32, mins: u32) {
        let h = hours.clamp(0, 6);
        let m = mins.clamp(0, 59);
        let total_mins = (h * 60 + m).max(1);
        self.set_focus_duration_secs(total_mins * 60);
    }

    pub fn set_focus_break_count(&mut self, count: u32) {
        let clamped = count.clamp(0, 6);
        if self.focus_break_count != clamped {
            self.focus_breaks_prev = Some(self.focus_break_count.to_string());
            self.focus_breaks_dir = if clamped > self.focus_break_count { 1.0 } else { -1.0 };
            self.spring_focus_breaks_num.set(0.0);
            self.focus_break_count = clamped;
            if !self.focus_running && !self.focus_has_started {
                let seg0 = Self::focus_segment_secs(self.focus_duration_secs, clamped, 0);
                self.focus_phase = FocusPhase::Focus { segment: 0 };
                self.focus_phase_duration_secs = seg0;
                self.focus_phase_remaining_secs = seg0 as f32;
            }
            self.save_focus_timer_state();
            self.dirty = true;
        }
    }

    pub fn set_focus_break_mins(&mut self, mins: u32) {
        let clamped = mins.clamp(1, 30);
        let secs = clamped * 60;
        if self.focus_break_duration_secs != secs {
            let old_mins = (self.focus_break_duration_secs / 60).max(1);
            self.focus_break_dur_prev = Some(format!("{old_mins}m"));
            self.focus_break_dur_dir = if clamped > old_mins { 1.0 } else { -1.0 };
            self.spring_focus_break_dur_num.set(0.0);
            self.focus_break_duration_secs = secs;
            self.save_focus_timer_state();
            self.dirty = true;
        }
    }

    pub fn reset_focus_timer(&mut self) {
        let prev_rem = self.focus_display_remaining_secs();
        let seg0 = Self::focus_segment_secs(self.focus_duration_secs, self.focus_break_count, 0);
        self.focus_running = false;
        self.sync_compact_pages();
        self.focus_has_started = false;
        self.focus_phase = FocusPhase::Focus { segment: 0 };
        self.focus_phase_duration_secs = seg0;
        self.focus_phase_remaining_secs = seg0 as f32;
        self.focus_remaining_secs = self.focus_duration_secs as f32;
        // Keep focus_progress_anim & start focus_clock_anim from previous remaining time so reset animates smoothly.
        self.focus_clock_anim = prev_rem;
        self.focus_clock_sliding = (prev_rem - self.focus_duration_secs as f32).abs() > 0.5;
        self.focus_finished_flash = None;
        self.focus_sound_pending = None;
        self.save_focus_timer_state();
        self.dirty = true;
    }

    pub fn focus_animated_display_secs(&self) -> f32 {
        if self.focus_clock_sliding {
            self.focus_clock_anim.max(0.0)
        } else {
            self.focus_display_remaining_secs()
        }
    }

    pub fn set_focus_today_title(&mut self, next: &str) {
        if self.focus_today_title_cur != next {
            self.focus_today_title_prev = Some(std::mem::replace(
                &mut self.focus_today_title_cur,
                next.to_string(),
            ));
            self.spring_focus_today_title.set(0.0);
        }
    }

    pub fn set_focus_btn_label(&mut self, next: &str) {
        if self.focus_btn_cur != next {
            self.focus_btn_prev = Some(std::mem::replace(
                &mut self.focus_btn_cur,
                next.to_string(),
            ));
            self.spring_focus_btn.set(0.0);
        }
    }

    pub fn set_focus_badge_label(&mut self, next: &str) {
        if self.focus_badge_cur != next {
            self.focus_badge_prev = Some(std::mem::replace(
                &mut self.focus_badge_cur,
                next.to_string(),
            ));
            self.spring_focus_badge.set(0.0);
        }
    }

    pub fn toggle_focus_timer(&mut self) {
        if self.focus_running {
            self.focus_running = false;
            self.sync_compact_pages();
            self.save_focus_timer_state();
        } else {
            if !self.focus_has_started && self.focus_remaining_secs <= 0.0 {
                self.reset_focus_timer();
            }
            if !self.focus_has_started {
                let seg0 = Self::focus_segment_secs(
                    self.focus_duration_secs,
                    self.focus_break_count,
                    0,
                );
                self.focus_phase = FocusPhase::Focus { segment: 0 };
                self.focus_phase_duration_secs = seg0;
                self.focus_phase_remaining_secs = seg0 as f32;
                self.focus_remaining_secs = self.focus_duration_secs as f32;
                self.focus_progress_anim = 0.0;
                self.focus_has_started = true;
            }
            self.focus_running = true;
            self.focus_last_tick = Instant::now();
            self.focus_finished_flash = None;
        }
        self.dirty = true;
    }

    pub fn skip_focus_phase(&mut self) {
        if !self.focus_has_started && !self.focus_running {
            return;
        }
        let now = Instant::now();
        self.advance_focus_phase(now, false);
        self.save_focus_timer_state();
        self.dirty = true;
    }

    pub(super) fn advance_focus_phase(&mut self, now: Instant, play_alerts: bool) {
        use crate::sys::timer_sound::FocusSoundKind;
        match self.focus_phase {
            FocusPhase::Focus { segment } => {
                if segment < self.focus_break_count {
                    let break_secs = self.focus_break_duration_secs.max(60);
                    let elapsed_mins = (Self::focus_segment_secs(
                        self.focus_duration_secs,
                        self.focus_break_count,
                        segment,
                    ) as f32
                        / 60.0)
                        .round()
                        .max(1.0) as u32;
                    let break_mins = (break_secs / 60).max(1);
                    self.focus_phase = FocusPhase::Break { index: segment };
                    self.focus_phase_duration_secs = break_secs;
                    self.focus_phase_remaining_secs = break_secs as f32;
                    self.focus_progress_anim = 0.0;
                    self.sync_focus_remaining_total();
                    if play_alerts {
                        self.focus_sound_pending = Some(FocusSoundKind::BreakStart);
                        self.trigger_focus_banner(
                            FocusBannerKind::BreakStarted {
                                elapsed_mins,
                                break_mins,
                                break_num: segment + 1,
                                total_breaks: self.focus_break_count,
                            },
                            5200,
                        );
                    }
                } else {
                    self.focus_phase = FocusPhase::Focus { segment };
                    self.focus_phase_remaining_secs = 0.0;
                    self.focus_remaining_secs = 0.0;
                    self.focus_progress_anim = 1.0;
                    self.focus_running = false;
                    self.sync_compact_pages();
                    self.focus_has_started = false;
                    self.focus_finished_flash = Some(now);
                    if play_alerts {
                        self.focus_sound_pending = Some(FocusSoundKind::SessionComplete);
                        self.trigger_focus_banner(
                            FocusBannerKind::SessionComplete {
                                focus_mins: (self.focus_duration_secs / 60).max(1),
                                breaks_taken: self.focus_break_count,
                            },
                            5800,
                        );
                    }
                }
            }
            FocusPhase::Break { index } => {
                let next_seg = index + 1;
                let seg_secs = Self::focus_segment_secs(
                    self.focus_duration_secs,
                    self.focus_break_count,
                    next_seg,
                );
                let seg_mins = (seg_secs as f32 / 60.0).round().max(1.0) as u32;
                self.focus_phase = FocusPhase::Focus { segment: next_seg };
                self.focus_phase_duration_secs = seg_secs;
                self.focus_phase_remaining_secs = seg_secs as f32;
                self.focus_progress_anim = 0.0;
                self.sync_focus_remaining_total();
                if play_alerts {
                    self.focus_sound_pending = Some(FocusSoundKind::BreakEnd);
                    self.trigger_focus_banner(
                        FocusBannerKind::BreakEnded {
                            next_part: next_seg + 1,
                            total_parts: self.focus_break_count + 1,
                            segment_mins: seg_mins,
                        },
                        4600,
                    );
                }
            }
        }
    }

    pub fn load_focus_timer_state(&mut self) {
        let Some(path) = crate::config::app_data_dir().map(|d| d.join("timer.json")) else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return;
        };
        self.restore_focus_timer_snapshot(&raw);
    }

    pub(super) fn restore_focus_timer_snapshot(&mut self, raw: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let Some((duration, remaining, break_count, break_secs)) = parse_timer_snapshot(&value) else {
            return;
        };

        self.focus_duration_secs = duration;
        self.focus_break_count = break_count;
        self.focus_break_duration_secs = break_secs;
        self.sync_focus_wheels_instant();

        let saved_phase = serde_json::from_value::<FocusPhase>(value["phase"].clone())
            .ok()
            .zip(value["phase_remaining_secs"].as_f64())
            .and_then(|(phase, seconds)| {
                let phase_duration = match phase {
                    FocusPhase::Focus { segment } if segment <= break_count => {
                        Self::focus_segment_secs(duration, break_count, segment)
                    }
                    FocusPhase::Break { index } if index < break_count => break_secs,
                    _ => return None,
                };
                Some((phase, phase_duration, seconds.clamp(0.0, f64::from(phase_duration)) as f32))
            });

        let (phase, phase_duration, phase_remaining) = saved_phase.unwrap_or_else(|| {
            // Legacy snapshots only stored total focus time. At a boundary, resume
            // the next focus segment because the elapsed break time is unknown.
            let mut elapsed = duration as f32 - remaining;
            for segment in 0..break_count {
                let secs = Self::focus_segment_secs(duration, break_count, segment);
                if elapsed < secs as f32 {
                    return (FocusPhase::Focus { segment }, secs, secs as f32 - elapsed);
                }
                elapsed -= secs as f32;
            }
            let secs = Self::focus_segment_secs(duration, break_count, break_count);
            (FocusPhase::Focus { segment: break_count }, secs, (secs as f32 - elapsed).max(0.0))
        });

        self.focus_phase = phase;
        self.focus_phase_duration_secs = phase_duration;
        self.focus_phase_remaining_secs = phase_remaining;
        self.focus_has_started = saved_phase
            .and_then(|_| value["has_started"].as_bool())
            .unwrap_or(remaining > 0.0 && remaining < duration as f32);
        self.focus_running = false;
        self.focus_finished_flash = None;
        self.sync_focus_remaining_total();
    }

    pub fn save_focus_timer_state(&self) {
        let Some(path) = crate::config::app_data_dir().map(|d| d.join("timer.json")) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.focus_timer_snapshot().to_string());
    }

    pub(super) fn focus_timer_snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "duration_secs": self.focus_duration_secs,
            "remaining_secs": self.focus_remaining_secs.max(0.0),
            "break_count": self.focus_break_count,
            "break_duration_secs": self.focus_break_duration_secs,
            "phase": self.focus_phase,
            "phase_remaining_secs": self.focus_phase_remaining_secs,
            "has_started": self.focus_has_started,
        })
    }

    /// Advances the Focus Timer using wall-clock `Instant` without requiring a 100Hz timer.
    /// Returns true if the displayed second changed, phase transitioned, or session completed.
    pub fn step_focus_timer(&mut self) -> bool {
        if !self.focus_running {
            return false;
        }
        let now = Instant::now();
        let dt = (now - self.focus_last_tick).as_secs_f32().max(0.0);
        self.focus_last_tick = now;

        let prev_sec = self.focus_phase_remaining_secs.ceil() as u32;
        self.focus_phase_remaining_secs = (self.focus_phase_remaining_secs - dt).max(0.0);
        let next_sec = self.focus_phase_remaining_secs.ceil() as u32;
        self.sync_focus_remaining_total();

        if self.focus_phase_remaining_secs <= 0.0 {
            self.advance_focus_phase(now, true);
            self.dirty = true;
            return true;
        }
        if next_sec != prev_sec || (self.expanded && self.active_tab == TabId::Today) {
            self.dirty = true;
            return true;
        }
        false
    }
}

pub(super) fn parse_timer_snapshot(v: &serde_json::Value) -> Option<(u32, f32, u32, u32)> {
    let duration = v.get("duration_secs")?.as_u64()?.clamp(60, 6 * 3600 + 59 * 60) as u32;
    let remaining = v.get("remaining_secs")?.as_f64()? as f32;
    if !remaining.is_finite() {
        return None;
    }
    let break_count = v
        .get("break_count")
        .and_then(|x| x.as_u64())
        .map(|x| x.clamp(0, 6) as u32)
        .unwrap_or(0);
    let break_dur = v
        .get("break_duration_secs")
        .and_then(|x| x.as_u64())
        .map(|x| x.clamp(60, 30 * 60) as u32)
        .unwrap_or(2 * 60);
    Some((duration, remaining.clamp(0.0, duration as f32), break_count, break_dur))
}
