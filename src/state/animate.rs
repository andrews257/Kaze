use super::*;

impl AppState {
    pub fn step_animations(&mut self) -> bool {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;

        let hold_expired = self.refresh_lyrics_hold();
        let banner_expired = self.refresh_battery_banner();
        let focus_banner_expired = self.refresh_focus_banner();
        let dev_banner_expired = self.refresh_dev_msg_banner();
        let adjustment_expired = self.refresh_adjustment();
        let live_event_expired = self.refresh_live_events();
        let mut any_moved = hold_expired
            || banner_expired
            || focus_banner_expired
            || dev_banner_expired
            || adjustment_expired
            || live_event_expired;
        if self.is_battery_banner_active() {
            self.battery_anim_phase = (self.battery_anim_phase + dt * 4.2) % std::f32::consts::TAU;
            any_moved = true;
        }
        if self.is_focus_banner_active() || (self.focus_is_on_break() && self.focus_running) {
            self.focus_banner_phase = (self.focus_banner_phase + dt * 4.0) % std::f32::consts::TAU;
            any_moved = true;
        }
        if self.has_live_animation() {
            // Keep monotonic (no 4.19s wrap jump on non-integer sine frequencies)
            self.live_anim_phase += dt * 3.0;
            if self.live_anim_phase > 100_000.0 {
                self.live_anim_phase = 0.0;
            }
            any_moved = true;
        }

        let (tw, th) = self.target_size();
        let target_hide = if self.should_hide() { 1.0 } else { 0.0 };
        let target_exp = if self.expanded { 1.0 } else { 0.0 };
        let target_settings = if self.settings_open { 1.0 } else { 0.0 };
        let target_media = if self.compact_page() == CompactPage::Media { 1.0 } else { 0.0 };
        let target_power = if self.pending_power.is_some() { 1.0 } else { 0.0 };
        let target_oled = if self.config.appearance_mode == AppearanceMode::OledBlack {
            1.0
        } else {
            0.0
        };

        let oled_diff = target_oled - self.appearance_oled_anim;
        if oled_diff.abs() > 0.001 {
            let step = dt / 0.60;
            if oled_diff.abs() <= step {
                self.appearance_oled_anim = target_oled;
            } else {
                self.appearance_oled_anim += oled_diff.signum() * step;
            }
            any_moved = true;
        } else {
            self.appearance_oled_anim = target_oled;
        }
        let target_posture = if self.effective_posture() == Posture::FloatingPill {
            1.0
        } else {
            0.0
        };
        if self.spring_posture.step(target_posture, dt, 240.0, 22.0, 0.002) {
            any_moved = true;
        }
        self.posture_anim = self.spring_posture.value.clamp(-0.15, 1.15);

        let fs_target = if self.lyrics_fullscreen { 1.0 } else { 0.0 };
        let fs_diff = fs_target - self.lyrics_fs_progress;
        if fs_diff.abs() > 0.002 {
            // Smooth cubic-like exponential glide: gentle ~0.38s entry, crisp ~0.26s exit.
            let speed = if fs_target > self.lyrics_fs_progress { 9.5 } else { 13.0 };
            self.lyrics_fs_progress += fs_diff * (1.0 - (-speed * dt).exp());
            if (fs_target - self.lyrics_fs_progress).abs() <= 0.002 {
                self.lyrics_fs_progress = fs_target;
            }
            any_moved = true;
        } else {
            self.lyrics_fs_progress = fs_target;
        }

        if self.lyrics_fullscreen {
            let hud_hover = self.hover_t(HitAction::ToggleLyricsLayout) > 0.15
                || self.hover_t(HitAction::ToggleLyricsFullscreen) > 0.15;
            if hud_hover {
                self.lyrics_fs_hud_last_move = now;
            }
            let elapsed = now.saturating_duration_since(self.lyrics_fs_hud_last_move).as_secs_f32();
            let target_hud = if elapsed < 2.2 { 1.0 } else { 0.0 };
            if elapsed < 2.2 {
                // Keep animation timer alive while waiting for auto-hide deadline.
                any_moved = true;
            }
            let speed = if target_hud > self.lyrics_fs_hud_alpha { 10.0 } else { 3.2 };
            let diff = target_hud - self.lyrics_fs_hud_alpha;
            if diff.abs() > 0.004 {
                self.lyrics_fs_hud_alpha += diff * (1.0 - (-speed * dt).exp());
                any_moved = true;
            } else {
                self.lyrics_fs_hud_alpha = target_hud;
            }
        }

        let compact_w = if self.expanded {
            self.compact_origin.0
        } else {
            tw
        };
        let floating_drag = self.effective_posture() == Posture::FloatingPill;
        let (_unlocked, drag_moving) = self.notch_drag.step(
            now,
            dt,
            self.config.notch_anchor,
            self.config.notch_offset,
            self.active_monitor_width_dips,
            compact_w,
            floating_drag,
        );
        any_moved |= drag_moving;

        // Snappy organic spring physics for shell geometry & transitions
        if self.expanded && self.expand_progress == 0.0 {
            self.compact_origin = (self.anim_w, self.anim_h);
        } else if !self.expanded && self.expand_progress >= 0.999 {
            self.compact_origin = (tw, th);
        }
        let (k, damping) = if self.expanded { (320.0, 32.0) } else { (420.0, 37.0) };
        any_moved |= self.spring_w.step(tw, dt, k, damping, 0.35);
        any_moved |= self.spring_h.step(th, dt, k, damping, 0.35);
        if self.artwork_mix < 1.0 {
            self.artwork_mix = (self.artwork_mix + dt / 0.28).min(1.0);
            any_moved = true;
        }
        if self.live.today.weather.loading {
            self.weather_spin_angle = (self.weather_spin_angle + dt * 360.0) % 360.0;
            if self.expanded && !self.settings_open && self.active_tab == TabId::Today {
                any_moved = true;
            }
        } else if self.weather_spin_angle != 0.0 {
            self.weather_spin_angle = 0.0;
            any_moved = true;
        }
        any_moved |= self.spring_hide.step(target_hide, dt, 320.0, 34.0, 0.004);
        any_moved |= self.spring_expand.step(target_exp, dt, k, damping, 0.0005);
        if self.active_drag != Some(ActiveDrag::FocusWheel) {
            let diff = self.focus_wheel_target - self.focus_wheel_pos;
            if diff.abs() > 0.002 {
                self.focus_wheel_pos += diff * (1.0 - (-18.0 * dt).exp());
                if (self.focus_wheel_target - self.focus_wheel_pos).abs() <= 0.004 {
                    self.focus_wheel_pos = self.focus_wheel_target;
                } else {
                    any_moved = true;
                }
            } else {
                self.focus_wheel_pos = self.focus_wheel_target;
            }
        }
        if self.active_drag != Some(ActiveDrag::FocusHourWheel) {
            let diff = self.focus_hour_wheel_target - self.focus_hour_wheel_pos;
            if diff.abs() > 0.002 {
                self.focus_hour_wheel_pos += diff * (1.0 - (-18.0 * dt).exp());
                if (self.focus_hour_wheel_target - self.focus_hour_wheel_pos).abs() <= 0.004 {
                    self.focus_hour_wheel_pos = self.focus_hour_wheel_target;
                } else {
                    any_moved = true;
                }
            } else {
                self.focus_hour_wheel_pos = self.focus_hour_wheel_target;
            }
        }
        if self.spring_focus_breaks_num.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_breaks_prev = None;
        }
        if self.spring_focus_break_dur_num.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_break_dur_prev = None;
        }
        let target_fp = if self.focus_has_started || self.focus_running {
            self.focus_phase_progress()
        } else if self.focus_finished_flash.is_some() {
            1.0
        } else {
            0.0
        };
        let fp_diff = target_fp - self.focus_progress_anim;
        if fp_diff.abs() > 0.0005 {
            self.focus_progress_anim += fp_diff * (1.0 - (-10.0 * dt).exp());
            if (target_fp - self.focus_progress_anim).abs() <= 0.0005 {
                self.focus_progress_anim = target_fp;
            } else {
                any_moved = true;
            }
        } else {
            self.focus_progress_anim = target_fp;
        }

        // Smooth crossfade between scroll wheels (0.0) and active countdown clock (1.0) in Focus sub-page.
        let focus_active_target = if self.focus_has_started || self.focus_running {
            1.0
        } else {
            0.0
        };
        let fa_diff = focus_active_target - self.focus_active_anim;
        if fa_diff.abs() > 0.003 {
            self.focus_active_anim += fa_diff * (1.0 - (-11.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_active_anim = focus_active_target;
        }

        // Smooth ambient glow fade for start/pause/reset/complete.
        let focus_glow_target = if self.focus_running
            || self
                .focus_finished_flash
                .map(|t| t.elapsed().as_secs_f32() < 4.5)
                .unwrap_or(false)
        {
            1.0
        } else {
            0.0
        };
        let fg_diff = focus_glow_target - self.focus_glow_anim;
        if fg_diff.abs() > 0.003 {
            self.focus_glow_anim += fg_diff * (1.0 - (-9.5 * dt).exp());
            any_moved = true;
        } else {
            self.focus_glow_anim = focus_glow_target;
        }

        // Smooth sound toggle transition in Focus sub-page.
        let focus_sound_target = if self.config.timer_sound_enabled { 1.0 } else { 0.0 };
        let fs_diff = focus_sound_target - self.focus_sound_anim;
        if fs_diff.abs() > 0.003 {
            self.focus_sound_anim += fs_diff * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_sound_anim = focus_sound_target;
        }

        // Smooth countdown roll back to full duration when reset is clicked.
        if self.focus_clock_sliding {
            let target_rem = self.focus_display_remaining_secs();
            let rem_diff = target_rem - self.focus_clock_anim;
            if rem_diff.abs() <= 0.4 {
                self.focus_clock_anim = target_rem;
                self.focus_clock_sliding = false;
            } else {
                self.focus_clock_anim += rem_diff * (1.0 - (-11.0 * dt).exp());
                any_moved = true;
            }
        } else {
            self.focus_clock_anim = self.focus_display_remaining_secs();
        }

        // Stretchy preset pills on Today's Focus card & Focus sub-page.
        let today_presets = [300u32, 900, 1500, 2700];
        let sub_presets = [900u32, 1500, 2700, 3600, 5400];
        let today_idx = today_presets.iter().position(|&s| s == self.focus_duration_secs);
        let sub_mins = (self.focus_duration_secs as f32 / 60.0).round() as u32;
        let sub_idx = sub_presets.iter().position(|&s| s / 60 == sub_mins);
        let target_today_a = if today_idx.is_some() { 1.0 } else { 0.0 };
        let target_sub_a = if sub_idx.is_some() { 1.0 } else { 0.0 };
        if (self.focus_today_preset_alpha - target_today_a).abs() > 0.005 {
            self.focus_today_preset_alpha +=
                (target_today_a - self.focus_today_preset_alpha) * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_today_preset_alpha = target_today_a;
        }
        if (self.focus_sub_preset_alpha - target_sub_a).abs() > 0.005 {
            self.focus_sub_preset_alpha +=
                (target_sub_a - self.focus_sub_preset_alpha) * (1.0 - (-14.0 * dt).exp());
            any_moved = true;
        } else {
            self.focus_sub_preset_alpha = target_sub_a;
        }
        if let Some(i) = today_idx {
            let p = i as f32;
            any_moved |= self
                .focus_today_preset_pill
                .step(p, p + 1.0, dt, SETTINGS_SELECTION_EPSILON);
        }
        if let Some(i) = sub_idx {
            let p = i as f32;
            any_moved |= self
                .focus_sub_preset_pill
                .step(p, p + 1.0, dt, SETTINGS_SELECTION_EPSILON);
        }

        // Crossfade/slide springs for Focus status/title/button text.
        if self.spring_focus_today_title.step(1.0, dt, 420.0, 36.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_today_title_prev = None;
        }
        if self.spring_focus_btn.step(1.0, dt, 460.0, 38.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_btn_prev = None;
        }
        if self.spring_focus_badge.step(1.0, dt, 420.0, 36.0, 0.004) {
            any_moved = true;
        } else {
            self.focus_badge_prev = None;
        }
        any_moved |= self
            .spring_settings
            .step(target_settings, dt, 380.0, 38.0, 0.004);
        any_moved |= self
            .spring_media
            .step(target_media, dt, 300.0, 33.0, 0.004);
        any_moved |= self.spring_tab.step(1.0, dt, 560.0, 46.0, 0.004);
        let lyrics_tab_target = self.lyrics_tab_target();
        if self.expanded || self.expand_progress > 0.0 {
            any_moved |= self
                .lyrics_tab_spring
                .step(lyrics_tab_target, dt, 340.0, 37.0, 0.004);
        } else {
            self.lyrics_tab_spring.set(lyrics_tab_target);
        }
        any_moved |= self.spring_lyric.step(1.0, dt, 500.0, 42.0, 0.004);
        if self.spring_lyric_nudge.step(1.0, dt, 520.0, 42.0, 0.004) {
            any_moved = true;
        } else {
            self.lyric_nudge_prev = None;
        }
        any_moved |= self
            .spring_picker_detail
            .step(1.0, dt, 520.0, 44.0, 0.004);
        any_moved |= self.spring_power_confirm.step(target_power, dt, 380.0, 36.0, 0.004);

        if self.media_clock_slew.abs() > 0.004 {
            self.media_clock_slew *= (-6.5 * dt as f64).exp();
            if self.media_clock_slew.abs() <= 0.004 {
                self.media_clock_slew = 0.0;
            } else {
                any_moved = true;
            }
        } else {
            self.media_clock_slew = 0.0;
        }

        if self.should_drive_lyrics() {
            if let Some((_, until)) = self.lyric_manual_scroll {
                if now >= until {
                    self.lyric_manual_scroll = None;
                    self.lyric_returning = true;
                    any_moved = true;
                }
            }
            let (next_idx, _) = self.active_lyric_text();
            if next_idx != self.active_lyric_idx {
                self.previous_lyric = self.active_lyric_idx;
                self.active_lyric_idx = next_idx;
                self.spring_lyric.set(0.0);
                any_moved = true;
            }
            let target_scroll = self.lyric_target();
            let diff = target_scroll - self.lyric_scroll_pos;
            if self.lyric_manual_scroll.is_none() && !self.lyric_returning && diff.abs() > 4.5 {
                self.lyric_scroll_pos = target_scroll;
                self.lyric_scroll_vel = 0.0;
            } else {
                // Smooth damped spring so manual scrolls and auto-returns feel organic (Apple Music style).
                let stiffness = if self.lyric_manual_scroll.is_some() {
                    240.0
                } else {
                    165.0
                };
                let damping = if self.lyric_manual_scroll.is_some() {
                    30.0
                } else {
                    25.0
                };
                let accel = diff * stiffness - self.lyric_scroll_vel * damping;
                self.lyric_scroll_vel += accel * dt;
                self.lyric_scroll_pos += self.lyric_scroll_vel * dt;
                if (target_scroll - self.lyric_scroll_pos).abs() <= 0.004
                    && self.lyric_scroll_vel.abs() <= 0.01
                {
                    self.lyric_scroll_pos = target_scroll;
                    self.lyric_scroll_vel = 0.0;
                    self.lyric_returning = false;
                } else {
                    any_moved = true;
                }
            }
        } else {
            if self.active_lyric_idx.is_some() {
                self.lyric_scroll_vel = 0.0;
                self.lyric_returning = false;
                self.active_lyric_idx = None;
            }
            self.previous_lyric = None;
            self.lyric_scroll_pos = -1.0;
        }
        if self.tab_pill_init {
            if let Some((px, pw)) = self.tab_pill_target {
                any_moved |= self.tab_pill.step(px, px + pw, dt, 0.25);
            }
        }
        let section_slot = self.settings_section.slot();
        any_moved |= self.settings_section_pill.step(
            section_slot,
            section_slot + 1.0,
            dt,
            SETTINGS_SELECTION_EPSILON,
        );
        for choice in SettingsChoice::ALL {
            let target = choice.target(&self.config, self.feedback_kind);
            let visible = self.settings_choice_visible(choice);
            let pill = &mut self.settings_choice_pills[choice as usize];
            if visible && pill.is_moving(target, target + 1.0, SETTINGS_SELECTION_EPSILON) {
                any_moved |= pill.step(target, target + 1.0, dt, SETTINGS_SELECTION_EPSILON);
            } else {
                pill.set(target, target + 1.0);
            }
        }
        let monitor_slot = self.preferred_monitor_slot();
        if self.settings_open
            && self.settings_section == SettingsSection::Behavior
            && self.monitor_pill.is_moving(
                monitor_slot,
                monitor_slot + 1.0,
                SETTINGS_SELECTION_EPSILON,
            )
        {
            any_moved |= self.monitor_pill.step(
                monitor_slot,
                monitor_slot + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
        } else {
            self.monitor_pill.set(monitor_slot, monitor_slot + 1.0);
        }
        let k_toggle = 1.0 - (-16.0 * dt).exp();
        for (&k, v) in self.toggle_anim.iter_mut() {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            let diff = target - *v;
            if diff.abs() <= 0.004 {
                *v = target;
            } else {
                *v += diff * k_toggle;
                any_moved = true;
            }
        }
        for (&k, pill) in self.toggle_knob_anim.iter_mut() {
            let target = if *self.toggle_targets.get(&k).unwrap_or(&false) {
                1.0
            } else {
                0.0
            };
            if pill.is_moving(target, target, 0.002) {
                any_moved |= pill.step(target, target, dt, 0.002);
            } else {
                pill.set(target, target);
            }
        }
        let target_frost = self.config.glass_frost.clamp(0.0, 1.0);
        let frost_diff = target_frost - self.frost_anim;
        if frost_diff.abs() <= 0.002 {
            self.frost_anim = target_frost;
        } else {
            self.frost_anim += frost_diff * (1.0 - (-18.0 * dt).exp());
            any_moved = true;
        }
        let vol_dragging = self.active_drag == Some(ActiveDrag::Volume);
        let bri_dragging = self.active_drag == Some(ActiveDrag::Brightness);
        let mic_dragging = self.active_drag == Some(ActiveDrag::MicVolume);
        let oled_t = self.appearance_oled_anim;
        let vol_target = if self.live.audio.muted {
            0.0
        } else {
            self.live.audio.volume.clamp(0.0, 1.0)
        };
        let bri_target = self
            .live
            .controls
            .brightness
            .map(|b| b as f32 / 100.0)
            .unwrap_or(0.0);
        let mic_target = if !self.live.audio.mic_available || self.live.audio.mic_muted {
            0.0
        } else {
            self.live.audio.mic_volume.clamp(0.0, 1.0)
        };
        any_moved |= self.volume_fluid.step(vol_target, dt, vol_dragging, oled_t);
        any_moved |= self.brightness_fluid.step(bri_target, dt, bri_dragging, oled_t);
        any_moved |= self.mic_volume_fluid.step(mic_target, dt, mic_dragging, oled_t);
        self.volume_anim = self.volume_fluid.level.value.clamp(0.0, 1.0);
        self.brightness_anim = self.brightness_fluid.level.value.clamp(0.0, 1.0);
        self.mic_volume_anim = self.mic_volume_fluid.level.value.clamp(0.0, 1.0);
        // Smooth damped spring for music progress bar click-to-seek (1:1 when actively dragging).
        let dur = self.live.media.duration_secs;
        if dur <= 0.5 {
            self.media_seek_anim_init = false;
        } else {
            let seek_target = (self.current_playback_pos() / dur).clamp(0.0, 1.0) as f32;
            if !self.media_seek_anim_init {
                self.media_seek_anim.set(seek_target);
                self.media_seek_anim_init = true;
            } else if self.active_drag == Some(ActiveDrag::MediaSeek)
                && self.media_seek_has_dragged
            {
                self.media_seek_anim.set(seek_target);
            } else if (seek_target - self.media_seek_anim.value).abs() <= 0.015
                && self.media_seek_anim.velocity.abs() <= 0.05
            {
                // Track normal playback 1:1 without unnecessary spring lag.
                self.media_seek_anim.set(seek_target);
            } else {
                any_moved |= self
                    .media_seek_anim
                    .step(seek_target, dt, 280.0, 30.0, 0.0008);
            }
        }
        let sort_target = if self.stats_sort == StatsSort::Cpu {
            0.0
        } else {
            1.0
        };
        let clip_visible =
            self.expanded && !self.settings_open && self.active_tab == TabId::Clipboard;
        let clip_target = ClipboardFilter::ALL
            .iter()
            .position(|&f| f == self.clip_filter)
            .unwrap_or(0) as f32;
        if clip_visible {
            any_moved |= self.clip_filter_pill.step(
                clip_target,
                clip_target + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
        } else {
            self.clip_filter_pill.set(clip_target, clip_target + 1.0);
        }
        let details_target = if self.agent_timeline { 1.0 } else { 0.0 };
        let today_live_target = if self.today_activity_view { 1.0 } else { 0.0 };
        let details_open_target = if self.selected_agent_activity.is_some() { 1.0 } else { 0.0 };
        if self.expanded && !self.settings_open && self.active_tab == TabId::Today {
            any_moved |= self.today_live_subview_spring.step(today_live_target, dt, 260.0, 28.0, 0.004);
            any_moved |= self.agent_details_spring.step(details_open_target, dt, 270.0, 28.0, 0.004);
            any_moved |= self.agent_page_slide.step(0.0, dt, 260.0, 27.0, 0.005);
            let tip_target = if self.agent_limit_tip_active { 1.0 } else { 0.0 };
            any_moved |= self.agent_limit_tip_spring.step(tip_target, dt, 320.0, 24.0, 0.005);
            if !self.agent_limit_tip_active && self.agent_limit_tip_spring.value <= 0.01 {
                self.agent_limit_tip_cache = None;
            }
            for s in self.live_card_enter_spring.values_mut() {
                any_moved |= s.step(1.0, dt, 250.0, 25.0, 0.005);
            }
            for (id, &tgt) in self.live_card_y_targets.iter() {
                let s = self.live_card_y_spring.entry(id.clone()).or_insert_with(|| Spring::new(tgt));
                any_moved |= s.step(tgt, dt, 260.0, 27.0, 0.25);
            }
            let k_recent = 1.0 - (-9.5 * dt).exp();
            for v in self.live_recent_alpha.values_mut() {
                if *v < 0.995 {
                    *v += (1.0 - *v) * k_recent;
                    if *v >= 0.995 { *v = 1.0; } else { any_moved = true; }
                }
            }
            let k_gauge_agent = 1.0 - (-10.0 * dt).exp();
            for (k, &tgt) in self.agent_gauge_targets.iter() {
                let entry = self.agent_gauge_anim.entry(*k).or_insert(tgt);
                let diff = tgt - *entry;
                if diff.abs() <= 0.12 {
                    *entry = tgt;
                } else {
                    *entry += diff * k_gauge_agent;
                    any_moved = true;
                }
            }
        } else {
            self.today_live_subview_spring.set(today_live_target);
            self.agent_details_spring.set(details_open_target);
            self.agent_page_slide.set(0.0);
            self.agent_limit_tip_spring.set(0.0);
            self.agent_limit_tip_active = false;
            self.agent_limit_tip_cache = None;
            for (id, &tgt) in self.live_card_y_targets.iter() {
                self.live_card_y_spring.entry(id.clone()).or_insert_with(|| Spring::new(tgt)).set(tgt);
            }
        }
        if self.expanded
            && self.settings_open
            && self.settings_section == SettingsSection::Integrations
        {
            any_moved |= self.integration_detail_spring.step(1.0, dt, 280.0, 27.0, 0.004);
            any_moved |= self.integration_blob_spring.step(1.0, dt, 340.0, 20.0, 0.004);
        } else {
            self.integration_detail_spring.set(1.0);
            self.integration_blob_spring.set(1.0);
        }
        if self.expanded
            && !self.settings_open
            && self.active_tab == TabId::Today
            && self.today_activity_view
            && self.selected_agent_activity.is_some()
        {
            any_moved |= self.agent_details_pill.step(
                details_target,
                details_target + 1.0,
                dt,
                SETTINGS_SELECTION_EPSILON,
            );
            any_moved |= self.agent_timeline_spring.step(details_target, dt, 260.0, 28.0, 0.004);
            any_moved |= self.agent_timeline_page_slide.step(0.0, dt, 260.0, 27.0, 0.005);
        } else {
            self.agent_details_pill.set(details_target, details_target + 1.0);
            self.agent_timeline_spring.set(details_target);
            self.agent_timeline_page_slide.set(0.0);
        }
        if self.expanded && !self.settings_open && self.active_tab == TabId::Stats {
            any_moved |= self
                .stats_sort_pill
                .step(sort_target, sort_target + 1.0, dt, SETTINGS_SELECTION_EPSILON);
            let k_gauge = 1.0 - (-8.0 * dt).exp();
            for (anim, target) in [
                (&mut self.cpu_anim, self.live.stats.cpu_pct.clamp(0.0, 100.0)),
                (
                    &mut self.gpu_anim,
                    self.live.stats.gpu_pct.unwrap_or(0.0).clamp(0.0, 100.0),
                ),
                (&mut self.ram_anim, self.live.stats.ram_pct.clamp(0.0, 100.0)),
            ] {
                let diff = target - *anim;
                if diff.abs() <= 0.15 {
                    *anim = target;
                } else {
                    *anim += diff * k_gauge;
                    any_moved = true;
                }
            }
        } else {
            self.stats_sort_pill.set(sort_target, sort_target + 1.0);
        }

        if !self.spring_tab.is_moving(1.0, 0.004) {
            self.previous_view = None;
        }

        self.anim_w = self.spring_w.value.max(24.0);
        self.anim_h = self.spring_h.value.max(8.0);
        self.hide_progress = self.spring_hide.value.clamp(0.0, 1.0);
        let was_open = self.expand_progress > 0.0;
        self.expand_progress = self.spring_expand.value.clamp(0.0, 1.0);
        if was_open && !self.expanded && self.expand_progress == 0.0 {
            self.finish_collapse();
        }

        // Smooth momentum scrolling
        let k_scroll = 1.0 - (-22.0 * dt).exp();
        any_moved |= self.picker_scroll.step(k_scroll);
        any_moved |= self.audio_out_scroll.step(k_scroll);
        any_moved |= self.audio_in_scroll.step(k_scroll);

        // Animate Audio & Devices sliding active highlights and per-device tint/checkmarks.
        if self.controls_view == ControlsSubView::AudioPicker || self.audio_picker_is_animating() {
            if let Some(out_idx) = self.live.audio.outputs.iter().position(|d| d.is_default) {
                let ts = out_idx as f32;
                let te = ts + 1.0;
                if !self.audio_out_pill_init {
                    self.audio_out_pill.set(ts, te);
                    self.audio_out_pill_init = true;
                } else {
                    any_moved |= self.audio_out_pill.step(ts, te, dt, 0.002);
                }
            }
            if let Some(in_idx) = self.live.audio.inputs.iter().position(|d| d.is_default) {
                let ts = in_idx as f32;
                let te = ts + 1.0;
                if !self.audio_in_pill_init {
                    self.audio_in_pill.set(ts, te);
                    self.audio_in_pill_init = true;
                } else {
                    any_moved |= self.audio_in_pill.step(ts, te, dt, 0.002);
                }
            }
            let k_dev = 1.0 - (-18.0 * dt).exp();
            for dev in self
                .live
                .audio
                .outputs
                .iter()
                .chain(self.live.audio.inputs.iter())
            {
                let target = if dev.is_default { 1.0 } else { 0.0 };
                let entry = self
                    .audio_device_active_t
                    .entry(dev.id.clone())
                    .or_insert(target);
                if (*entry - target).abs() > 0.002 {
                    *entry += (target - *entry) * k_dev;
                    if (*entry - target).abs() <= 0.002 {
                        *entry = target;
                    }
                    any_moved = true;
                }
            }
            if self.audio_device_active_t.len()
                > self.live.audio.outputs.len() + self.live.audio.inputs.len()
            {
                self.audio_device_active_t.retain(|id, _| {
                    self.live.audio.outputs.iter().any(|d| &d.id == id)
                        || self.live.audio.inputs.iter().any(|d| &d.id == id)
                });
            }
        }
        any_moved |= self.clip_scroll.step(k_scroll);
        any_moved |= self.feedback_scroll.step(k_scroll);
        any_moved |= self.behavior_scroll.step(k_scroll);
        any_moved |= self.todo_scroll.step(k_scroll);
        any_moved |= self.apps_scroll.step(k_scroll);
        any_moved |= self.shelf_scroll.step(k_scroll);

        // Smooth damped spring for the 3D wallpaper wheel (in slot units)
        if let Some(snap_at) = self.wp_snap_at {
            if Instant::now() >= snap_at {
                self.wp_snap_at = None;
                self.snap_wallpaper_target();
                any_moved = true;
            }
        }
        let wp_disp = self.wp_scroll_anim - self.wp_scroll_target;
        if wp_disp.abs() > 0.001 || self.wp_scroll_vel.abs() > 0.002 {
            // Substep for rock-solid stability across varying frame intervals
            let stiffness = 175.0_f32;
            let damping = 26.5_f32;
            let sub_steps = 2;
            let sdt = dt / sub_steps as f32;
            for _ in 0..sub_steps {
                let d = self.wp_scroll_anim - self.wp_scroll_target;
                let accel = -stiffness * d - damping * self.wp_scroll_vel;
                self.wp_scroll_vel += accel * sdt;
                self.wp_scroll_anim += self.wp_scroll_vel * sdt;
            }
            if (self.wp_scroll_anim - self.wp_scroll_target).abs() <= 0.001
                && self.wp_scroll_vel.abs() <= 0.004
            {
                self.wp_scroll_anim = self.wp_scroll_target;
                self.wp_scroll_vel = 0.0;
                self.normalize_wallpaper_scroll();
            }
            any_moved = true;
        }

        // Dynamic behind-card glow: fades out fast when moving, blooms in slowly when settled.
        if self.expanded && !self.settings_open && self.active_tab == TabId::Wallpaper {
            let glow_target = self.wp_glow_target();
            let glow_diff = glow_target - self.wp_glow_t;
            if glow_diff.abs() > 0.004 {
                let rate = if glow_target > self.wp_glow_t { 2.8 } else { 16.0 };
                let k_glow = 1.0 - (-rate * dt).exp();
                self.wp_glow_t += glow_diff * k_glow;
                if (glow_target - self.wp_glow_t).abs() <= 0.004 {
                    self.wp_glow_t = glow_target;
                }
                any_moved = true;
            }

            // Smooth fade-in / fade-out for the Add Wallpaper dropzone page.
            let add_target = if self.wp_add_mode { 1.0 } else { 0.0 };
            let add_diff = add_target - self.wp_add_anim;
            if add_diff.abs() > 0.004 {
                let rate = if add_target > self.wp_add_anim { 12.0 } else { 14.0 };
                self.wp_add_anim += add_diff * (1.0 - (-rate * dt).exp());
                if (add_target - self.wp_add_anim).abs() <= 0.004 {
                    self.wp_add_anim = add_target;
                }
                any_moved = true;
            }

            // Staggered center-out checkmark reveal timeline for Select-to-delete mode.
            let del_target = if self.wp_delete_mode { 1.0 } else { 0.0 };
            if (self.wp_del_mode_anim - del_target).abs() > 0.004 {
                let step = if del_target > self.wp_del_mode_anim {
                    dt / 0.42
                } else {
                    -(dt / 0.16)
                };
                self.wp_del_mode_anim = (self.wp_del_mode_anim + step).clamp(0.0, 1.0);
                any_moved = true;
            }

            // Clockwise border trace animation for cards selected to delete.
            if self.wp_delete_mode {
                for &id in &self.wp_selected_for_delete {
                    self.wp_del_border_anim.entry(id).or_insert(0.0);
                }
            }
            let mut border_done = Vec::new();
            for (&id, val) in self.wp_del_border_anim.iter_mut() {
                let target = if self.wp_delete_mode && self.wp_selected_for_delete.contains(&id) {
                    1.0
                } else {
                    0.0
                };
                if (*val - target).abs() > 0.004 {
                    let step = if target > *val {
                        dt / 0.44
                    } else {
                        -(dt / 0.22)
                    };
                    *val = (*val + step).clamp(0.0, 1.0);
                    any_moved = true;
                }
                if target == 0.0 && *val <= 0.004 {
                    border_done.push(id);
                }
            }
            for id in border_done {
                self.wp_del_border_anim.remove(&id);
            }
        } else {
            if self.wp_glow_t > 0.0 {
                self.wp_glow_t = 0.0;
            }
            self.wp_add_anim = if self.wp_add_mode { 1.0 } else { 0.0 };
            self.wp_del_mode_anim = if self.wp_delete_mode { 1.0 } else { 0.0 };
            self.wp_del_border_anim.clear();
        }

        // Smooth per-control hover glow
        let active_hover_key = self.hover_action.map(action_key);
        if let Some(hk) = active_hover_key {
            self.hover_anim.entry(hk).or_insert(0.0);
        }
        let mut to_remove = Vec::new();
        for (&k, v) in self.hover_anim.iter_mut() {
            let target = if active_hover_key == Some(k) { 1.0 } else { 0.0 };
            let rate = if target > *v { 18.0 } else { 11.0 };
            let prev = *v;
            *v += (target - *v) * (1.0 - (-rate * dt).exp());
            if (*v - target).abs() <= 0.005 {
                *v = target;
            }
            if (*v - prev).abs() > 0.001 {
                any_moved = true;
            }
            if *v <= 0.005 && target == 0.0 {
                to_remove.push(k);
            }
        }
        for k in to_remove {
            self.hover_anim.remove(&k);
        }

        // Tactile click press decay
        if let Some((k, mut p)) = self.press_anim {
            p -= dt * 7.5;
            if p <= 0.0 {
                self.press_anim = None;
            } else {
                self.press_anim = Some((k, p));
            }
            any_moved = true;
        }

        if let Some((_, t)) = self.clip_copied_flash {
            if t.elapsed().as_secs_f32() > 1.25 {
                self.clip_copied_flash = None;
                self.dirty = true;
            } else {
                any_moved = true;
            }
        }
        if let Some(t) = self.focus_finished_flash {
            if t.elapsed().as_secs_f32() > 4.0 {
                self.focus_finished_flash = None;
                self.dirty = true;
            } else {
                any_moved = true;
            }
        }

        let _ = self.step_focus_timer();

        // Match the views that consume the spectrum, including a closing pill.
        let media_visible = (self.expand_progress < 1.0 && (target_media > 0.0 || self.spring_media.value > 0.01))
            || (self.expand_progress > 0.0
                && !self.settings_open
                && matches!(self.active_tab, TabId::Controls | TabId::Lyrics));
        if self.live.media.playing && media_visible {
            self.wave_phase = (self.wave_phase + dt * 5.6) % std::f32::consts::TAU;
            let spec = self.spectrum.snapshot();
            if spec.active {
                let k_kick_up = 1.0 - (-48.0 * dt).exp();
                let k_kick_dn = 1.0 - (-14.0 * dt).exp();
                let k_k = if spec.kick > self.beat_kick {
                    k_kick_up
                } else {
                    k_kick_dn
                };
                self.beat_kick += (spec.kick - self.beat_kick) * k_k;

                let k_up = 1.0 - (-42.0 * dt).exp();
                let k_dn = 1.0 - (-15.0 * dt).exp();
                for i in 0..5 {
                    let punch = if i <= 1 {
                        spec.kick * 0.24
                    } else {
                        spec.kick * 0.06
                    };
                    let target = (0.10 + spec.bands[i] * 0.85 + punch).clamp(0.10, 1.0);
                    let k = if target > self.wave_bars[i] { k_up } else { k_dn };
                    self.wave_bars[i] += (target - self.wave_bars[i]) * k;
                }
            } else {
                let peak = self.live.audio.peak;
                self.beat_kick += (0.0 - self.beat_kick) * (1.0 - (-12.0 * dt).exp());
                let k_bar = 1.0 - (-18.0 * dt).exp();
                for i in 0..5 {
                    let offset = i as f32 * 1.15;
                    let center_bias = 1.0 - ((i as f32 - 2.0).abs() * 0.18);
                    let wave = (self.wave_phase + offset).sin() * 0.5 + 0.5;
                    let sub = (self.wave_phase * 2.0 - offset * 0.8).cos() * 0.5 + 0.5;
                    let target = (0.20
                        + (wave * 0.48 + sub * 0.30) * (0.42 + peak * 0.75) * center_bias)
                        .clamp(0.14, 1.0);
                    self.wave_bars[i] += (target - self.wave_bars[i]) * k_bar;
                }
            }
            let bass = (self.wave_bars[0] * 0.55 + self.wave_bars[1] * 0.45).clamp(0.0, 1.0);
            let pulse_target = (bass * 0.48 + self.beat_kick * 0.52).clamp(0.0, 1.0);
            let k_lp = if pulse_target > self.liquid_pulse {
                1.0 - (-14.0 * dt).exp()
            } else {
                1.0 - (-4.8 * dt).exp()
            };
            self.liquid_pulse += (pulse_target - self.liquid_pulse) * k_lp;
            // Calm drift with no bass (0.24 rad/s), surging smoothly on beats/drops (up to 1.04 rad/s).
            let drift_speed = 0.24 + self.liquid_pulse.clamp(0.0, 1.0) * 0.80;
            self.liquid_phase = (self.liquid_phase + dt * drift_speed) % std::f32::consts::TAU;
            any_moved = true;
        } else {
            self.beat_kick += (0.0 - self.beat_kick) * (1.0 - (-12.0 * dt).exp());
            self.liquid_pulse += (0.0 - self.liquid_pulse) * (1.0 - (-3.5 * dt).exp());
            let k_bar = 1.0 - (-12.0 * dt).exp();
            for b in &mut self.wave_bars {
                let prev = *b;
                *b += (0.16 - *b) * k_bar;
                if (*b - prev).abs() > 0.002 {
                    any_moved = true;
                }
            }
        }

        if self.shelf_drag_hover
            || self.focus_finished_flash.is_some()
            || self.is_picker_scanning_visible()
            || (self.focus_running && self.expanded && !self.settings_open && self.active_tab == TabId::Today)
        {
            self.pulse_phase = (self.pulse_phase + dt * 4.5) % std::f32::consts::TAU;
            any_moved = true;
        }

        // Smooth accent color transition between selected accent & playing thumbnail average color
        let target_acc = self.target_accent_rgb();
        let target_arr = [target_acc.r as f32, target_acc.g as f32, target_acc.b as f32];
        let k_acc = 1.0 - (-8.0 * dt).exp();
        for i in 0..3 {
            let diff = target_arr[i] - self.accent_rgb[i];
            if diff.abs() > 0.35 {
                self.accent_rgb[i] += diff * k_acc;
                any_moved = true;
            } else {
                self.accent_rgb[i] = target_arr[i];
            }
        }

        any_moved || self.dirty
    }
}
