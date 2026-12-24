use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, FocusPhase, HitAction, HitRegion, RectF};
use crate::theme::{rgba, ThemeTokens};
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;

pub const WHEEL_ROW_HEIGHT: f32 = 28.0;

fn push_hit(state: &mut AppState, interactive: bool, rect: RectF, action: HitAction) {
    if interactive {
        state.hit_regions.push(HitRegion { rect, action });
    }
}

fn color_alpha(c: D2D1_COLOR_F, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: alpha.clamp(0.0, 1.0),
        ..c
    }
}

pub(super) fn amber_color(alpha: f32) -> D2D1_COLOR_F {
    // Softer, less glaring amber for break mode across both appearances.
    rgba(235, 178, 56, alpha)
}

fn emerald_color(alpha: f32) -> D2D1_COLOR_F {
    rgba(52, 211, 153, alpha)
}

pub(super) fn countdown_text(secs: u32) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

fn format_compact_dur(secs: u32) -> String {
    if secs >= 3600 && secs % 60 == 0 {
        let total_m = secs / 60;
        let h = total_m / 60;
        let m = total_m % 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    } else if secs >= 3600 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h}:{m:02}:{s:02}")
    } else if secs % 60 == 0 {
        format!("{}m", (secs / 60).max(1))
    } else {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}:{s:02}")
    }
}

/// Renders the dedicated Focus Timer subpage with scroll wheel, break controls,
/// segmented progress bar with glowing break dots, and live transport controls.
pub fn draw_focus_subview(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    let on_break = state.focus_is_on_break();
    let active_session = state.focus_has_started || state.focus_running;
    let finished_recent = state
        .focus_finished_flash
        .map(|t| t.elapsed().as_secs_f32() < 4.5)
        .unwrap_or(false)
        && !active_session;
    let accent_live = if on_break {
        amber_color(1.0)
    } else if finished_recent {
        emerald_color(1.0)
    } else {
        tokens.accent
    };

    // --- 1. Header bar ---
    let back_rect = RectF::new(content.x, content.y, 74.0, 28.0);
    let back_hover = if interactive {
        state.hover_t(HitAction::CloseFocusSubView)
    } else {
        0.0
    };
    push_hit(state, interactive, back_rect, HitAction::CloseFocusSubView);
    renderer.draw_glass_card(
        back_rect,
        9.0,
        lerp_color(tokens.card_top, tokens.card_hover_top, back_hover),
        lerp_color(tokens.card_bottom, tokens.card_hover_bottom, back_hover),
        lerp_color(tokens.card_rim_top, tokens.accent_stroke, back_hover * 0.28),
        tokens.card_rim_bottom,
    )?;
    icons::draw_chevron_h(
        renderer,
        back_rect.x + 15.0,
        back_rect.y + back_rect.h * 0.5,
        false,
        3.8,
        tokens.text_primary,
    )?;
    renderer.draw_text(
        "Back",
        &renderer.font_small,
        RectF::new(back_rect.x + 24.0, back_rect.y, 44.0, back_rect.h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    renderer.draw_text(
        "Focus Timer",
        &renderer.font_title,
        RectF::new(content.x + 86.0, content.y, 128.0, 28.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    // Status pill right next to the title
    let (badge_text, badge_color) = if finished_recent {
        ("Complete".to_string(), emerald_color(1.0))
    } else if on_break {
        let (idx, total) = state.focus_current_part_info();
        (format!("Break {idx}/{total}"), amber_color(1.0))
    } else if active_session {
        let (part, total) = state.focus_current_part_info();
        if total > 1 {
            (format!("Part {part}/{total}"), tokens.accent)
        } else {
            (
                if state.focus_running {
                    "Focusing".to_string()
                } else {
                    "Paused".to_string()
                },
                tokens.accent,
            )
        }
    } else {
        ("Ready".to_string(), tokens.text_muted)
    };
    state.set_focus_badge_label(&badge_text);
    let badge_t = state.spring_focus_badge.value.clamp(0.0, 1.0);
    let glass = (1.0 - tokens.oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let badge_w = (renderer.measure_text_width(&badge_text, &renderer.font_micro) + 20.0).max(56.0);
    let badge_rect = RectF::new(content.x + 208.0, content.y + 4.0, badge_w, 20.0);
    let badge_rim = if glass > 0.02 {
        Some(color_alpha(
            badge_color,
            (if active_session || finished_recent { 0.36 } else { 0.16 }) * glass,
        ))
    } else {
        None
    };
    renderer.draw_rounded_card(
        badge_rect,
        10.0,
        color_alpha(badge_color, if active_session || finished_recent { 0.14 } else { 0.08 }),
        badge_rim,
    )?;
    let badge_text_col = if active_session || finished_recent {
        badge_color
    } else {
        tokens.text_secondary
    };
    if let Some(prev) = state.focus_badge_prev.clone() {
        let mut p_col = badge_text_col;
        p_col.a *= (1.0 - badge_t).clamp(0.0, 1.0);
        renderer.draw_text(
            &prev,
            &renderer.font_micro,
            RectF::new(badge_rect.x, badge_rect.y - badge_t * 4.0, badge_rect.w, badge_rect.h),
            p_col,
            TextAlign::Center,
        )?;
    }
    let mut b_col = badge_text_col;
    b_col.a *= badge_t;
    renderer.draw_text(
        &state.focus_badge_cur,
        &renderer.font_micro,
        RectF::new(
            badge_rect.x,
            badge_rect.y + (1.0 - badge_t) * 4.0,
            badge_rect.w,
            badge_rect.h,
        ),
        b_col,
        TextAlign::Center,
    )?;

    // Sound toggle button on top-right with smooth on/off & press animations
    let snd_rect = RectF::new(content.x + content.w - 30.0, content.y, 30.0, 28.0);
    let snd_hover = if interactive {
        state.hover_t(HitAction::ToggleTimerSound)
    } else {
        0.0
    };
    let snd_press = if interactive {
        state.press_t(HitAction::ToggleTimerSound)
    } else {
        0.0
    };
    let snd_t = state.focus_sound_anim.clamp(0.0, 1.0);
    let sp_s = snd_press * 1.1;
    let snd_draw = RectF::new(
        snd_rect.x + sp_s,
        snd_rect.y + sp_s,
        snd_rect.w - sp_s * 2.0,
        snd_rect.h - sp_s * 2.0,
    );
    push_hit(state, interactive, snd_rect, HitAction::ToggleTimerSound);
    let snd_top = lerp_color(
        lerp_color(tokens.card_top, tokens.accent_soft_top, snd_t),
        tokens.card_hover_top,
        snd_hover * 0.55,
    );
    let snd_bot = lerp_color(
        lerp_color(tokens.card_bottom, tokens.accent_soft_bottom, snd_t),
        tokens.card_hover_bottom,
        snd_hover * 0.55,
    );
    let snd_rim_top = lerp_color(tokens.card_rim_top, tokens.accent_stroke, snd_t * glass);
    renderer.draw_glass_card(
        snd_draw,
        9.0,
        snd_top,
        snd_bot,
        snd_rim_top,
        tokens.card_rim_bottom,
    )?;
    if snd_t > 0.02 && glass > 0.02 {
        renderer.draw_radial_glow(
            snd_draw.x + snd_draw.w * 0.5,
            snd_draw.y + snd_draw.h * 0.5,
            18.0,
            16.0,
            color_alpha(tokens.accent, 0.14 * snd_t * glass),
            color_alpha(tokens.accent, 0.0),
        )?;
    }
    icons::draw_speaker(
        renderer,
        snd_draw.x + snd_draw.w * 0.5 - 1.5,
        snd_draw.y + snd_draw.h * 0.5,
        !state.config.timer_sound_enabled,
        lerp_color(tokens.text_muted, tokens.accent, snd_t),
    )?;

    // --- 2. Main Split Stage ---
    let stage_y = content.y + 38.0;
    let stage_h = 134.0;
    let left_w = 266.0;
    let gap = 12.0;
    let right_x = content.x + left_w + gap;
    let right_w = content.w - left_w - gap;

    let hero_card = RectF::new(content.x, stage_y, left_w, stage_h);
    let hero_rim_top = if (active_session || finished_recent) && glass > 0.01 {
        lerp_color(
            tokens.card_rim_top,
            color_alpha(accent_live, if on_break { 0.34 } else { 0.40 }),
            glass * (0.35 + 0.65 * state.focus_glow_anim.clamp(0.0, 1.0)),
        )
    } else {
        tokens.card_rim_top
    };
    renderer.draw_glass_card(
        hero_card,
        14.0,
        tokens.card_top,
        tokens.card_bottom,
        hero_rim_top,
        tokens.card_rim_bottom,
    )?;

    // Smooth ambient glow inside hero card (rounded-clipped in Glass, bounded cleanly in OLED)
    let pulse = 0.5 + 0.5 * state.focus_banner_phase.sin();
    let glow_anim = state.focus_glow_anim.clamp(0.0, 1.0);
    let base_glow = if on_break {
        (0.065 + 0.035 * pulse) * glow_anim
    } else if finished_recent {
        0.11 * glow_anim
    } else {
        0.045 + 0.065 * glow_anim
    };
    let glow_alpha = base_glow * (0.65 + 0.35 * glass);
    if glow_alpha > 0.004 {
        if glass > 0.02 {
            renderer.draw_rounded_radial_glow(
                hero_card,
                14.0,
                hero_card.x + hero_card.w * 0.5,
                hero_card.y + hero_card.h * 0.46,
                122.0,
                64.0,
                color_alpha(accent_live, glow_alpha),
                color_alpha(accent_live, 0.0),
            )?;
        } else {
            renderer.draw_radial_glow(
                hero_card.x + hero_card.w * 0.5,
                hero_card.y + hero_card.h * 0.46,
                (hero_card.w * 0.44).min(108.0),
                (hero_card.h * 0.44).min(56.0),
                color_alpha(accent_live, glow_alpha),
                color_alpha(accent_live, 0.0),
            )?;
        }
    }

    let active_t = state.focus_active_anim.clamp(0.0, 1.0);
    let wheels_a = (1.0 - active_t).clamp(0.0, 1.0);
    let clock_a = active_t;
    let wheels_interactive = interactive && wheels_a > 0.55;
    if !wheels_interactive {
        state.focus_wheel_rect = None;
        state.focus_hour_wheel_rect = None;
    }

    if clock_a > 0.01 {
        let ease = clock_a * clock_a * (3.0 - 2.0 * clock_a);
        let clock_tokens = tokens.with_alpha(ease);
        let rem_secs = state.focus_phase_remaining_secs.ceil().max(0.0) as u32;
        let time_str = countdown_text(rem_secs);
        let t_cx = hero_card.x + hero_card.w * 0.5;
        let t_cy = hero_card.y + 48.0 + (1.0 - ease) * 8.0;
        let base_scale = if rem_secs >= 3600 { 1.24 } else { 1.48 };
        let scale = base_scale * (0.92 + 0.08 * ease);
        renderer.fade(hero_card, ease, || -> Result<()> {
            let xf = renderer.push_scale_at(scale, t_cx, t_cy);
            let _ = renderer.draw_text(
                &time_str,
                &renderer.font_big,
                RectF::new(hero_card.x, t_cy - 24.0, hero_card.w, 48.0),
                clock_tokens.text_primary,
                TextAlign::Center,
            );
            renderer.restore_transform(xf);
            let sub_text = if on_break {
                "Step back, stretch & breathe".to_string()
            } else {
                let (part, total) = state.focus_current_part_info();
                let block_str = format_compact_dur(state.focus_phase_duration_secs);
                if total > 1 {
                    format!("Focus part {part} of {total}  ·  {block_str} block")
                } else {
                    format!("{block_str} continuous focus")
                }
            };
            renderer.draw_text(
                &sub_text,
                &renderer.font_small,
                RectF::new(
                    hero_card.x + 12.0,
                    hero_card.y + 82.0 + (1.0 - ease) * 6.0,
                    hero_card.w - 24.0,
                    22.0,
                ),
                if on_break {
                    amber_color(0.95 * ease)
                } else {
                    clock_tokens.text_secondary
                },
                TextAlign::Center,
            )?;

            // Subtle total session remaining readout
            let rem_total = state.focus_remaining_secs.ceil().max(0.0) as u32;
            let total_hint = if on_break {
                format!("{} focus left after break", format_compact_dur(rem_total))
            } else if state.focus_break_count > 0 {
                format!("{} focus remaining", format_compact_dur(rem_total))
            } else {
                String::new()
            };
            if !total_hint.is_empty() {
                renderer.draw_text(
                    &total_hint,
                    &renderer.font_micro,
                    RectF::new(
                        hero_card.x + 12.0,
                        hero_card.y + 104.0 + (1.0 - ease) * 5.0,
                        hero_card.w - 24.0,
                        18.0,
                    ),
                    clock_tokens.text_muted,
                    TextAlign::Center,
                )?;
            }
            Ok(())
        })?;
    }

    if wheels_a > 0.01 {
        let ease = wheels_a * wheels_a * (3.0 - 2.0 * wheels_a);
        let wheel_tokens = tokens.with_alpha(ease);
        let w_cx = hero_card.x + hero_card.w * 0.5;
        let w_cy = hero_card.y + hero_card.h * 0.5;
        let w_scale = 0.94 + 0.06 * ease;
        let w_shift = (1.0 - ease) * -6.0;
        renderer.fade(hero_card, ease, || -> Result<()> {
            let xf = renderer.push_scale_at(w_scale, w_cx, w_cy + w_shift);
            let wheel_res = (|| -> Result<()> {
                // Dual tactile vertical scroll wheels: Hours (0..=6) : Minutes (0..=59) + quick presets
                let wheels_outer = RectF::new(
                    hero_card.x + 12.0,
                    hero_card.y + 7.0 + w_shift,
                    hero_card.w - 24.0,
                    92.0,
                );
                let band_h = 30.0;
                let band_cy = wheels_outer.y + wheels_outer.h * 0.5;
                let band = RectF::new(
                    wheels_outer.x + 4.0,
                    band_cy - band_h * 0.5,
                    wheels_outer.w - 8.0,
                    band_h,
                );
                renderer.draw_sunken_field(band, 9.0, &wheel_tokens)?;
                renderer.draw_rounded_card(
                    band,
                    9.0,
                    color_alpha(wheel_tokens.accent, 0.08 * ease),
                    Some(color_alpha(wheel_tokens.accent_stroke, 0.42 * ease)),
                )?;

                let half_w = (wheels_outer.w - 14.0) * 0.5;
                let hour_rect = RectF::new(wheels_outer.x, wheels_outer.y, half_w, wheels_outer.h);
                let min_rect = RectF::new(
                    wheels_outer.x + half_w + 14.0,
                    wheels_outer.y,
                    half_w,
                    wheels_outer.h,
                );
                if wheels_interactive {
                    state.focus_hour_wheel_rect = Some(hour_rect);
                    state.focus_wheel_rect = Some(min_rect);
                }

                draw_single_wheel(
                    renderer,
                    state,
                    &wheel_tokens,
                    hour_rect,
                    state.focus_hour_wheel_pos,
                    0,
                    6,
                    "hr",
                    false,
                    HitAction::FocusHourWheelDrag,
                    HitAction::FocusHourWheelStep(-1),
                    HitAction::FocusHourWheelStep(1),
                    wheels_interactive,
                )?;
                // Subtle colon divider between Hours and Minutes
                renderer.draw_text(
                    ":",
                    &renderer.font_title,
                    RectF::new(wheels_outer.x + half_w, band_cy - 14.0, 14.0, 26.0),
                    color_alpha(wheel_tokens.text_secondary, 0.65 * ease),
                    TextAlign::Center,
                )?;
                draw_single_wheel(
                    renderer,
                    state,
                    &wheel_tokens,
                    min_rect,
                    state.focus_wheel_pos,
                    0,
                    59,
                    "min",
                    true,
                    HitAction::FocusWheelDrag,
                    HitAction::FocusWheelStep(-1),
                    HitAction::FocusWheelStep(1),
                    wheels_interactive,
                )?;

                // Preset dock along the bottom of the hero card with stretchy sliding pill
                let presets = [(15u32, "15m"), (25, "25m"), (45, "45m"), (60, "1h"), (90, "1.5h")];
                let chip_w = 43.0;
                let chip_gap = 3.0;
                let dock_pad = 2.0;
                let dock_w = presets.len() as f32 * chip_w
                    + (presets.len() - 1) as f32 * chip_gap
                    + dock_pad * 2.0;
                let dock_rect = RectF::new(
                    hero_card.x + (hero_card.w - dock_w) * 0.5,
                    hero_card.y + hero_card.h - 29.0 + w_shift,
                    dock_w,
                    23.0,
                );
                renderer.draw_sunken_field(dock_rect, 8.0, &wheel_tokens)?;

                let stride = chip_w + chip_gap;
                let pill_a = state.focus_sub_preset_alpha.clamp(0.0, 1.0) * ease;
                if pill_a > 0.01 {
                    let p_start = state.focus_sub_preset_pill.start.value;
                    let p_end = state.focus_sub_preset_pill.end.value;
                    let pill_rect = RectF::new(
                        dock_rect.x + dock_pad + p_start * stride,
                        dock_rect.y + dock_pad,
                        ((p_end - p_start) * stride - chip_gap).max(chip_w * 0.4),
                        dock_rect.h - dock_pad * 2.0,
                    );
                    let pill_tokens = tokens.with_alpha(pill_a);
                    renderer.draw_selection_pill(pill_rect, &pill_tokens)?;
                }

                let mut px = dock_rect.x + dock_pad;
                let cur_mins = (state.focus_duration_secs as f32 / 60.0).round() as u32;
                for (mins, label) in presets {
                    let chip = RectF::new(
                        px,
                        dock_rect.y + dock_pad,
                        chip_w,
                        dock_rect.h - dock_pad * 2.0,
                    );
                    px += stride;
                    let action = HitAction::SetFocusPreset(mins * 60);
                    let is_active = cur_mins == mins;
                    let hover = if wheels_interactive {
                        state.hover_t(action)
                    } else {
                        0.0
                    };
                    push_hit(state, wheels_interactive, chip, action);
                    if !is_active && hover > 0.01 {
                        let mut hc = wheel_tokens.nav_pill_hover;
                        hc.a *= hover;
                        renderer.draw_rounded_card(chip, 6.0, hc, None)?;
                    }
                    renderer.draw_text(
                        label,
                        &renderer.font_micro,
                        chip,
                        if is_active {
                            wheel_tokens.text_primary
                        } else {
                            lerp_color(wheel_tokens.text_muted, wheel_tokens.text_secondary, hover)
                        },
                        TextAlign::Center,
                    )?;
                }
                Ok(())
            })();
            renderer.restore_transform(xf);
            wheel_res
        })?;
    }

    // --- 3. Right Config Cards (Breaks + Break Length + Summary) ---
    let card_h = 46.0;
    let card_gap = 8.0;
    let breaks_card = RectF::new(right_x, stage_y, right_w, card_h);
    let break_dur_card = RectF::new(right_x, stage_y + card_h + card_gap, right_w, card_h);
    let summary_rect = RectF::new(
        right_x,
        stage_y + (card_h + card_gap) * 2.0,
        right_w,
        (stage_h - (card_h + card_gap) * 2.0).max(24.0),
    );

    let breaks_subtitle = if state.focus_break_count == 0 {
        "Continuous session".to_string()
    } else {
        format!("Divides into {} parts", state.focus_break_count + 1)
    };
    draw_stepper_card(
        renderer,
        state,
        tokens,
        breaks_card,
        "Breaks",
        &breaks_subtitle,
        &state.focus_break_count.to_string(),
        state.focus_breaks_prev.clone(),
        state.spring_focus_breaks_num.value.clamp(0.0, 1.0),
        state.focus_breaks_dir,
        HitAction::FocusBreakCountDelta(-1),
        HitAction::FocusBreakCountDelta(1),
        state.focus_break_count > 0 && !active_session,
        state.focus_break_count < 6 && !active_session,
        1.0,
        interactive && !active_session,
    )?;

    let seg0 = AppState::focus_segment_secs(
        state.focus_duration_secs,
        state.focus_break_count,
        0,
    );
    let break_mins = (state.focus_break_duration_secs / 60).max(1);
    let dur_subtitle = if state.focus_break_count == 0 {
        "Add a break above to enable".to_string()
    } else {
        format!("Every {} of focus", format_compact_dur(seg0))
    };
    let dur_alpha = if state.focus_break_count == 0 { 0.44 } else { 1.0 };
    draw_stepper_card(
        renderer,
        state,
        tokens,
        break_dur_card,
        "Break length",
        &dur_subtitle,
        &format!("{break_mins}m"),
        state.focus_break_dur_prev.clone(),
        state.spring_focus_break_dur_num.value.clamp(0.0, 1.0),
        state.focus_break_dur_dir,
        HitAction::FocusBreakMinsDelta(-1),
        HitAction::FocusBreakMinsDelta(1),
        state.focus_break_count > 0 && break_mins > 1 && !active_session,
        state.focus_break_count > 0 && break_mins < 30 && !active_session,
        dur_alpha,
        interactive && state.focus_break_count > 0 && !active_session,
    )?;

    // Session summary pill
    renderer.draw_sunken_field(summary_rect, 9.0, tokens)?;
    let total_mins = (state.focus_total_session_secs() as f32 / 60.0).round() as u32;
    let summary_text = if state.focus_break_count == 0 {
        format!("{} continuous focus", format_compact_dur(state.focus_duration_secs))
    } else {
        let parts = state.focus_break_count + 1;
        format!(
            "{parts} × {} focus  ·  {} × {break_mins}m break  ·  {total_mins}m total",
            format_compact_dur(seg0),
            state.focus_break_count
        )
    };
    renderer.draw_text(
        &summary_text,
        &renderer.font_micro,
        summary_rect,
        tokens.text_secondary,
        TextAlign::Center,
    )?;

    // --- 4. Segmented Progress Bar + Transport Row ---
    let bar_y = stage_y + stage_h + 18.0;
    let bar_rect = RectF::new(content.x + 2.0, bar_y, content.w - 4.0, 14.0);
    draw_segmented_focus_bar(renderer, state, tokens, bar_rect, true)?;

    let btn_y = bar_y + 38.0;
    let btn_h = 32.0;
    let show_skip = active_session && (state.focus_break_count > 0 || on_break);
    let primary_w = 132.0;
    let skip_w = 78.0;
    let reset_w = 78.0;
    let btn_gap = 8.0;
    let row_total = primary_w + reset_w + btn_gap + if show_skip { skip_w + btn_gap } else { 0.0 };
    let mut bx = content.x + (content.w - row_total) * 0.5;

    // Primary Start / Pause / Resume pill
    let start_rect = RectF::new(bx, btn_y, primary_w, btn_h);
    bx += primary_w + btn_gap;
    let start_hover = if interactive {
        state.hover_t(HitAction::ToggleFocusTimer)
    } else {
        0.0
    };
    let start_press = state.press_t(HitAction::ToggleFocusTimer);
    let sp = start_press * 1.1;
    let start_draw = RectF::new(
        start_rect.x + sp,
        start_rect.y + sp,
        start_rect.w - sp * 2.0,
        start_rect.h - sp * 2.0,
    );
    push_hit(state, interactive, start_rect, HitAction::ToggleFocusTimer);
    let primary_fill = if on_break && state.focus_running {
        amber_color(1.0)
    } else {
        tokens.accent
    };
    let p_glow = (0.14 + start_hover * 0.22) * (0.40 + 0.60 * glass) * (0.55 + 0.45 * state.focus_glow_anim);
    renderer.draw_radial_glow(
        start_rect.x + start_rect.w * 0.5,
        start_rect.y + start_rect.h * 0.5,
        start_rect.w * 0.58 + start_hover * 6.0,
        start_rect.h * 0.72 + start_hover * 4.0,
        color_alpha(primary_fill, p_glow),
        color_alpha(primary_fill, 0.0),
    )?;
    renderer.draw_accent_glass_disc(
        start_draw,
        10.0,
        primary_fill,
        primary_fill,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
        primary_fill,
        1.0,
        start_hover,
        tokens.oled_t,
    )?;
    let start_label = if state.focus_running {
        "Pause"
    } else if active_session {
        "Resume"
    } else {
        "Start Focus"
    };
    state.set_focus_btn_label(start_label);
    let btn_t = state.spring_focus_btn.value.clamp(0.0, 1.0);
    let btn_text_col = if on_break && state.focus_running {
        rgba(22, 16, 4, 0.96)
    } else {
        tokens.accent_text_on
    };
    if let Some(prev) = state.focus_btn_prev.clone() {
        let mut p_col = btn_text_col;
        p_col.a *= (1.0 - btn_t).clamp(0.0, 1.0);
        renderer.draw_text(
            &prev,
            &renderer.font_label,
            RectF::new(start_draw.x, start_draw.y - btn_t * 4.5, start_draw.w, start_draw.h),
            p_col,
            TextAlign::Center,
        )?;
    }
    let mut b_col = btn_text_col;
    b_col.a *= btn_t;
    renderer.draw_text(
        &state.focus_btn_cur,
        &renderer.font_label,
        RectF::new(
            start_draw.x,
            start_draw.y + (1.0 - btn_t) * 4.5,
            start_draw.w,
            start_draw.h,
        ),
        b_col,
        TextAlign::Center,
    )?;

    if show_skip {
        let skip_rect = RectF::new(bx, btn_y, skip_w, btn_h);
        bx += skip_w + btn_gap;
        push_hit(state, interactive, skip_rect, HitAction::SkipFocusPhase);
        renderer.draw_interactive_card(state, skip_rect, 10.0, false, HitAction::SkipFocusPhase, tokens)?;
        renderer.draw_text(
            if on_break { "End Break" } else { "Skip" },
            &renderer.font_small,
            skip_rect,
            tokens.text_primary,
            TextAlign::Center,
        )?;
    }

    let reset_rect = RectF::new(bx, btn_y, reset_w, btn_h);
    push_hit(state, interactive, reset_rect, HitAction::ResetFocusTimer);
    renderer.draw_interactive_card(state, reset_rect, 10.0, false, HitAction::ResetFocusTimer, tokens)?;
    renderer.draw_text(
        "Reset",
        &renderer.font_small,
        reset_rect,
        tokens.text_secondary,
        TextAlign::Center,
    )?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_single_wheel(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    raw_pos: f32,
    min_val: i32,
    max_val: i32,
    unit: &str,
    pad_two: bool,
    drag_action: HitAction,
    up_action: HitAction,
    dn_action: HitAction,
    interactive: bool,
) -> Result<()> {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_hit(state, interactive, rect, drag_action);

    renderer.push_clip(rect);
    let pos = raw_pos.clamp(min_val as f32, max_val as f32);
    let center_idx = pos.round() as i32;
    let row_step = WHEEL_ROW_HEIGHT;
    let num_shift_x = if unit.len() > 2 { -14.0 } else { -10.0 };

    for i in (center_idx - 2)..=(center_idx + 2) {
        if i < min_val || i > max_val {
            continue;
        }
        let dist = i as f32 - pos;
        let abs_d = dist.abs();
        if abs_d > 2.35 {
            continue;
        }
        let y_off = dist * row_step * (1.0 - 0.08 * abs_d);
        let alpha = (1.0 - abs_d / 2.25).clamp(0.0, 1.0).powf(1.45);
        let scale = 1.0 - 0.24 * (abs_d / 2.0).clamp(0.0, 1.0);
        let y = cy + y_off;
        let is_center = abs_d < 0.45;
        let txt_color = if is_center {
            color_alpha(tokens.text_primary, alpha)
        } else {
            color_alpha(tokens.text_secondary, alpha * 0.72)
        };
        let label = if pad_two {
            format!("{i:02}")
        } else {
            format!("{i}")
        };
        let xf = renderer.push_scale_at(scale, cx + num_shift_x, y);
        let _ = renderer.draw_text(
            &label,
            &renderer.font_big,
            RectF::new(rect.x, y - 16.0, rect.w + num_shift_x * 2.0, 32.0),
            txt_color,
            TextAlign::Center,
        );
        renderer.restore_transform(xf);
    }
    renderer.pop_clip();

    // Unit label beside the center value
    renderer.draw_text(
        unit,
        &renderer.font_micro,
        RectF::new(cx + if unit.len() > 2 { 10.0 } else { 4.0 }, cy - 9.0, 32.0, 20.0),
        tokens.accent,
        TextAlign::LeftCenter,
    )?;

    // Up/down chevrons aligned with visual order: ▲ moves up to lower index (-1), ▼ moves down (+1).
    let up_rect = RectF::new(rect.x + rect.w - 22.0, rect.y + 3.0, 18.0, 18.0);
    let dn_rect = RectF::new(rect.x + rect.w - 22.0, rect.y + rect.h - 21.0, 18.0, 18.0);
    push_hit(state, interactive, up_rect, up_action);
    push_hit(state, interactive, dn_rect, dn_action);
    draw_chevron_v(
        renderer,
        up_rect.x + up_rect.w * 0.5,
        up_rect.y + up_rect.h * 0.5,
        true,
        3.0,
        color_alpha(tokens.text_muted, 0.70 + 0.30 * state.hover_t(up_action)),
    )?;
    draw_chevron_v(
        renderer,
        dn_rect.x + dn_rect.w * 0.5,
        dn_rect.y + dn_rect.h * 0.5,
        false,
        3.0,
        color_alpha(tokens.text_muted, 0.70 + 0.30 * state.hover_t(dn_action)),
    )?;

    Ok(())
}

fn draw_chevron_v(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    up: bool,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let sign = if up { 1.0 } else { -1.0 };
    unsafe {
        let brush = renderer.solid_brush(color)?;
        let left = D2D_POINT_2F {
            x: cx - size,
            y: cy + size * 0.48 * sign,
        };
        let mid = D2D_POINT_2F {
            x: cx,
            y: cy - size * 0.48 * sign,
        };
        let right = D2D_POINT_2F {
            x: cx + size,
            y: cy + size * 0.48 * sign,
        };
        renderer
            .rt
            .DrawLine(left, mid, &brush, 1.5, Some(&renderer.round_stroke));
        renderer
            .rt
            .DrawLine(mid, right, &brush, 1.5, Some(&renderer.round_stroke));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_stepper_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    title: &str,
    subtitle: &str,
    value_text: &str,
    prev_value: Option<String>,
    anim_t: f32,
    anim_dir: f32,
    minus_action: HitAction,
    plus_action: HitAction,
    can_minus: bool,
    can_plus: bool,
    alpha: f32,
    interactive: bool,
) -> Result<()> {
    let t = tokens.with_alpha(alpha);
    renderer.draw_glass_card(
        rect,
        12.0,
        t.card_top,
        t.card_bottom,
        t.card_rim_top,
        t.card_rim_bottom,
    )?;

    renderer.draw_text(
        title,
        &renderer.font_label,
        RectF::new(rect.x + 12.0, rect.y + 6.0, 150.0, 18.0),
        t.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        subtitle,
        &renderer.font_micro,
        RectF::new(rect.x + 12.0, rect.y + 23.0, 175.0, 16.0),
        t.text_muted,
        TextAlign::LeftCenter,
    )?;

    // Right-aligned stepper pill: [ - ]  val  [ + ]
    let pill_w = 104.0;
    let pill_h = 26.0;
    let pill = RectF::new(rect.x + rect.w - pill_w - 10.0, rect.y + (rect.h - pill_h) * 0.5, pill_w, pill_h);
    renderer.draw_sunken_field(pill, 8.0, &t)?;

    let minus_rect = RectF::new(pill.x + 2.0, pill.y + 2.0, 26.0, pill_h - 4.0);
    let plus_rect = RectF::new(pill.x + pill.w - 28.0, pill.y + 2.0, 26.0, pill_h - 4.0);
    let val_rect = RectF::new(minus_rect.x + minus_rect.w, pill.y, pill.w - 56.0, pill_h);

    if interactive && can_minus {
        push_hit(state, true, minus_rect, minus_action);
        renderer.draw_interactive_card(state, minus_rect, 6.0, false, minus_action, &t)?;
    }
    if interactive && can_plus {
        push_hit(state, true, plus_rect, plus_action);
        renderer.draw_interactive_card(state, plus_rect, 6.0, false, plus_action, &t)?;
    }

    renderer.draw_text(
        "−",
        &renderer.font_label,
        minus_rect,
        if can_minus && interactive { t.text_primary } else { t.text_muted },
        TextAlign::Center,
    )?;
    // Directional rolling-number transition matching Lyrics sync nudge animation
    if anim_t < 0.999 {
        let ease = anim_t * anim_t * (3.0 - 2.0 * anim_t);
        renderer.with_clip(val_rect, || {
            if let Some(old) = prev_value.as_deref() {
                let mut old_col = t.text_primary;
                old_col.a *= 1.0 - ease;
                renderer.draw_text(
                    old,
                    &renderer.font_small,
                    val_rect.offset(0.0, -anim_dir * 10.0 * ease),
                    old_col,
                    TextAlign::Center,
                )?;
            }
            let mut in_col = t.text_primary;
            in_col.a *= ease;
            renderer.draw_text(
                value_text,
                &renderer.font_small,
                val_rect.offset(0.0, anim_dir * 10.0 * (1.0 - ease)),
                in_col,
                TextAlign::Center,
            )
        })?;
    } else {
        renderer.draw_text(
            value_text,
            &renderer.font_small,
            val_rect,
            t.text_primary,
            TextAlign::Center,
        )?;
    }
    renderer.draw_text(
        "+",
        &renderer.font_label,
        plus_rect,
        if can_plus && interactive { t.text_primary } else { t.text_muted },
        TextAlign::Center,
    )?;
    Ok(())
}

/// Renders the segmented Focus Timer progress bar (`------ ● ------ ● ------`).
/// Used both in full size inside the Focus Timer subpage and in compact size on the Today card.
pub fn draw_segmented_focus_bar(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    show_labels: bool,
) -> Result<()> {
    let breaks = state.focus_break_count;
    let parts = breaks + 1;
    let track_h = if show_labels { 6.5 } else { 4.2 };
    let track_y = rect.y + (rect.h - track_h) * 0.5;
    let radius = track_h * 0.5;
    let active_session = state.focus_has_started || state.focus_running;
    let finished_recent = state
        .focus_finished_flash
        .map(|t| t.elapsed().as_secs_f32() < 4.5)
        .unwrap_or(false)
        && !active_session;
    let pulse = 0.5 + 0.5 * state.focus_banner_phase.sin();
    let bar_fill_anim = state.focus_progress_anim.clamp(0.0, 1.0);

    // Determine per-segment fill and per-break state (allow smooth drain on reset)
    let seg_fill = |idx: u32| -> f32 {
        if finished_recent {
            return 1.0;
        }
        if !active_session {
            return if idx == 0 { bar_fill_anim } else { 0.0 };
        }
        match state.focus_phase {
            FocusPhase::Focus { segment } => {
                if idx < segment {
                    1.0
                } else if idx == segment {
                    bar_fill_anim
                } else {
                    0.0
                }
            }
            FocusPhase::Break { index } => {
                if idx <= index {
                    1.0
                } else {
                    0.0
                }
            }
        }
    };

    let dot_gap = if breaks == 0 {
        0.0
    } else if show_labels {
        28.0
    } else {
        14.0
    };
    let dot_r = if show_labels { 4.2 } else { 2.7 };
    let total_gaps = breaks as f32 * dot_gap;
    let seg_w = ((rect.w - total_gaps) / parts as f32).max(12.0);
    let cy = track_y + track_h * 0.5;

    for i in 0..parts {
        let sx = rect.x + i as f32 * (seg_w + dot_gap);
        let seg_rect = RectF::new(sx, track_y, seg_w, track_h);
        renderer.draw_sunken_field(seg_rect, radius, tokens)?;

        let fill = seg_fill(i);
        if fill > 0.005 {
            let fw = (seg_w * fill).max(track_h);
            let fill_rect = RectF::new(sx, track_y, fw.min(seg_w), track_h);
            let fill_color = if finished_recent {
                emerald_color(1.0)
            } else {
                tokens.accent
            };
            renderer.draw_accent_glass_disc(
                fill_rect,
                radius,
                fill_color,
                fill_color,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
                fill_color,
                1.0,
                0.0,
                tokens.oled_t,
            )?;

            // Smooth glowing leading tip on the actively filling focus segment (like the music bar)
            let is_active_seg = state.focus_running
                && matches!(state.focus_phase, FocusPhase::Focus { segment } if segment == i)
                && fill < 0.995;
            if is_active_seg {
                let tip_x = fill_rect.x + fill_rect.w;
                let glow_r = if show_labels { 11.0 } else { 7.0 };
                renderer.draw_radial_glow(
                    tip_x,
                    cy,
                    glow_r,
                    glow_r * 0.9,
                    color_alpha(tokens.accent, 0.52),
                    color_alpha(tokens.accent, 0.0),
                )?;
                if show_labels {
                    unsafe {
                        let brush = renderer.solid_brush(tokens.text_primary)?;
                        renderer.rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: tip_x, y: cy },
                                radiusX: 3.1,
                                radiusY: 3.1,
                            },
                            &brush,
                        );
                    }
                }
            }
        }

        if show_labels {
            let seg_secs = AppState::focus_segment_secs(
                state.focus_duration_secs,
                breaks,
                i,
            );
            renderer.draw_text(
                &format_compact_dur(seg_secs),
                &renderer.font_micro,
                RectF::new(sx, track_y + track_h + 5.0, seg_w, 14.0),
                if active_session
                    && matches!(state.focus_phase, FocusPhase::Focus { segment } if segment == i)
                {
                    tokens.text_primary
                } else {
                    tokens.text_muted
                },
                TextAlign::Center,
            )?;
        }

        // Break dot positioned in the gap after segment `i`
        if i < breaks {
            let dcx = sx + seg_w + dot_gap * 0.5;
            let (is_done, is_active) = if finished_recent {
                (true, false)
            } else if !active_session {
                (false, false)
            } else {
                match state.focus_phase {
                    FocusPhase::Focus { segment } => (i < segment, false),
                    FocusPhase::Break { index } => (i < index, i == index),
                }
            };

            if is_active {
                // Pulsing warm amber halo + breathing break dot
                let halo_r = (if show_labels { 13.0 } else { 8.5 }) + pulse * 4.5;
                renderer.draw_radial_glow(
                    dcx,
                    cy,
                    halo_r,
                    halo_r,
                    amber_color(0.45 + 0.30 * pulse),
                    amber_color(0.0),
                )?;
                let r_now = dot_r + 1.0 + pulse * 1.1;
                unsafe {
                    let ring_brush = renderer.solid_brush(amber_color(0.95))?;
                    renderer.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: dcx, y: cy },
                            radiusX: r_now,
                            radiusY: r_now,
                        },
                        &ring_brush,
                    );
                    let core_brush = renderer.solid_brush(rgba(255, 250, 232, 0.95))?;
                    renderer.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: dcx, y: cy },
                            radiusX: r_now * 0.42,
                            radiusY: r_now * 0.42,
                        },
                        &core_brush,
                    );
                }
            } else {
                let dot_col = if is_done {
                    if finished_recent {
                        emerald_color(0.95)
                    } else {
                        tokens.accent
                    }
                } else {
                    color_alpha(tokens.text_muted, 0.42)
                };
                unsafe {
                    let brush = renderer.solid_brush(dot_col)?;
                    renderer.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: dcx, y: cy },
                            radiusX: dot_r,
                            radiusY: dot_r,
                        },
                        &brush,
                    );
                    if !is_done {
                        let rim_brush = renderer.solid_brush(color_alpha(tokens.text_primary, 0.22))?;
                        renderer.rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: dcx, y: cy },
                                radiusX: dot_r,
                                radiusY: dot_r,
                            },
                            &rim_brush,
                            1.0,
                            None,
                        );
                    }
                }
            }

            if show_labels {
                let brk_label = format_compact_dur(state.focus_break_duration_secs);
                renderer.draw_text(
                    &brk_label,
                    &renderer.font_micro,
                    RectF::new(dcx - 16.0, track_y + track_h + 5.0, 32.0, 14.0),
                    if is_active {
                        amber_color(0.95)
                    } else {
                        color_alpha(tokens.text_muted, 0.72)
                    },
                    TextAlign::Center,
                )?;
            }
        }
    }

    Ok(())
}
