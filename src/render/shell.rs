use crate::render::{
    apps, clipboard, controls, draw_chevron_up, focus, icons, lerp_color, lyrics, power,
    settings, shelf, stats, today, wallpaper, GlassRenderer, TextAlign,
};
use crate::state::{
    AdjustmentFeedback, AppState, BatteryBannerKind, CompactPage, FocusPhase, HitAction, HitRegion,
    LiveActivity, LiveEvent, LiveItemState, PanelView, RectF, SystemAlertIcon, TabId,
};
use crate::sys::adjustment::AdjustmentKind;
use crate::sys::updater::UpdateStatus;
use crate::theme::{metrics, rgba, ThemeTokens};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::core::Result;

/// Renders priority banners and the compact idle, media, or focus page.
pub fn draw_compact_notch(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    shared_art: bool,
) -> Result<()> {
    state.hit_regions.push(HitRegion {
        rect: body,
        action: HitAction::ExpandPill,
    });

    // Keep the battery ring at the outside edge while the compact pill blooms inward.
    if state.is_corner_mode() && body.w < 100.0 {
        let diameter = body.w.min(body.h).min(metrics::PUNCH_HOLE_DIAMETER);
        let anchor = if state.notch_drag.is_dragging() {
            state.notch_drag.preview_anchor
        } else {
            state.config.notch_anchor
        };
        let x = if anchor == crate::config::NotchAnchor::CornerRight {
            body.x + body.w - diameter
        } else {
            body.x
        };
        let dot = RectF::new(x, body.y + (body.h - diameter) * 0.5, diameter, diameter);
        let dot_alpha = 1.0 - crate::render::smooth(25.0, 76.0, body.w);
        let standalone = state.anim_w <= 25.0 && state.anim_h <= 25.0
            && !GlassRenderer::is_drag_fx_active(state);
        renderer.fade(dot, dot_alpha, || {
            draw_corner_punch_hole(renderer, state, tokens, dot, standalone)
        })?;
        let content_alpha = crate::render::smooth(42.0, 100.0, body.w);
        let hit_start = state.hit_regions.len();
        let result = renderer.fade(body, content_alpha, || {
            draw_compact_contents(renderer, state, tokens, body, shared_art)
        });
        if content_alpha < 0.85 {
            state.hit_regions.truncate(hit_start);
        }
        return result;
    }
    draw_compact_contents(renderer, state, tokens, body, shared_art)
}

fn draw_compact_contents(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    shared_art: bool,
) -> Result<()> {
    if let Some(feedback) = state.active_adjustment() {
        let alpha = feedback.alpha(Instant::now()) * ((body.w - 100.0) / 90.0).clamp(0.0, 1.0);
        let width = body.w.min(metrics::COMPACT_ADJUSTMENT_WIDTH);
        let row = RectF::new(body.x + (body.w - width) * 0.5, body.y, width, body.h);
        return renderer.fade(body, alpha, || draw_adjustment_meter(renderer, tokens, row, feedback));
    }

    if let Some(approval) = state.pending_agent_approval().cloned() {
        return draw_compact_pending_approval(renderer, state, tokens, body, &approval);
    }

    if let Some(event) = state.active_live_event().cloned() {
        return draw_compact_live_event_banner(renderer, state, tokens, body, &event);
    }

    if state.is_dev_msg_banner_active() {
        return draw_compact_dev_message_banner(renderer, state, tokens, body);
    }

    if let Some(banner) = state.focus_banner {
        if state.is_focus_banner_active() {
            return draw_compact_focus_banner(renderer, state, tokens, body, banner);
        }
    }

    if let Some(banner) = state.battery_banner {
        if state.is_battery_banner_active() {
            return draw_compact_battery_banner(renderer, state, tokens, body, banner);
        }
    }

    let page = state.compact_page();
    if page == CompactPage::Idle {
        let alpha = 1.0 - crate::render::smooth(0.0, 0.95, state.spring_media.value);
        return renderer.fade(body, alpha, || draw_compact_idle_notch(renderer, state, tokens, body));
    }

    let pages = state.compact_pages();
    let paged = pages.len() > 1;
    let (row, s) = compact_page_row(body, paged);
    let unscaled_body = RectF::new(body.x, body.y, body.w / s, body.h / s);
    let media_mix = crate::render::smooth(0.0, 0.8, state.spring_media.value);
    let media_alpha = ((row.w - 190.0) / 80.0).clamp(0.0, 1.0).min(media_mix);
    let focus_alpha = ((row.w - 112.0) / 72.0).clamp(0.0, 1.0).min(1.0 - media_mix);

    let hit_start = state.hit_regions.len();
    let prev_mtx = if (s - 1.0).abs() > 0.001 {
        Some(renderer.push_scale_at(s, body.x, body.y))
    } else {
        None
    };

    let res = renderer.with_clip(unscaled_body, || {
        match page {
            CompactPage::Activity(idx) => {
                if let Some(activity) = state.live_activities.get(idx).cloned() {
                    let act_alpha = ((row.w - 120.0) / 72.0).clamp(0.0, 1.0);
                    renderer.fade(row, act_alpha, || {
                        draw_compact_live_activity(renderer, state, tokens, row, &activity)
                    })?;
                }
            }
            _ => {
                if state.focus_running || state.focus_has_started {
                    renderer.fade(row, focus_alpha, || draw_compact_focus_timer(renderer, state, tokens, row))?;
                }
                if state.live.media.active {
                    renderer.fade(row, media_alpha, || {
                        draw_compact_media_inner(renderer, state, tokens, row, shared_art)
                    })?;
                }
            }
        }
        if paged {
            let cx = unscaled_body.x + unscaled_body.w - metrics::COMPACT_PAGE_INDICATOR_WIDTH * 0.5;
            let cy = row.y + row.h * 0.5;
            let count = pages.len();
            let active_idx = pages.iter().position(|&p| p == page).unwrap_or(0);
            let dots = compact_page_dots(count, active_idx);
            let spacing = if count <= 3 { 7.4 } else { 5.8 };
            let start_y = cy - (dots.len().saturating_sub(1) as f32) * spacing * 0.5;
            for (slot, (_page_idx, radius, dot_alpha)) in dots.into_iter().enumerate() {
                let y = start_y + slot as f32 * spacing;
                let mut ink = tokens.text_primary;
                ink.a *= dot_alpha;
                renderer.draw_rounded_card(
                    RectF::new(cx - radius, y - radius, radius * 2.0, radius * 2.0),
                    radius,
                    ink,
                    None,
                )?;
            }
        }
        Ok(())
    });

    if let Some(mtx) = prev_mtx {
        renderer.restore_transform(mtx);
        for hr in &mut state.hit_regions[hit_start..] {
            hr.rect = RectF::new(
                body.x + (hr.rect.x - body.x) * s,
                body.y + (hr.rect.y - body.y) * s,
                hr.rect.w * s,
                hr.rect.h * s,
            );
        }
    }

    if (page == CompactPage::Media && media_alpha < 0.6) || page == CompactPage::Focus {
        state.hit_regions.truncate(hit_start);
    }
    res
}

fn draw_adjustment_meter(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    row: RectF,
    feedback: AdjustmentFeedback,
) -> Result<()> {
    let cy = row.y + row.h * 0.5;
    let level = feedback.percent.unwrap_or(0) as f32 / 100.0;
    match feedback.kind {
        AdjustmentKind::Brightness => icons::draw_sun_level(renderer, row.x + 19.0, cy, level, tokens.text_primary)?,
        AdjustmentKind::Volume => icons::draw_speaker_level(renderer, row.x + 19.0, cy, level == 0.0, level, tokens.text_primary)?,
    }

    if let Some(percent) = feedback.percent {
        let bar = RectF::new(row.x + 36.0, cy - 2.5, (row.w - 82.0).max(0.0), 5.0);
        let track = D2D1_COLOR_F { a: 0.19, ..tokens.text_primary };
        renderer.draw_rounded_card(bar, 2.5, track, None)?;
        let fill_width = bar.w * level;
        if fill_width > 0.0 {
            let fill = RectF::new(bar.x, bar.y, fill_width, bar.h);
            renderer.draw_rounded_card(fill, 2.5_f32.min(fill_width * 0.5), lerp_color(tokens.text_primary, tokens.accent, 0.68), None)?;
        }
        renderer.draw_text(&format!("{percent}%"), &renderer.font_label,
            RectF::new(row.x + row.w - 41.0, row.y, 29.0, row.h), tokens.text_primary, TextAlign::RightCenter)?;
    } else {
        let label = match feedback.kind {
            AdjustmentKind::Brightness => "Brightness unavailable",
            AdjustmentKind::Volume => "Volume unavailable",
        };
        renderer.draw_text(label, &renderer.font_small, RectF::new(row.x + 35.0, row.y, (row.w - 43.0).max(0.0), row.h),
            tokens.text_secondary, TextAlign::LeftCenter)?;
    }
    Ok(())
}

pub(super) fn compact_page_row(body: RectF, paged: bool) -> (RectF, f32) {
    let scale = (body.h / metrics::COMPACT_MEDIA_HEIGHT).clamp(1.0, metrics::COMPACT_MEDIA_HOVER_SCALE);
    let indicator_width = if paged { metrics::COMPACT_PAGE_INDICATOR_WIDTH } else { 0.0 };
    let width = (body.w / scale - indicator_width).max(0.0);
    (RectF::new(body.x, body.y, width, body.h / scale), scale)
}

fn draw_compact_focus_timer(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    row: RectF,
) -> Result<()> {
    let (hint, accent) = if !state.focus_running {
        ("Paused", tokens.text_muted)
    } else {
        match state.focus_phase {
            FocusPhase::Break { .. } => ("Until focus resumes", focus::amber_color(1.0)),
            FocusPhase::Focus { segment } if segment < state.focus_break_count => ("Until break", tokens.accent),
            FocusPhase::Focus { .. } => ("Until end", tokens.accent),
        }
    };
    let secs = state.focus_display_remaining_secs().ceil() as u32;
    let countdown = focus::countdown_text(secs);
    let countdown_width = renderer.measure_text_width(&countdown, &renderer.font_title) + 2.0;
    let hint_width = renderer.measure_text_width(hint, &renderer.font_small) + 2.0;
    let gap = 8.0;
    let text_x = row.x + (row.w - countdown_width - hint_width - gap) * 0.5;
    let text_y = row.y + (row.h - 26.0) * 0.5;
    renderer.draw_text(
        &countdown,
        &renderer.font_title,
        RectF::new(text_x, text_y, countdown_width, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        hint,
        &renderer.font_small,
        RectF::new(text_x + countdown_width + gap, text_y + 1.0, hint_width, 20.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    let bar_width = (row.w - 32.0).clamp(0.0, 176.0);
    let bar = RectF::new(row.x + (row.w - bar_width) * 0.5, text_y + 23.0, bar_width, 2.5);
    let track = D2D1_COLOR_F { a: 0.18, ..tokens.text_primary };
    renderer.draw_rounded_card(bar, 1.25, track, None)?;
    let fill_width = bar.w * state.focus_phase_progress();
    if fill_width > 0.0 {
        let fill = RectF::new(bar.x, bar.y, fill_width, bar.h);
        let mut ink = lerp_color(tokens.text_primary, accent, 0.72);
        if !state.focus_running {
            ink.a *= 0.55;
        }
        renderer.draw_rounded_card(fill, 1.25_f32.min(fill_width * 0.5), ink, None)?;
    }
    Ok(())
}

#[inline]
fn battery_accent_color(pct: u8, ac_online: bool, charging: bool) -> D2D1_COLOR_F {
    if charging || (ac_online && pct >= 100) {
        rgba(52, 211, 153, 0.96)
    } else if !ac_online && pct <= 10 {
        rgba(248, 113, 113, 0.98)
    } else if !ac_online && pct <= 20 {
        rgba(251, 191, 36, 0.96)
    } else {
        rgba(244, 247, 252, 0.92)
    }
}

fn draw_minimal_battery(
    renderer: &GlassRenderer,
    rect: RectF,
    pct_fill: f32,
    fill_color: D2D1_COLOR_F,
    shell_color: D2D1_COLOR_F,
) -> Result<()> {
    let radius = (rect.h * 0.32).clamp(2.4, 4.2);
    let mut bg = shell_color;
    bg.a *= 0.08;
    let mut rim = shell_color;
    rim.a *= 0.36;
    renderer.draw_rounded_card(rect, radius, bg, Some(rim))?;

    // Right terminal micro-nub
    let nub_h = (rect.h * 0.42).clamp(3.6, 6.0);
    let mut nub_col = shell_color;
    nub_col.a *= 0.42;
    renderer.draw_rounded_card(
        RectF::new(
            rect.x + rect.w + 0.8,
            rect.y + (rect.h - nub_h) * 0.5,
            1.6,
            nub_h,
        ),
        0.8,
        nub_col,
        None,
    )?;

    // Liquid pill fill
    let inset = 1.6;
    let inner_w = (rect.w - inset * 2.0).max(2.0);
    let inner_h = (rect.h - inset * 2.0).max(2.0);
    let clamped = pct_fill.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (inner_w * clamped).max(2.4).min(inner_w);
        renderer.draw_rounded_card(
            RectF::new(rect.x + inset, rect.y + inset, fill_w, inner_h),
            (radius - 1.2).max(1.2),
            fill_color,
            None,
        )?;
    }
    Ok(())
}

fn draw_agent_notch_pin(renderer: &GlassRenderer, state: &mut AppState, tokens: &ThemeTokens, rect: RectF) -> Result<()> {
    let pinned = state.config.agent_notch_pinned;
    let hovered = state.hover_t(HitAction::ToggleAgentNotchPin);
    if hovered > 0.01 || pinned {
        renderer.draw_rounded_card(RectF::new(rect.x + 2.0, rect.y + 3.0, rect.w - 4.0, rect.h - 6.0), 8.0, tokens.surface_sunken, None)?;
    }
    icons::draw_pin(renderer, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, pinned, if pinned { tokens.accent } else { tokens.text_secondary })?;
    state.hit_regions.push(HitRegion { rect, action: HitAction::ToggleAgentNotchPin });
    Ok(())
}

fn draw_compact_idle_notch(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let hover_t = state.hover_t(HitAction::ExpandPill);
    let s = if state.expand_progress <= 0.02 {
        (body.h / metrics::COMPACT_HEIGHT).clamp(1.0, metrics::COMPACT_MEDIA_HOVER_SCALE)
    } else {
        1.0 + (metrics::COMPACT_MEDIA_HOVER_SCALE - 1.0) * hover_t
    };
    let ubody = RectF::new(body.x, body.y, body.w / s, body.h / s);
    let prev_mtx = if (s - 1.0).abs() > 0.001 {
        Some(renderer.push_scale_at(s, body.x, body.y))
    } else {
        None
    };

    let has_unread_reply = state.feedback_store.has_unread_reply();
    let has_status_dot = !state.live.shelf.is_empty() || has_unread_reply;
    let status_dot_color = if has_unread_reply {
        tokens.danger
    } else {
        tokens.accent
    };
    let power = &state.live.power;
    // Optical vertical centering: -0.2 DIPs in Notch posture + -0.75 DIPs for DirectWrite
    // Segoe UI Variable Text digit cap-height (internal top leading > bottom descent).
    let notch_bias = -0.2 * (1.0 - state.posture_anim.clamp(0.0, 1.0));
    let row_cy = ubody.y + ubody.h * 0.5 + notch_bias;
    let text_rect_y = ubody.y + notch_bias - 0.75;

    let res = (|| -> Result<()> {
        if !power.has_battery {
            renderer.draw_text(
                &state.idle_time_str,
                &renderer.font_label,
                RectF::new(ubody.x, text_rect_y, ubody.w, ubody.h),
                tokens.text_primary,
                TextAlign::Center,
            )?;
            if has_status_dot {
                renderer.draw_rounded_card(
                    RectF::new(
                        ubody.x + ubody.w - 15.0,
                        row_cy - 2.0,
                        4.0,
                        4.0,
                    ),
                    2.0,
                    status_dot_color,
                    None,
                )?;
            }
            return Ok(());
        }

        // Left: Time and optional Shelf or feedback status dot
        let time_x = ubody.x + 12.0;
        let time_w = renderer.measure_text_width(&state.idle_time_str, &renderer.font_label);
        renderer.draw_text(
            &state.idle_time_str,
            &renderer.font_label,
            RectF::new(time_x, text_rect_y, (time_w + 4.0).min(56.0), ubody.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;
        if has_status_dot {
            renderer.draw_rounded_card(
                RectF::new(
                    time_x + time_w + 4.5,
                    row_cy - 2.0,
                    4.0,
                    4.0,
                ),
                2.0,
                status_dot_color,
                None,
            )?;
        }

        // Right: Minimal Battery Pill + % (+ mini lightning bolt when charging)
        let bat_w = 21.0;
        let bat_h = 10.0;
        let bat_x = ubody.x + ubody.w - 11.5 - bat_w - 2.0;
        let bat_y = row_cy - bat_h * 0.5;
        let fill_col = battery_accent_color(power.percent, power.ac_online, power.charging);
        draw_minimal_battery(
            renderer,
            RectF::new(bat_x, bat_y, bat_w, bat_h),
            power.percent as f32 / 100.0,
            fill_col,
            tokens.text_primary,
        )?;

        let pct_str = format!("{}%", power.percent);
        let pct_col = if power.charging || (power.ac_online && power.percent >= 100) || (!power.ac_online && power.percent <= 20) {
            fill_col
        } else {
            tokens.text_secondary
        };
        let pct_w = 30.0;
        let pct_x = bat_x - 4.5 - pct_w;
        renderer.draw_text(
            &pct_str,
            &renderer.font_micro,
            RectF::new(pct_x, text_rect_y, pct_w, ubody.h),
            pct_col,
            TextAlign::RightCenter,
        )?;

        if power.charging {
            let text_w = renderer.measure_text_width(&pct_str, &renderer.font_micro);
            let bolt_cx = (bat_x - 4.5 - text_w - 5.5).max(time_x + time_w + 8.0);
            let bolt_cy = row_cy - 0.25;
            let bolt_prev = renderer.push_scale_at(0.50, bolt_cx, bolt_cy);
            icons::draw_bolt(renderer, bolt_cx, bolt_cy, fill_col)?;
            renderer.restore_transform(bolt_prev);
        }

        Ok(())
    })();

    if let Some(mtx) = prev_mtx {
        renderer.restore_transform(mtx);
    }
    res
}

fn draw_compact_dev_message_banner(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let now = Instant::now();
    let elapsed = state
        .dev_msg_banner_started
        .map(|s| now.saturating_duration_since(s).as_secs_f32())
        .unwrap_or(0.3);
    let remaining = state
        .dev_msg_banner_until
        .map(|u| u.saturating_duration_since(now).as_secs_f32())
        .unwrap_or(1.0);
    let enter = crate::render::smooth(0.0, 0.22, elapsed);
    let exit = crate::render::smooth(0.0, 0.24, remaining);
    let alpha = enter.min(exit).clamp(0.0, 1.0);
    let scale = 0.94 + 0.06 * alpha;

    renderer.push_clip(body);
    let xform = renderer.push_scale_at(scale, body.x + body.w * 0.5, body.y + body.h * 0.5);
    let res = renderer.fade(body, alpha, || {
        let dot_size = 7.0;
        let label = "Message from dev";
        let tw = renderer.measure_text_width(label, &renderer.font_label);
        let group_w = dot_size + 8.0 + tw;
        let gx = body.x + (body.w - group_w) * 0.5;
        let cy = body.y + body.h * 0.5;
        renderer.draw_rounded_card(
            RectF::new(gx, cy - dot_size * 0.5, dot_size, dot_size),
            dot_size * 0.5,
            tokens.danger,
            None,
        )?;
        renderer.draw_text(
            label,
            &renderer.font_label,
            RectF::new(gx + dot_size + 8.0, body.y, tw + 8.0, body.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )
    });
    renderer.restore_transform(xform);
    renderer.pop_clip();
    res
}

fn draw_compact_focus_banner(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    banner: crate::state::FocusBannerKind,
) -> Result<()> {
    let now = Instant::now();
    let elapsed = state
        .focus_banner_started
        .map(|s| now.saturating_duration_since(s).as_secs_f32())
        .unwrap_or(0.3);
    let remaining = state
        .focus_banner_until
        .map(|u| u.saturating_duration_since(now).as_secs_f32())
        .unwrap_or(1.0);
    let total = state
        .focus_banner_started
        .zip(state.focus_banner_until)
        .map(|(s, u)| u.saturating_duration_since(s).as_secs_f32().max(0.5))
        .unwrap_or(5.0);

    let in_t = (elapsed / 0.24).clamp(0.0, 1.0);
    let out_t = (remaining / 0.30).clamp(0.0, 1.0);
    let width_t = ((body.w - 172.0) / 76.0).clamp(0.0, 1.0);
    let alpha = (in_t * out_t * width_t).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return Ok(());
    }

    let bt = tokens.with_alpha(alpha);
    let pulse = 0.5 + 0.5 * state.focus_banner_phase.sin();
    let (semantic, title, subtitle) = match banner {
        crate::state::FocusBannerKind::BreakStarted {
            elapsed_mins,
            break_mins,
            break_num,
            total_breaks,
        } => (
            rgba(251, 191, 36, alpha),
            format!("{elapsed_mins}m complete · Break {break_num}/{total_breaks}"),
            format!("Take a {break_mins}m break"),
        ),
        crate::state::FocusBannerKind::BreakEnded {
            next_part,
            total_parts,
            segment_mins,
        } => (
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                a: alpha,
                ..tokens.accent
            },
            "Break over · Back to focus".to_string(),
            format!("Part {next_part}/{total_parts} · {segment_mins}m"),
        ),
        crate::state::FocusBannerKind::SessionComplete {
            focus_mins,
            breaks_taken,
        } => (
            rgba(52, 211, 153, alpha),
            "Focus session complete".to_string(),
            if breaks_taken > 0 {
                format!("{focus_mins}m focus · {breaks_taken} break(s)")
            } else {
                format!("{focus_mins}m continuous focus")
            },
        ),
    };

    renderer.push_clip(body);
    let cx = body.x + 22.0;
    let cy = body.y + body.h * 0.5;
    let mut glow_in = semantic;
    glow_in.a = alpha * (0.28 + 0.20 * pulse);
    let mut glow_out = semantic;
    glow_out.a = 0.0;
    renderer.draw_radial_glow(cx, cy, 48.0, 26.0, glow_in, glow_out)?;

    // Subtle pulsing status ring
    let dot_r = 4.6 + pulse * 1.1;
    unsafe {
        let ring = renderer.solid_brush(semantic)?;
        renderer.rt.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx, y: cy },
                radiusX: dot_r,
                radiusY: dot_r,
            },
            &ring,
        );
        let core = renderer.solid_brush(rgba(255, 255, 255, 0.85 * alpha))?;
        renderer.rt.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx, y: cy },
                radiusX: dot_r * 0.42,
                radiusY: dot_r * 0.42,
            },
            &core,
        );
    }

    let text_x = cx + 16.0;
    let text_w = (body.w - 48.0).max(120.0);
    renderer.draw_text(
        &title,
        &renderer.font_small,
        RectF::new(text_x, body.y + 4.0, text_w, 17.0),
        bt.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &subtitle,
        &renderer.font_micro,
        RectF::new(text_x, body.y + 20.0, text_w, 15.0),
        semantic,
        TextAlign::LeftCenter,
    )?;

    // Hairline auto-dismiss progress bar along the bottom edge
    let rem_frac = (remaining / total).clamp(0.0, 1.0);
    let bar_w = (body.w - 36.0) * rem_frac;
    if bar_w > 2.0 {
        let mut bar_col = semantic;
        bar_col.a = alpha * 0.65;
        renderer.draw_rounded_card(
            RectF::new(body.x + 18.0, body.y + body.h - 3.5, bar_w, 2.0),
            1.0,
            bar_col,
            None,
        )?;
    }

    renderer.pop_clip();
    Ok(())
}

fn format_elapsed_short(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn draw_system_alert_icon(
    renderer: &GlassRenderer,
    icon: SystemAlertIcon,
    cx: f32,
    cy: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    match icon {
        SystemAlertIcon::AudioOut => icons::draw_speaker_level(renderer, cx, cy, false, 0.75, color),
        SystemAlertIcon::AudioIn => icons::draw_mic(renderer, cx, cy, false, color),
        SystemAlertIcon::Wifi => icons::draw_wifi(renderer, cx, cy, color),
        SystemAlertIcon::Bluetooth => icons::draw_bluetooth(renderer, cx, cy, color),
        SystemAlertIcon::Download => icons::draw_check(renderer, cx, cy, 5.5, color),
    }
}

fn draw_compact_pending_approval(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    activity: &LiveActivity,
) -> Result<()> {
    let amber = rgba(255, 184, 56, 0.96);
    let cy = body.y + body.h * 0.5;
    icons::draw_agent_blob(renderer, body.x + 24.0, cy, 10.0, activity.source, activity.state, state.live_anim_phase, tokens.accent)?;
    let text_x = body.x + 43.0;
    let text_w = (body.w - 198.0).max(80.0);
    let pending = state.pending_approval_count(None);
    let native = activity.actions.iter().any(|action| action.id == "open_codex");
    let title = if pending > 1 {
        format!("{} · {pending} pending approvals", activity.source.label())
    } else if native {
        format!("{} · Review request", activity.source.label())
    } else if activity.actions.is_empty() {
        format!("{} · Sending decision", activity.source.label())
    } else {
        format!("{} · Approval required", activity.source.label())
    };
    renderer.draw_text(&title, &renderer.font_small,
        RectF::new(text_x, body.y + 5.0, text_w, 17.0), amber, TextAlign::LeftCenter)?;
    renderer.draw_text(activity.detail.as_deref().unwrap_or("Review the pending request"), &renderer.font_micro,
        RectF::new(text_x, body.y + 23.0, text_w, 17.0), tokens.text_primary, TextAlign::LeftCenter)?;
    // Do not expose action hit regions until the expanded-width banner is visible.
    if body.w < 320.0 { return Ok(()); }
    if native {
        let rect = RectF::new(body.x + body.w - 146.0, cy - 13.0, 118.0, 26.0);
        let hovered = state.mouse_pos.is_some_and(|(x, y)| rect.contains(x, y));
        let mut fill = amber;
        fill.a = if hovered { 0.35 } else { 0.16 };
        renderer.draw_rounded_card(rect, 8.0, fill, Some(amber))?;
        renderer.draw_text("Open Codex", &renderer.font_micro, rect, tokens.text_primary, TextAlign::Center)?;
        state.hit_regions.push(HitRegion { rect, action: HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&activity.id, "open_codex")) });
    }
    for (label, offset, color) in [("Allow", 146.0, rgba(68, 219, 138, 0.94)), ("Deny", 84.0, rgba(245, 92, 92, 0.92))] {
        let Some(action) = activity.actions.iter().find(|action| action.label == label) else { continue; };
        let rect = RectF::new(body.x + body.w - offset, cy - 13.0, 56.0, 26.0);
        let hovered = state.mouse_pos.is_some_and(|(x, y)| rect.contains(x, y));
        let mut fill = color;
        fill.a = if hovered { 0.35 } else { 0.16 };
        renderer.draw_rounded_card(rect, 8.0, fill, Some(color))?;
        renderer.draw_text(label, &renderer.font_micro, rect, tokens.text_primary, TextAlign::Center)?;
        state.hit_regions.push(HitRegion { rect, action: HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&activity.id, &action.id)) });
    }
    draw_agent_notch_pin(renderer, state, tokens, RectF::new(body.x + body.w - 26.0, body.y, 22.0, body.h))?;
    Ok(())
}

fn draw_compact_live_event_banner(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    event: &LiveEvent,
) -> Result<()> {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(event.started).as_secs_f32();
    let enter = (elapsed / 0.22).clamp(0.0, 1.0);
    let alpha = enter * ((body.w - 140.0) / 80.0).clamp(0.0, 1.0);
    let bt = tokens.with_alpha(alpha);
    let accent = if event.system_icon.is_some() {
        bt.accent
    } else {
        event.source.mascot_color(bt.accent)
    };
    let semantic = match event.state {
        LiveItemState::Waiting => rgba(255, 184, 56, alpha),
        LiveItemState::Done => rgba(68, 219, 138, alpha),
        LiveItemState::Error => rgba(245, 92, 92, alpha),
        LiveItemState::Working | LiveItemState::Info => accent,
    };

    renderer.push_clip(body);

    let cx = body.x + 24.0;
    let cy = body.y + body.h * 0.5;
    let pulse = 0.5 + 0.5 * (state.live_anim_phase * 1.6).sin();
    let mut glow_in = semantic;
    glow_in.a = alpha * if event.state == LiveItemState::Waiting {
        0.24 + pulse * 0.18
    } else {
        0.20
    };
    let mut glow_out = semantic;
    glow_out.a = 0.0;
    renderer.draw_radial_glow(cx, cy, 44.0, 24.0, glow_in, glow_out)?;

    if let Some(sys_icon) = event.system_icon {
        draw_system_alert_icon(renderer, sys_icon, cx, cy, semantic)?;
    } else {
        icons::draw_agent_blob(
            renderer,
            cx,
            cy,
            9.5,
            event.source,
            event.state,
            state.live_anim_phase,
            bt.accent,
        )?;
    }

    let show_close = state.is_compact_hovered() || event.sticky;
    let agent_pin = event.source.is_agent() && matches!(event.state, LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error);
    let pin_width = if agent_pin { 24.0 } else { 0.0 };
    if agent_pin {
        draw_agent_notch_pin(renderer, state, tokens, RectF::new(body.x + body.w - 30.0, body.y, 24.0, body.h))?;
    }
    let right_pad = if show_close { 34.0 + pin_width } else { 14.0 + pin_width };
    let text_x = cx + 18.0;
    let text_w = (body.x + body.w - right_pad - text_x).max(80.0);

    if let Some(detail) = &event.detail {
        renderer.draw_text(
            &event.title,
            &renderer.font_small,
            RectF::new(text_x, body.y + 5.0, text_w, 16.0),
            bt.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            detail,
            &renderer.font_micro,
            RectF::new(text_x, body.y + 21.0, text_w, 15.0),
            semantic,
            TextAlign::LeftCenter,
        )?;
    } else {
        renderer.draw_text(
            &event.title,
            &renderer.font_small,
            RectF::new(text_x, body.y + (body.h - 18.0) * 0.5, text_w, 18.0),
            bt.text_primary,
            TextAlign::LeftCenter,
        )?;
    }

    if show_close {
        let close_rect = RectF::new(body.x + body.w - 28.0 - pin_width, cy - 10.0, 20.0, 20.0);
        let hovered = state
            .mouse_pos
            .is_some_and(|(hx, hy)| close_rect.contains(hx, hy));
        if hovered {
            renderer.draw_rounded_card(
                close_rect,
                10.0,
                rgba(255, 255, 255, 0.14 * alpha),
                None,
            )?;
        }
        icons::draw_close_x(
            renderer,
            close_rect.x + close_rect.w * 0.5,
            close_rect.y + close_rect.h * 0.5,
            3.8,
            if hovered { bt.text_primary } else { bt.text_muted },
        )?;
        state.hit_regions.push(HitRegion {
            rect: close_rect,
            action: HitAction::DismissLiveEvent,
        });
    }

    // Bottom hairline progress / auto-dismiss bar
    if let Some(frac) = event.progress.or_else(|| event.remaining_frac(now)) {
        let bar_w = (body.w - 36.0) * frac.clamp(0.0, 1.0);
        if bar_w > 2.0 {
            let mut bar_col = semantic;
            bar_col.a = alpha * 0.70;
            renderer.draw_rounded_card(
                RectF::new(body.x + 18.0, body.y + body.h - 3.5, bar_w, 2.0),
                1.0,
                bar_col,
                None,
            )?;
        }
    }

    renderer.pop_clip();
    Ok(())
}

fn draw_compact_live_activity(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    row: RectF,
    activity: &LiveActivity,
) -> Result<()> {
    let accent = activity.source.mascot_color(tokens.accent);
    let semantic = match activity.state {
        LiveItemState::Waiting => rgba(255, 184, 56, 0.96),
        LiveItemState::Done => rgba(68, 219, 138, 0.96),
        LiveItemState::Error => rgba(245, 92, 92, 0.96),
        LiveItemState::Working | LiveItemState::Info => accent,
    };

    let cx = row.x + 22.0;
    let cy = row.y + row.h * 0.5;
    let pulse = 0.5 + 0.5 * (state.live_anim_phase * 1.6).sin();
    let mut glow_in = semantic;
    glow_in.a = if activity.state == LiveItemState::Waiting {
        0.24 + pulse * 0.16
    } else {
        0.20
    };
    let mut glow_out = semantic;
    glow_out.a = 0.0;
    renderer.draw_radial_glow(cx, cy, 42.0, 24.0, glow_in, glow_out)?;

    icons::draw_agent_blob(
        renderer,
        cx,
        cy,
        9.0,
        activity.source,
        activity.state,
        state.live_anim_phase,
        tokens.accent,
    )?;

    let elapsed = format_elapsed_short(Instant::now().saturating_duration_since(activity.started).as_secs());
    let row = if activity.source.is_agent() && matches!(activity.state, LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error) {
        let pin = RectF::new(row.x + row.w - 26.0, row.y, 24.0, row.h);
        draw_agent_notch_pin(renderer, state, tokens, pin)?;
        RectF::new(row.x, row.y, row.w - 26.0, row.h)
    } else {
        row
    };
    let right_w = 46.0;
    let text_x = cx + 17.0;
    let text_w = (row.x + row.w - right_w - 6.0 - text_x).max(60.0);

    let subtitle = activity.detail.as_deref().unwrap_or(match activity.state {
        LiveItemState::Working => "Working…",
        LiveItemState::Waiting => "Needs input",
        LiveItemState::Done => "Done",
        LiveItemState::Error => "Error",
        LiveItemState::Info => "Active",
    });

    renderer.draw_text(
        &activity.title,
        &renderer.font_small,
        RectF::new(text_x, row.y + 4.5, text_w, 16.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        subtitle,
        &renderer.font_micro,
        RectF::new(text_x, row.y + 20.0, text_w, 15.0),
        semantic,
        TextAlign::LeftCenter,
    )?;

    renderer.draw_text(
        &elapsed,
        &renderer.font_mono,
        RectF::new(row.x + row.w - right_w - 6.0, row.y, right_w, row.h),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    if let Some(progress) = activity.progress {
        let track_w = (row.w - 32.0).max(20.0);
        let bar_w = track_w * progress.clamp(0.0, 1.0);
        let bar_y = row.y + row.h - 3.5;
        renderer.draw_rounded_card(
            RectF::new(row.x + 16.0, bar_y, track_w, 2.0),
            1.0,
            rgba(255, 255, 255, 0.12),
            None,
        )?;
        if bar_w > 2.0 {
            renderer.draw_rounded_card(
                RectF::new(row.x + 16.0, bar_y, bar_w, 2.0),
                1.0,
                semantic,
                None,
            )?;
        }
    }

    Ok(())
}

fn draw_compact_battery_banner(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
    banner: BatteryBannerKind,
) -> Result<()> {
    let now = Instant::now();
    let elapsed = state
        .battery_banner_started
        .map(|s| now.saturating_duration_since(s).as_secs_f32())
        .unwrap_or(0.3);
    let remaining = state
        .battery_banner_until
        .map(|u| u.saturating_duration_since(now).as_secs_f32())
        .unwrap_or(1.0);

    let in_t = (elapsed / 0.24).clamp(0.0, 1.0);
    let out_t = (remaining / 0.30).clamp(0.0, 1.0);
    let width_t = ((body.w - 172.0) / 56.0).clamp(0.0, 1.0);
    let alpha = (in_t * out_t * width_t).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return Ok(());
    }

    let bt = tokens.with_alpha(alpha);
    let pulse = 0.5 + 0.5 * state.battery_anim_phase.sin();
    let sweep = {
        let t = (elapsed / 0.55).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    };

    let (mut semantic, title, subtitle, pct, is_critical, fill_ratio) = match banner {
        BatteryBannerKind::PluggedIn { pct } => (
            rgba(52, 211, 153, alpha),
            "Charging",
            "Plugged in".to_string(),
            pct,
            false,
            (pct as f32 / 100.0) * sweep,
        ),
        BatteryBannerKind::Unplugged { pct } => {
            let sub = if state.live.power.remaining_text.is_empty() {
                "Running on battery".to_string()
            } else {
                state.live.power.remaining_text.clone()
            };
            let target = pct as f32 / 100.0;
            let settle = target + (1.0 - sweep) * (1.0 - target).min(0.18);
            (
                rgba(245, 180, 75, alpha),
                "On Battery",
                sub,
                pct,
                false,
                settle,
            )
        }
        BatteryBannerKind::LowBattery { pct, threshold } => {
            if threshold <= 10 {
                let sub = if threshold <= 5 {
                    "Plug in immediately"
                } else {
                    "Plug in now"
                };
                (
                    rgba(248, 113, 113, alpha),
                    "Critical Battery",
                    sub.to_string(),
                    pct,
                    true,
                    pct as f32 / 100.0,
                )
            } else {
                (
                    rgba(251, 191, 36, alpha),
                    "Low Battery",
                    "Plug in soon".to_string(),
                    pct,
                    false,
                    pct as f32 / 100.0,
                )
            }
        }
        BatteryBannerKind::FullyCharged => (
            rgba(52, 211, 153, alpha),
            "Fully Charged",
            "Battery at 100%".to_string(),
            100,
            false,
            sweep,
        ),
    };

    // Localized internal semantic glow (keeps OLED outer edges pure #000000)
    let mut glow_in = semantic;
    glow_in.a = (if is_critical {
        0.22 + 0.14 * pulse
    } else {
        0.18 + 0.06 * pulse
    }) * alpha;
    let mut glow_out = semantic;
    glow_out.a = 0.0;
    renderer.draw_radial_glow(
        body.x + 26.0,
        body.y + body.h * 0.55,
        82.0,
        body.h * 0.78,
        glow_in,
        glow_out,
    )?;

    // Left semantic icon squircle
    let badge = RectF::new(body.x + 10.0, body.y + (body.h - 24.0) * 0.5, 24.0, 24.0);
    let mut badge_bg = semantic;
    badge_bg.a = (if is_critical { 0.22 + 0.10 * pulse } else { 0.18 }) * alpha;
    let mut badge_rim = semantic;
    badge_rim.a = 0.44 * alpha;
    renderer.draw_rounded_card(badge, 7.5, badge_bg, Some(badge_rim))?;

    let b_cx = badge.x + badge.w * 0.5;
    let b_cy = badge.y + badge.h * 0.5;
    match banner {
        BatteryBannerKind::PluggedIn { .. } => {
            let icon_scale = 0.78 + 0.06 * pulse;
            let prev = renderer.push_scale_at(icon_scale, b_cx, b_cy);
            icons::draw_bolt(renderer, b_cx, b_cy, semantic)?;
            renderer.restore_transform(prev);
        }
        BatteryBannerKind::FullyCharged => {
            icons::draw_check(renderer, b_cx, b_cy, 1.05, semantic)?;
        }
        BatteryBannerKind::LowBattery { .. } => {
            let icon_scale = if is_critical { 0.94 + 0.10 * pulse } else { 1.0 };
            let prev = renderer.push_scale_at(icon_scale, b_cx, b_cy);
            renderer.draw_rounded_card(
                RectF::new(b_cx - 1.1, b_cy - 5.2, 2.2, 6.2),
                1.1,
                semantic,
                None,
            )?;
            renderer.draw_rounded_card(
                RectF::new(b_cx - 1.1, b_cy + 2.6, 2.2, 2.2),
                1.1,
                semantic,
                None,
            )?;
            renderer.restore_transform(prev);
        }
        BatteryBannerKind::Unplugged { .. } => {
            renderer.draw_rounded_card(
                RectF::new(b_cx - 4.2, b_cy - 1.1, 8.4, 2.2),
                1.1,
                semantic,
                None,
            )?;
        }
    }

    // Right animated hero battery capsule + percentage
    let bat_w = 28.0;
    let bat_h = 12.5;
    let bat_x = body.x + body.w - 11.0 - bat_w - 2.0;
    let bat_y = body.y + (body.h - bat_h) * 0.5;
    if is_critical {
        semantic.a = (0.72 + 0.28 * pulse) * alpha;
    } else if matches!(banner, BatteryBannerKind::PluggedIn { .. }) {
        semantic.a = (0.85 + 0.15 * pulse) * alpha;
    }
    draw_minimal_battery(
        renderer,
        RectF::new(bat_x, bat_y, bat_w, bat_h),
        fill_ratio,
        semantic,
        bt.text_primary,
    )?;

    let pct_str = format!("{}%", pct);
    let pct_w = 38.0;
    let pct_x = bat_x - 6.0 - pct_w;
    renderer.draw_text(
        &pct_str,
        &renderer.font_label,
        RectF::new(pct_x, body.y - 0.6, pct_w, body.h),
        semantic,
        TextAlign::RightCenter,
    )?;

    // Center-left title & subtitle
    let text_x = badge.x + badge.w + 8.0;
    let text_w = (pct_x - 4.0 - text_x).max(60.0);
    renderer.draw_text(
        title,
        &renderer.font_label,
        RectF::new(text_x, body.y + 4.5, text_w, 15.0),
        bt.text_primary,
        TextAlign::LeftCenter,
    )?;
    let sub_col = match banner {
        BatteryBannerKind::Unplugged { .. } => bt.text_muted,
        _ => semantic,
    };
    renderer.draw_text(
        &subtitle,
        &renderer.font_micro,
        RectF::new(text_x, body.y + 19.5, text_w, 13.0),
        sub_col,
        TextAlign::LeftCenter,
    )?;

    Ok(())
}

fn draw_compact_media_inner(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    shared_art: bool,
) -> Result<()> {
    let mt = *tokens;
    let ambient_tint = renderer.cached_art_glow.unwrap_or(mt.accent);

    let art_rect = RectF::new(body.x + 8.0, body.y + (body.h - 26.0) * 0.5, 26.0, 26.0);
    if !shared_art {
        lyrics::draw_cover(renderer, tokens, art_rect, 6.5)?;
    }

    let has_lyrics = state.has_synced_lyrics();
    let lyrics_active = state.lyrics_mode && has_lyrics;
    let show_lyrics_btn = has_lyrics || state.is_lyrics_sticky();

    // Right-side controls: [Lyrics?] [Prev] [Play/Pause] [Next] [Equalizer]
    let bars_x = body.x + body.w - 29.0;
    let btn_y = body.y + (body.h - 22.0) * 0.5;
    let next_rect = RectF::new(bars_x - 27.0, btn_y, 22.0, 22.0);
    let pp_rect = RectF::new(next_rect.x - 26.0, body.y + (body.h - 24.0) * 0.5, 24.0, 24.0);
    let prev_rect = RectF::new(pp_rect.x - 24.0, btn_y, 22.0, 22.0);

    draw_compact_btn_bg(renderer, state, &mt, prev_rect, false, HitAction::MediaPrev)?;
    icons::draw_skip(
        renderer,
        prev_rect.x + prev_rect.w * 0.5,
        prev_rect.y + prev_rect.h * 0.5,
        false,
        lerp_color(
            mt.text_secondary,
            mt.text_primary,
            state.hover_t(HitAction::MediaPrev),
        ),
    )?;

    draw_compact_btn_bg(renderer, state, &mt, pp_rect, false, HitAction::MediaPlayPause)?;
    if state.live.media.playing {
        icons::draw_pause(
            renderer,
            pp_rect.x + pp_rect.w * 0.5,
            pp_rect.y + pp_rect.h * 0.5,
            4.2,
            mt.text_primary,
        )?;
    } else {
        icons::draw_play(
            renderer,
            pp_rect.x + pp_rect.w * 0.5 + 0.8,
            pp_rect.y + pp_rect.h * 0.5,
            4.3,
            mt.text_primary,
        )?;
    }

    draw_compact_btn_bg(renderer, state, &mt, next_rect, false, HitAction::MediaNext)?;
    icons::draw_skip(
        renderer,
        next_rect.x + next_rect.w * 0.5,
        next_rect.y + next_rect.h * 0.5,
        true,
        lerp_color(
            mt.text_secondary,
            mt.text_primary,
            state.hover_t(HitAction::MediaNext),
        ),
    )?;

    // Optional Lyrics button when synced lyrics are available or lyrics hold is active
    let text_right_limit = if show_lyrics_btn {
        let lyr_rect = RectF::new(prev_rect.x - 26.0, btn_y, 22.0, 22.0);
        let lyr_lit = lyrics_active || state.is_lyrics_sticky();
        draw_compact_btn_bg(
            renderer,
            state,
            &mt,
            lyr_rect,
            lyr_lit,
            HitAction::ToggleLyrics,
        )?;
        icons::draw_lyrics(
            renderer,
            lyr_rect.x + lyr_rect.w * 0.5,
            lyr_rect.y + lyr_rect.h * 0.5,
            if lyr_lit {
                mt.accent
            } else {
                lerp_color(
                    mt.text_secondary,
                    mt.text_primary,
                    state.hover_t(HitAction::ToggleLyrics),
                )
            },
        )?;
        lyr_rect.x - 6.0
    } else {
        prev_rect.x - 6.0
    };

    // Track title OR live synced lyric line with smooth vertical transition
    let title_x = art_rect.x + art_rect.w + 9.0;
    let title_w = (text_right_limit - title_x).max(40.0);
    if lyrics_active {
        let lt = state.spring_lyric.value.clamp(0.0, 1.0);
        let ease = lt * lt * (3.0 - 2.0 * lt);
        let dy = (1.0 - ease) * 8.0;
        let line = state.displayed_lyric();
        let text_rect = RectF::new(title_x, body.y + 2.0, title_w, body.h - 4.0);

        if ease < 0.999 {
            if let Some(old) = state.previous_lyric.and_then(|i| state.live.lyrics.lines.get(i)) {
                let mut ink = mt.text_primary;
                ink.a *= 1.0 - ease;
                renderer.push_clip(text_rect);
                let result = renderer.draw_lyric_text(&old.text, &renderer.font_label,
                    text_rect.offset(0.0, -8.0 * ease), ink, TextAlign::LeftCenter, 0.0);
                renderer.pop_clip();
                result?;
            }
        }
        if line.is_empty() {
            // Flowing liquid wave animation for explicit `.lrc` instrumental break markers
            let pitch = 5.4;
            let bar_w = 2.4;
            let max_bars = ((title_w - 8.0) / pitch).floor().clamp(8.0, 20.0) as usize;
            let span_w = (max_bars.saturating_sub(1)) as f32 * pitch + bar_w;
            let start_x = text_rect.x + (text_rect.w - span_w) * 0.5;
            let cy = text_rect.y + text_rect.h * 0.5 + (1.0 - ease) * 4.0;
            let alpha = (0.20 + 0.80 * ease).clamp(0.0, 1.0);

            for i in 0..max_bars {
                let u = if max_bars > 1 {
                    i as f32 / (max_bars - 1) as f32
                } else {
                    0.5
                };
                let dist = (u - 0.5).abs() * 2.0;
                let arch = (std::f32::consts::PI * u).sin().clamp(0.0, 1.0).powf(0.70);
                let envelope = 0.24 + 0.76 * arch;
                let level = if state.live.media.playing {
                    let band_f = dist * 4.0;
                    let b_lo = (band_f.floor() as usize).min(4);
                    let b_hi = (b_lo + 1).min(4);
                    let frac = band_f - b_lo as f32;
                    let band_val =
                        state.wave_bars[b_lo] * (1.0 - frac) + state.wave_bars[b_hi] * frac;
                    let ripple = 0.5 + 0.5 * (state.wave_phase - dist * 4.6).sin();
                    let kick_boost = state.beat_kick * (1.0 - dist * 0.72) * 0.45;
                    ((band_val * (0.76 + 0.28 * ripple) + kick_boost) * envelope).clamp(0.10, 1.0)
                } else {
                    (0.18 * envelope).clamp(0.10, 1.0)
                };
                let bh = (2.5 + level * 16.5 * (0.65 + 0.35 * ease)).clamp(2.5, 19.0);
                let mut color = lerp_color(mt.text_secondary, ambient_tint, 0.28 + 0.72 * level);
                color.a *= alpha;
                renderer.draw_rounded_card(
                    RectF::new(start_x + i as f32 * pitch, cy - bh * 0.5, bar_w, bh),
                    bar_w * 0.5,
                    color,
                    None,
                )?;
            }
        } else {
            let mut color = lerp_color(mt.text_primary, ambient_tint, 0.14);
            color.a *= if state.previous_lyric.is_some() { ease } else { 0.18 + 0.82 * ease };

            renderer.push_clip(text_rect);
            renderer.draw_lyric_text(
                line,
                &renderer.font_label,
                text_rect.offset(0.0, dy),
                color,
                TextAlign::LeftCenter,
                ease,
            )?;
            renderer.pop_clip();
        }
    } else {
        renderer.draw_text(
            &state.live.media.title,
            &renderer.font_label,
            RectF::new(title_x, body.y, title_w, body.h),
            mt.text_primary,
            TextAlign::LeftCenter,
        )?;
    }

    // Smooth 5-bar reactive equalizer tinted with ambient track color
    let cy = body.y + body.h * 0.5;
    for i in 0..5 {
        let level = state.wave_bars[i];
        let bh = (3.0 + level * 14.0).clamp(3.0, 17.0);
        let color = if state.live.media.playing {
            let accent_mix = if i == 1 || i == 2 || i == 3 { 0.88 } else { 0.42 };
            lerp_color(mt.text_secondary, ambient_tint, accent_mix)
        } else {
            mt.text_muted
        };
        renderer.draw_rounded_card(
            RectF::new(bars_x + i as f32 * 4.3, cy - bh * 0.5, 2.3, bh),
            1.15,
            color,
            None,
        )?;
    }

    Ok(())
}

fn draw_compact_btn_bg(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    active: bool,
    action: HitAction,
) -> Result<()> {
    state.hit_regions.push(HitRegion { rect, action });
    let hover = state.hover_t(action);
    let press = state.press_t(action);
    let inset = press * 1.1;
    let draw = RectF::new(
        rect.x + inset,
        rect.y + inset,
        (rect.w - inset * 2.0).max(4.0),
        (rect.h - inset * 2.0).max(4.0),
    );
    let radius = draw.w * 0.5;
    if active {
        renderer.draw_glass_card(
            draw,
            radius,
            tokens.accent_soft_top,
            tokens.accent_soft_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    } else if hover > 0.01 || press > 0.01 {
        let mut bg = tokens.nav_pill_active_top;
        bg.a *= hover.max(press);
        renderer.draw_rounded_card(draw, radius, bg, Some(tokens.card_rim_top))?;
    }
    Ok(())
}

/// Renders the expanded unified navigation dock with gliding tab capsule and smooth transitions.
pub fn draw_expanded_shell(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    moving_cover: Option<RectF>,
) -> Result<()> {
    // Let the dock travel with the visible shell. Keep the columns below
    // at their natural widths so the lyrics never rewrap during expansion.
    let t = crate::render::smooth(0.0, 1.0, state.spring_tab.value);
    let current = state.panel_view();
    let leaving_prompt = state.previous_view.is_some_and(PanelView::is_prompt);
    let width = state.anim_w;
    let dock_alpha = if state.prompt_active() {
        0.0
    } else if leaving_prompt {
        t * crate::render::smooth(340.0, 520.0, width)
    } else {
        crate::render::smooth(340.0, 520.0, width)
    };
    if dock_alpha > 0.001 {
        let dock = RectF::new(0.0, body.y, width, body.h);
        let start = state.hit_regions.len();
        draw_navigation(renderer, state, &tokens.with_alpha(dock_alpha), dock)?;
        if dock_alpha < 0.6 {
            state.hit_regions.truncate(start);
        }
    }

    let content = if state.prompt_active() {
        body
    } else {
        content_rect(body)
    };
    let content_clip = RectF::new(content.x - 2.0, content.y - 2.0, content.w + 4.0, content.h + 4.0);
    renderer.push_clip(content_clip);
    let result = (|| {
        if let Some(old) = state.previous_view.filter(|_| t < 0.999) {
            let start = state.hit_regions.len();
            let (w, h) = state.previous_size;
            let old_x = match state.config.notch_anchor {
                crate::config::NotchAnchor::CornerLeft => body.x,
                crate::config::NotchAnchor::CornerRight => body.x + (body.w - w),
                crate::config::NotchAnchor::Edge => body.x + (body.w - w) * 0.5,
            };
            let old_body = RectF::new(old_x, body.y, w, h);
            let old_content = if old.is_prompt() {
                old_body.offset(0.0, -6.0 * t)
            } else {
                content_rect(old_body).offset(-state.tab_dir * 10.0 * t, 0.0)
            };
            renderer.fade(content, 1.0 - t, || {
                draw_view(renderer, state, tokens, old_content, old, None)
            })?;
            state.hit_regions.truncate(start);
            state.volume_slider_rect = None;
            state.mic_volume_slider_rect = None;
            state.brightness_slider_rect = None;
            state.frost_slider_rect = None;
            state.focus_wheel_rect = None;
            state.focus_hour_wheel_rect = None;
        }
        let start = state.hit_regions.len();
        let offset = 1.0 - t;
        let incoming = if state.prompt_active() {
            content.offset(0.0, 6.0 * offset)
        } else if state.settings_open || leaving_prompt {
            content.offset(0.0, 8.0 * offset)
        } else {
            content.offset(state.tab_dir * 12.0 * offset, 0.0)
        };
        renderer.fade(content, t, || {
            draw_view(renderer, state, tokens, incoming, current, moving_cover)
        })?;
        if t < 0.6 {
            state.hit_regions.truncate(start);
        } else {
            let mut index = 0;
            state.hit_regions.retain_mut(|hit| {
                index += 1;
                if index <= start {
                    return true;
                }
                if let Some(visible) = hit.rect.intersect(content) {
                    hit.rect = visible;
                    return true;
                }
                false
            });
        }
        Ok(())
    })();
    renderer.pop_clip();
    if result.is_ok() {
        draw_toast_overlay(renderer, state, tokens, body)?;
        draw_focus_toast_overlay(renderer, state, tokens, body)?;
        draw_adjustment_overlay(renderer, state, tokens, body)?;
    }
    result
}

fn draw_adjustment_overlay(renderer: &GlassRenderer, state: &AppState, tokens: &ThemeTokens, body: RectF) -> Result<()> {
    let Some(feedback) = state.active_adjustment().filter(|_| state.adjustment_overlay_visible()) else { return Ok(()); };
    let alpha = feedback.alpha(Instant::now());
    if alpha <= 0.01 { return Ok(()); }
    let bottom = 12.0 + if state.active_toast().is_some() { 36.0 } else { 0.0 }
        + if state.is_focus_banner_active() { 36.0 } else { 0.0 };
    let width = metrics::COMPACT_ADJUSTMENT_WIDTH;
    let pill = RectF::new(body.x + (body.w - width) * 0.5, body.y + body.h - 34.0 - bottom + (1.0 - alpha) * 8.0, width, 34.0);
    renderer.fade(pill, alpha, || {
        let glass = 1.0 - tokens.oled_t.clamp(0.0, 1.0);
        let top = lerp_color(rgba(14, 14, 17, 0.96), rgba(20, 24, 34, 0.94), glass);
        let bottom = lerp_color(rgba(7, 7, 10, 0.98), rgba(12, 15, 22, 0.96), glass);
        let rim = D2D1_COLOR_F { a: glass * 0.32, ..tokens.accent };
        renderer.draw_glass_card(pill, 17.0, top, bottom, rim, rgba(255, 255, 255, 0.08 * glass))?;
        draw_adjustment_meter(renderer, tokens, pill, feedback)
    })
}

fn draw_release_notice(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;

    let alpha = crate::render::smooth(0.12, 0.90, state.expand_progress);
    if alpha <= 0.005 {
        return Ok(());
    }
    let t = tokens.with_alpha(alpha);
    let x = body.x + 22.0;
    let y = body.y + 18.0;
    let w = body.w - 44.0;

    // Header: Kaze logo badge + v0.4.1 title
    let badge = RectF::new(x, y + 1.0, 40.0, 40.0);
    let logo_cx = badge.x + badge.w * 0.5;
    let logo_cy = badge.y + badge.h * 0.5;
    let mut g_in = t.accent;
    g_in.a *= 0.28;
    let mut g_out = g_in;
    g_out.a = 0.0;
    renderer.draw_radial_glow(logo_cx, logo_cy, 30.0, 26.0, g_in, g_out)?;
    if t.oled_t < 0.99 {
        renderer.draw_glass_card(badge, 11.0, t.card_top, t.card_bottom, t.card_rim_top, t.card_rim_bottom)?;
    }
    if t.oled_t > 0.01 {
        renderer.draw_rounded_card(
            badge,
            11.0,
            rgba(255, 255, 255, 0.06 * t.oled_t * alpha),
            Some(rgba(255, 255, 255, 0.14 * t.oled_t * alpha)),
        )?;
    }
    icons::draw_kaze_logo_scaled(renderer, logo_cx, logo_cy, 1.45, t.accent, state.is_christmas_window)?;

    let title_x = x + 52.0;
    renderer.draw_text(
        &format!("What’s new in Kaze v{}", crate::state::RELEASE_NOTICE_VERSION),
        &renderer.font_title,
        RectF::new(title_x, y + 1.0, w - 52.0, 22.0),
        t.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        "Live coding agents, drag-to-place, smoother controls, and fixes.",
        &renderer.font_small,
        RectF::new(title_x, y + 22.0, w - 52.0, 18.0),
        t.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Single structured feature card with 5 hairline-separated rows
    let card = RectF::new(x, y + 52.0, w, 250.0);
    if t.oled_t < 0.99 {
        renderer.draw_glass_card(card, 13.0, t.card_top, t.card_bottom, t.card_rim_top, t.card_rim_bottom)?;
    }
    if t.oled_t > 0.01 {
        renderer.draw_rounded_card(
            card,
            13.0,
            rgba(255, 255, 255, 0.036 * t.oled_t * alpha),
            Some(rgba(255, 255, 255, 0.085 * t.oled_t * alpha)),
        )?;
    }

    let rows: [(&str, &str); 5] = [
        (
            "Live coding agents",
            "Track sessions, approvals, tokens, and rate limits right inside the notch.",
        ),
        (
            "Click & hold to drag anywhere",
            "Hold the compact notch or pill to move it along the top edge or corners.",
        ),
        (
            "Toggle live agents anytime",
            "Prefer a quieter notch? Turn off live coding agents in Settings › Integrations.",
        ),
        (
            "Scrollable Controls sliders",
            "Use your scroll wheel or trackpad right over the sliders in the Controls page.",
        ),
        (
            "Bug fixes & polish",
            "Refined center snapping, animations, and fixed several bugs.",
        ),
    ];

    let row_h = card.h / rows.len() as f32;
    for (i, (heading, desc)) in rows.iter().enumerate() {
        let ry = card.y + i as f32 * row_h;
        if i > 0 {
            unsafe {
                let brush = renderer.solid_brush(rgba(255, 255, 255, 0.075 * alpha))?;
                renderer.rt.DrawLine(
                    D2D_POINT_2F { x: card.x + 34.0, y: ry },
                    D2D_POINT_2F { x: card.x + card.w - 14.0, y: ry },
                    &brush,
                    1.0,
                    None,
                );
            }
        }
        let dot_r = 3.0;
        let dot_cx = card.x + 19.0;
        let dot_cy = ry + 18.0;
        let dot_color = if i == 0 {
            t.accent
        } else {
            lerp_color(t.accent, t.text_primary, 0.35)
        };
        renderer.draw_rounded_card(
            RectF::new(dot_cx - dot_r, dot_cy - dot_r, dot_r * 2.0, dot_r * 2.0),
            dot_r,
            dot_color,
            None,
        )?;
        let tx = card.x + 34.0;
        let tw = card.w - 48.0;
        renderer.draw_text(
            heading,
            &renderer.font_label,
            RectF::new(tx, ry + 8.0, tw, 17.0),
            t.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text_wrapped(
            desc,
            &renderer.font_small,
            RectF::new(tx, ry + 26.0, tw, 22.0),
            t.text_secondary,
        )?;
    }

    // Quiet feedback note
    renderer.draw_text(
        "Even the smallest bug report or idea helps — share it anytime in Settings › Feedback.",
        &renderer.font_micro,
        RectF::new(x + 2.0, card.y + card.h + 10.0, w - 4.0, 16.0),
        t.text_muted,
        TextAlign::LeftCenter,
    )?;

    // Action buttons with tactile press feedback
    let button_h = 34.0;
    let button_y = body.y + body.h - 18.0 - button_h;
    let feedback = RectF::new(x + w - 128.0, button_y, 128.0, button_h);
    let dismiss = RectF::new(feedback.x - 108.0, button_y, 100.0, button_h);
    for (rect, action, label, primary) in [
        (dismiss, HitAction::DismissReleaseNotice, "Got it", false),
        (feedback, HitAction::ReleaseNoticeFeedback, "Send feedback", true),
    ] {
        let press = state.press_t(action);
        renderer.with_transform(
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            1.0 - press * 0.05,
            0.0,
            0.0,
            || -> Result<()> {
                renderer.draw_interactive_card(state, rect, 9.0, primary, action, &t)?;
                renderer.draw_text(label, &renderer.font_label, rect, t.text_primary, TextAlign::Center)
            },
        )?;
        if alpha >= 0.6 {
            state.hit_regions.push(HitRegion { rect, action });
        }
    }
    Ok(())
}

fn draw_update_prompt(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let alpha = crate::render::smooth(0.12, 0.9, state.expand_progress);
    if alpha <= 0.005 {
        return Ok(());
    }
    let t = tokens.with_alpha(alpha);
    let pad_x = 22.0;
    let pad_y = 20.0;
    let x = body.x + pad_x;
    let w = (body.w - pad_x * 2.0).max(120.0);

    let (title, message) = match &state.update_status {
        UpdateStatus::Available(candidate) => (
            if candidate.prerelease {
                format!("Update available · v{} (pre-release)", candidate.version)
            } else {
                format!("Update available · v{}", candidate.version)
            },
            "Kaze will download the installer, verify its checksum, close, and reopen.",
        ),
        _ => (
            "Update available".to_string(),
            "Install the latest release now or come back to it later in Settings.",
        ),
    };

    let start = state.hit_regions.len();
    let res = (|| -> Result<()> {
        // Icon badge
        let icon_r = 15.0;
        let icon_cx = x + icon_r;
        let icon_cy = body.y + pad_y + icon_r;
        renderer.draw_glass_card(
            RectF::new(x, body.y + pad_y, icon_r * 2.0, icon_r * 2.0),
            icon_r,
            t.accent_soft_top,
            t.accent_soft_bottom,
            t.accent_stroke,
            t.card_rim_bottom,
        )?;
        icons::draw_restart(renderer, icon_cx, icon_cy, t.accent)?;

        // Title & description
        let tx = x + icon_r * 2.0 + 12.0;
        let tw = (w - (icon_r * 2.0 + 12.0)).max(60.0);
        renderer.draw_text(
            &title,
            &renderer.font_title,
            RectF::new(tx, body.y + pad_y - 1.0, tw, 24.0),
            t.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text_wrapped(
            message,
            &renderer.font_body,
            RectF::new(tx, body.y + pad_y + 24.0, tw, 40.0),
            t.text_secondary,
        )?;

        // Action buttons
        let btn_h = 34.0;
        let btn_y = body.y + body.h - pad_y - btn_h;
        let install_w = 104.0;
        let later_w = 112.0;
        let install_rect = RectF::new(x + w - install_w, btn_y, install_w, btn_h);
        let later_rect = RectF::new(install_rect.x - 10.0 - later_w, btn_y, later_w, btn_h);

        state.hit_regions.push(HitRegion {
            rect: later_rect,
            action: HitAction::DismissUpdate,
        });
        renderer.draw_interactive_card(
            state,
            later_rect,
            8.0,
            false,
            HitAction::DismissUpdate,
            &t,
        )?;
        renderer.draw_text(
            "Install later",
            &renderer.font_label,
            later_rect,
            t.text_primary,
            TextAlign::Center,
        )?;

        state.hit_regions.push(HitRegion {
            rect: install_rect,
            action: HitAction::ConfirmInstallUpdate,
        });
        renderer.draw_interactive_card(
            state,
            install_rect,
            8.0,
            true,
            HitAction::ConfirmInstallUpdate,
            &t,
        )?;
        renderer.draw_text(
            "Install",
            &renderer.font_label,
            install_rect,
            t.text_primary,
            TextAlign::Center,
        )?;

        Ok(())
    })();

    if alpha < 0.6 {
        state.hit_regions.truncate(start);
    }
    res
}

/// Non-intrusive floating pill shown when a Focus Timer phase transition fires
/// while the user is already working inside another expanded tab.
fn draw_focus_toast_overlay(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let Some(banner) = state.focus_banner else {
        return Ok(());
    };
    if !state.is_focus_banner_active() {
        return Ok(());
    }
    let now = Instant::now();
    let elapsed = state
        .focus_banner_started
        .map(|s| now.saturating_duration_since(s).as_secs_f32())
        .unwrap_or(0.3);
    let remaining = state
        .focus_banner_until
        .map(|u| u.saturating_duration_since(now).as_secs_f32())
        .unwrap_or(1.0);
    let total = state
        .focus_banner_started
        .zip(state.focus_banner_until)
        .map(|(s, u)| u.saturating_duration_since(s).as_secs_f32().max(0.5))
        .unwrap_or(5.0);

    let in_t = crate::render::smooth(0.0, 0.24, elapsed);
    let out_t = crate::render::smooth(0.0, 0.28, remaining);
    let alpha = (in_t * out_t).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return Ok(());
    }
    let pulse = 0.5 + 0.5 * state.focus_banner_phase.sin();
    let slide = (1.0 - in_t) * 14.0;

    let (semantic, msg) = match banner {
        crate::state::FocusBannerKind::BreakStarted {
            elapsed_mins,
            break_mins,
            break_num,
            total_breaks,
        } => (
            rgba(251, 191, 36, alpha),
            format!("{elapsed_mins}m done  ·  Break {break_num}/{total_breaks} ({break_mins}m)"),
        ),
        crate::state::FocusBannerKind::BreakEnded {
            next_part,
            total_parts,
            segment_mins,
        } => (
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                a: alpha,
                ..tokens.accent
            },
            format!("Break over  ·  Part {next_part}/{total_parts} ({segment_mins}m)"),
        ),
        crate::state::FocusBannerKind::SessionComplete { focus_mins, .. } => (
            rgba(52, 211, 153, alpha),
            format!("Focus session complete  ·  {focus_mins}m"),
        ),
    };

    let tw = renderer.measure_text_width(&msg, &renderer.font_small);
    let pill_w = (tw + 66.0).clamp(190.0, (body.w - 40.0).max(200.0));
    let pill_h = 34.0;
    let bottom_offset = if state.active_toast().is_some() { 48.0 } else { 12.0 };
    let pill = RectF::new(
        body.x + (body.w - pill_w) * 0.5,
        body.y + body.h - pill_h - bottom_offset + slide,
        pill_w,
        pill_h,
    );

    // Click jumps straight to the Focus Timer subpage without forcing it automatically.
    state.hit_regions.push(HitRegion {
        rect: pill,
        action: HitAction::OpenFocusSubView,
    });

    let glass = (1.0 - tokens.oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let bg_top = if tokens.oled_t > 0.5 {
        rgba(14, 14, 17, 0.96 * alpha)
    } else {
        rgba(20, 24, 34, 0.94 * alpha)
    };
    let bg_bot = if tokens.oled_t > 0.5 {
        rgba(7, 7, 10, 0.98 * alpha)
    } else {
        rgba(12, 15, 22, 0.96 * alpha)
    };
    // Glass border ONLY in Liquid Glass mode — completely borderless in OLED Black.
    let mut rim = semantic;
    rim.a = alpha * (0.36 + 0.14 * pulse) * glass;
    let rim_bot = rgba(255, 255, 255, 0.08 * alpha * glass);
    renderer.draw_glass_card(pill, 17.0, bg_top, bg_bot, rim, rim_bot)?;

    let dcx = pill.x + 16.0;
    let dcy = pill.y + pill.h * 0.5;
    let mut glow_in = semantic;
    glow_in.a = alpha * (0.24 + 0.14 * pulse) * (0.55 + 0.45 * glass);
    let mut glow_out = semantic;
    glow_out.a = 0.0;
    renderer.draw_radial_glow(dcx, dcy, 14.0, 14.0, glow_in, glow_out)?;
    renderer.draw_rounded_card(
        RectF::new(dcx - 3.5, dcy - 3.5, 7.0, 7.0),
        3.5,
        semantic,
        None,
    )?;

    let bt = tokens.with_alpha(alpha);
    renderer.draw_text(
        &msg,
        &renderer.font_small,
        RectF::new(pill.x + 28.0, pill.y, pill.w - 52.0, pill.h),
        bt.text_primary,
        TextAlign::LeftCenter,
    )?;
    icons::draw_chevron_h(
        renderer,
        pill.x + pill.w - 15.0,
        dcy,
        true,
        3.1,
        bt.text_secondary,
    )?;

    // Auto-dismiss progress hairline
    let rem_frac = (remaining / total).clamp(0.0, 1.0);
    let line_w = (pill.w - 28.0) * rem_frac;
    if line_w > 2.0 {
        let mut line_col = semantic;
        line_col.a = alpha * 0.55;
        renderer.draw_rounded_card(
            RectF::new(pill.x + 14.0, pill.y + pill.h - 2.5, line_w, 1.8),
            0.9,
            line_col,
            None,
        )?;
    }

    Ok(())
}

fn draw_toast_overlay(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let (message, is_error, sys_icon, event_source, event_state) = if let Some(toast) = state.active_toast() {
        (toast.message.clone(), toast.is_error, None, None, None)
    } else if let Some(ev) = state.active_live_event() {
        // The corresponding Recent row already shows this notice and its actions.
        if state.live_event_is_visible_in_recent(ev) {
            return Ok(());
        }
        let msg = match &ev.detail {
            Some(d) => format!("{}  ·  {}", ev.title, d),
            None => ev.title.clone(),
        };
        (
            msg,
            ev.state == LiveItemState::Error,
            ev.system_icon,
            Some(ev.source),
            Some(ev.state),
        )
    } else {
        return Ok(());
    };
    let text_w = renderer.measure_text_width(&message, &renderer.font_small);
    let max_w = (body.w - 48.0).max(160.0);
    let pill_w = (text_w + 46.0).clamp(148.0, max_w);
    let pill_h = 28.0;
    let pill = RectF::new(
        body.x + (body.w - pill_w) * 0.5,
        body.y + body.h - pill_h - 10.0,
        pill_w,
        pill_h,
    );
    let glass = (1.0 - tokens.oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let mut rim = if is_error {
        tokens.danger
    } else {
        tokens.accent_stroke
    };
    rim.a *= glass;
    let bg_top = if tokens.oled_t > 0.5 {
        rgba(14, 14, 17, 0.96)
    } else {
        rgba(22, 26, 36, 0.94)
    };
    let bg_bot = if tokens.oled_t > 0.5 {
        rgba(7, 7, 10, 0.98)
    } else {
        rgba(12, 15, 22, 0.96)
    };
    renderer.draw_glass_card(pill, 14.0, bg_top, bg_bot, rim, tokens.card_rim_bottom)?;
    let leading_cx = pill.x + 16.0;
    let leading_cy = pill.y + pill.h * 0.5;
    if let Some(icon) = sys_icon {
        let icon_color = match event_state {
            Some(LiveItemState::Done) => rgba(68, 219, 138, 0.96),
            Some(LiveItemState::Error) => tokens.danger,
            _ => tokens.accent,
        };
        draw_system_alert_icon(renderer, icon, leading_cx, leading_cy, icon_color)?;
        renderer.draw_text(
            &message,
            &renderer.font_small,
            RectF::new(pill.x + 30.0, pill.y, pill.w - 40.0, pill.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )
    } else if let (Some(src), Some(st)) = (event_source, event_state) {
        icons::draw_agent_blob(
            renderer,
            leading_cx,
            leading_cy,
            6.5,
            src,
            st,
            state.live_anim_phase,
            tokens.accent,
        )?;
        renderer.draw_text(
            &message,
            &renderer.font_small,
            RectF::new(pill.x + 30.0, pill.y, pill.w - 40.0, pill.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )
    } else {
        let dot_color = if is_error {
            tokens.danger
        } else {
            tokens.accent
        };
        renderer.draw_rounded_card(
            RectF::new(pill.x + 12.0, pill.y + (pill.h - 6.0) * 0.5, 6.0, 6.0),
            3.0,
            dot_color,
            None,
        )?;
        renderer.draw_text(
            &message,
            &renderer.font_small,
            RectF::new(pill.x + 24.0, pill.y, pill.w - 34.0, pill.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )
    }
}

pub(super) fn content_rect(body: RectF) -> RectF {
    RectF::new(body.x + 16.0, body.y + metrics::NAV_BAR_HEIGHT + 10.0,
        body.w - 32.0, body.h - metrics::NAV_BAR_HEIGHT - 22.0)
}

fn draw_view(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    view: PanelView,
    moving_cover: Option<RectF>,
) -> Result<()> {
    let tab = match view {
        PanelView::UpdatePrompt => {
            return draw_update_prompt(renderer, state, tokens, content);
        }
        PanelView::ReleaseNotice => return draw_release_notice(renderer, state, tokens, content),
        PanelView::Settings(section) => {
            return settings::draw_settings_view(renderer, state, tokens, content, section);
        }
        PanelView::Lyrics(layout) => return lyrics::draw_lyrics_tab(renderer, state, tokens, content, layout, moving_cover),
        PanelView::ControlsPicker(which) => {
            return controls::draw_picker_view(renderer, state, tokens, content, which, true);
        }
        PanelView::FocusTimer => {
            return focus::draw_focus_subview(renderer, state, tokens, content, true);
        }
        PanelView::Tab(tab) => tab,
    };
    match tab {
        TabId::Controls => controls::draw_controls_tab(renderer, state, tokens, content)?,
        TabId::Lyrics => unreachable!("lyrics layout is part of the view"),
        TabId::Power => power::draw_power_tab(renderer, state, tokens, content)?,
        TabId::Stats => stats::draw_stats_tab(renderer, state, tokens, content)?,
        TabId::Clipboard => clipboard::draw_clipboard_tab(renderer, state, tokens, content)?,
        TabId::Today => today::draw_today_tab(renderer, state, tokens, content)?,
        TabId::Apps => apps::draw_apps_tab(renderer, state, tokens, content)?,
        TabId::Wallpaper => wallpaper::draw_wallpaper_tab(renderer, state, tokens, content)?,
        TabId::Shelf => shelf::draw_shelf_tab(renderer, state, tokens, content)?,
    }
    Ok(())
}

fn draw_navigation(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let dock_y = body.y + 8.0;
    let dock_h = 31.0;
    let left_pad = 12.0;

    // Right utility capsule (Settings + Collapse)
    let util_w = 60.0;
    let util_rect = RectF::new(body.x + body.w - left_pad - util_w, dock_y, util_w, dock_h);
    renderer.draw_rounded_card(util_rect, 10.5, tokens.nav_dock_bg, Some(tokens.nav_dock_rim))?;

    let settings_rect = RectF::new(util_rect.x + 2.5, dock_y + 2.5, 26.0, dock_h - 5.0);
    let collapse_rect = RectF::new(util_rect.x + 31.5, dock_y + 2.5, 26.0, dock_h - 5.0);

    state.hit_regions.push(HitRegion {
        rect: settings_rect,
        action: HitAction::ToggleSettings,
    });
    state.hit_regions.push(HitRegion {
        rect: collapse_rect,
        action: HitAction::Collapse,
    });

    let settings_t = state.spring_settings.value.clamp(0.0, 1.0);
    let settings_hover = state.hover_t(HitAction::ToggleSettings);
    let settings_press = state.press_t(HitAction::ToggleSettings);
    if settings_t > 0.01 || settings_hover > 0.01 {
        let inset = settings_press;
        let pressed_rect = RectF::new(
            settings_rect.x + inset,
            settings_rect.y + inset,
            settings_rect.w - inset * 2.0,
            settings_rect.h - inset * 2.0,
        );
        let ft = lerp_color(
            lerp_color(
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
                tokens.card_hover_top,
                settings_hover,
            ),
            tokens.accent_soft_top,
            settings_t,
        );
        let fb = lerp_color(
            lerp_color(
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
                tokens.card_hover_bottom,
                settings_hover,
            ),
            tokens.accent_soft_bottom,
            settings_t,
        );
        let rt = lerp_color(tokens.card_rim_top, tokens.accent_stroke, settings_t);
        renderer.draw_glass_card(pressed_rect, 8.0, ft, fb, rt, tokens.card_rim_bottom)?;
    }
    if state.is_christmas_window {
        icons::draw_kaze_christmas_logo(
            renderer,
            settings_rect.x + settings_rect.w * 0.5,
            settings_rect.y + settings_rect.h * 0.5,
            lerp_color(
                lerp_color(tokens.text_secondary, tokens.text_primary, settings_hover),
                tokens.accent,
                settings_t,
            ),
        )?;
    } else {
        icons::draw_kaze_logo(
            renderer,
            settings_rect.x + settings_rect.w * 0.5,
            settings_rect.y + settings_rect.h * 0.5,
            lerp_color(
                lerp_color(tokens.text_secondary, tokens.text_primary, settings_hover),
                tokens.accent,
                settings_t,
            ),
        )?;
    }
    let settings_badge = if state.feedback_store.has_unread_reply() {
        Some(tokens.danger)
    } else if matches!(state.update_status, UpdateStatus::Available(_)) {
        Some(tokens.text_primary)
    } else {
        None
    };
    if let Some(badge_color) = settings_badge {
        renderer.draw_rounded_card(
            RectF::new(settings_rect.x + settings_rect.w - 8.5, settings_rect.y + 3.5, 6.0, 6.0),
            3.0,
            badge_color,
            None,
        )?;
    }

    let col_hover = state.hover_t(HitAction::Collapse);
    let col_press = state.press_t(HitAction::Collapse);
    if col_hover > 0.01 {
        let inset = col_press * 1.0;
        let cr = RectF::new(
            collapse_rect.x + inset,
            collapse_rect.y + inset,
            collapse_rect.w - inset * 2.0,
            collapse_rect.h - inset * 2.0,
        );
        renderer.draw_glass_card(
            cr,
            8.0,
            lerp_color(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, tokens.card_hover_top, col_hover),
            lerp_color(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, tokens.card_hover_bottom, col_hover),
            lerp_color(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, tokens.card_rim_top, col_hover),
            tokens.card_rim_bottom,
        )?;
    }
    draw_chevron_up(
        renderer,
        collapse_rect.x + collapse_rect.w * 0.5,
        collapse_rect.y + collapse_rect.h * 0.5,
        4.1,
        lerp_color(tokens.text_secondary, tokens.text_primary, col_hover),
    )?;

    // Unified horizontal glass tab dock
    let dock_rect = RectF::new(
        body.x + left_pad,
        dock_y,
        (util_rect.x - 8.0) - (body.x + left_pad),
        dock_h,
    );
    renderer.draw_rounded_card(dock_rect, 10.5, tokens.nav_dock_bg, Some(tokens.nav_dock_rim))?;

    let inner_pad = 3.0;
    let nav_y = dock_rect.y + 2.5;
    let nav_h = dock_h - 5.0;
    let available_w = (dock_rect.w - inner_pad * 2.0).max(120.0);
    let gap = 3.0;
    let lyrics_progress = state.lyrics_tab_progress();
    // Make room for the label before it fades in.
    let lyrics_opacity = crate::render::smooth(0.55, 0.95, lyrics_progress);
    let tabs = TabId::ALL.map(|tab| {
        let ideal_w = (tab.label().len() as f32 * 6.3 + 20.0).max(46.0);
        let presence = if tab == TabId::Lyrics {
            lyrics_progress
        } else {
            1.0
        };
        (tab, ideal_w, presence)
    });
    let total_ideal = tabs
        .iter()
        .map(|&(_, width, presence)| width * presence)
        .sum::<f32>();
    let total_gap = gap * (tabs.iter().map(|&(_, _, presence)| presence).sum::<f32>() - 1.0);
    let scale = ((available_w - total_gap) / total_ideal).min(1.0);

    let mut tab_rects = Vec::with_capacity(tabs.len());
    let mut cur_x = dock_rect.x + inner_pad;
    for (tab, ideal_w, presence) in tabs {
        if presence == 0.0 {
            continue;
        }
        let tab_w = (ideal_w * scale).max(40.0) * presence;
        let tab_rect = RectF::new(cur_x, nav_y, tab_w, nav_h);
        let opacity = if tab == TabId::Lyrics {
            lyrics_opacity
        } else {
            1.0
        };
        tab_rects.push((tab, tab_rect, opacity));
        cur_x += tab_w + gap * presence;

        if tab != TabId::Lyrics || (state.lyrics_tab_visible() && opacity > 0.15) {
            state.hit_regions.push(HitRegion {
                rect: tab_rect,
                action: HitAction::SelectTab(tab),
            });
        }

        if tab == state.active_tab {
            let rel_x = tab_rect.x - body.x;
            state.tab_pill_target = Some((rel_x, tab_rect.w));
            if !state.tab_pill_init {
                state.tab_pill.set(rel_x, rel_x + tab_rect.w);
                state.tab_pill_init = true;
            }
        }

        let is_active = !state.settings_open && state.active_tab == tab;
        let hover_t = state.hover_t(HitAction::SelectTab(tab));
        if !is_active && hover_t > 0.01 {
            let mut hc = tokens.nav_pill_hover;
            hc.a *= hover_t * opacity;
            renderer.draw_rounded_card(tab_rect, 8.0, hc, None)?;
        }
    }

    // Draw the gliding stretchy active tab pill inside the dock
    let pill_alpha = (1.0 - settings_t).clamp(0.0, 1.0);
    if state.tab_pill_init && pill_alpha > 0.01 {
        let pt = tokens.with_alpha(pill_alpha);
        let (ps, pe) = state.tab_pill.span();
        let pill_rect = RectF::new(
            body.x + ps,
            nav_y,
            (pe - ps).max(30.0),
            nav_h,
        );
        renderer.draw_selection_pill(pill_rect, &pt)?;
    }

    // Tab labels
    for (tab, tab_rect, opacity) in tab_rects {
        if opacity == 0.0 {
            continue;
        }
        let is_active = !state.settings_open && state.active_tab == tab;
        let hover_t = state.hover_t(HitAction::SelectTab(tab));
        let mut text_color = if is_active {
            tokens.text_primary
        } else {
            lerp_color(tokens.text_muted, tokens.text_secondary, hover_t)
        };
        text_color.a *= opacity;
        renderer.draw_text(
            tab.label(),
            &renderer.font_small,
            tab_rect,
            text_color,
            TextAlign::Center,
        )?;
    }

    // Faded specular hairline separator under the navigation dock
    unsafe {
        let edge = D2D1_COLOR_F {
            r: tokens.card_rim_top.r,
            g: tokens.card_rim_top.g,
            b: tokens.card_rim_top.b,
            a: 0.0,
        };
        let mut mid = tokens.card_rim_top;
        mid.a *= 0.65;
        let x0 = body.x + 14.0;
        let x1 = body.x + body.w - 14.0;
        if let Ok(sep_brush) = renderer.horizontal_fade_brush(x0, x1, edge, mid) {
            let y = body.y + metrics::NAV_BAR_HEIGHT;
            renderer.rt.DrawLine(
                D2D_POINT_2F { x: x0, y },
                D2D_POINT_2F { x: x1, y },
                &sep_brush,
                1.0,
                None,
            );
        }
    }
    Ok(())
}

/// Computes up to 5 iOS-style vertical page indicator dots `(page_idx, radius, alpha)`.
/// When more than 5 pages exist, the window slides around `active_idx` and tapers/fades edge dots.
fn compact_page_dots(count: usize, active_idx: usize) -> Vec<(usize, f32, f32)> {
    const MAX_DOTS: usize = 5;
    if count == 0 {
        return Vec::new();
    }
    let active = active_idx.min(count - 1);
    if count <= MAX_DOTS {
        let base_r = if count <= 3 { 1.55 } else { 1.35 };
        let active_r = if count <= 3 { 1.90 } else { 1.72 };
        return (0..count)
            .map(|i| {
                if i == active {
                    (i, active_r, 0.94)
                } else {
                    (i, base_r, 0.34)
                }
            })
            .collect();
    }
    let start = active.saturating_sub(2).min(count - MAX_DOTS);
    let end = start + MAX_DOTS;
    let more_above = start > 0;
    let more_below = end < count;
    (start..end)
        .map(|i| {
            if i == active {
                (i, 1.75, 0.94)
            } else if (i == start && more_above) || (i == end - 1 && more_below) {
                (i, 0.95, 0.20)
            } else if (i == start + 1 && more_above) || (i == end - 2 && more_below) {
                (i, 1.16, 0.28)
            } else {
                (i, 1.35, 0.36)
            }
        })
        .collect()
}

/// Renders the minimal S10-style circular corner punch-hole with a hairline battery ring.
fn draw_corner_punch_hole(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
    draw_background: bool,
) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_SIZE_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
        D2D1_SWEEP_DIRECTION_CLOCKWISE,
    };

    let d = body.w.min(body.h).max(16.0);
    let cx = body.x + body.w * 0.5;
    let cy = body.y + body.h * 0.5;
    let outer_r = (d * 0.5 - 0.5).max(6.0);
    let stroke = metrics::PUNCH_HOLE_RING_STROKE;
    let r = outer_r - metrics::PUNCH_HOLE_RING_INSET - stroke * 0.5;
    let oled = tokens.oled_t.clamp(0.0, 1.0);
    let glass = 1.0 - oled;

    // For the S10 punch-hole, when Windows.UI.Composition is active its GPU blur
    // already fills the exact circular silhouette, so skip drawing an opaque disk over it.
    let draw_bg = draw_background && !renderer.is_composited_glass();
    unsafe {
        if draw_bg {
            // Pure anti-aliased Direct2D circular shell (no jagged 1-bit GDI region mask).
            let bg_col = lerp_color(rgba(0, 0, 0, 1.0), rgba(16, 19, 27, 0.90), glass);
            let bg_brush = renderer.solid_brush(bg_col)?;
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: outer_r,
                    radiusY: outer_r,
                },
                &bg_brush,
            );
            if glass > 0.05 {
                let rim_brush = renderer.solid_brush(rgba(255, 255, 255, 0.14 * glass))?;
                renderer.rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: outer_r - 0.4,
                        radiusY: outer_r - 0.4,
                    },
                    &rim_brush,
                    0.8,
                    None,
                );
            }
        }

        let power = &state.live.power;
        let ring_col = if power.has_battery {
            let mut c = battery_accent_color(power.percent, power.ac_online, power.charging);
            c.a *= 1.0 - oled * 0.22;
            c
        } else {
            let mut c = tokens.accent;
            c.a *= 0.82 * (1.0 - oled * 0.22);
            c
        };
        let track_a = if oled > 0.5 { 0.14 } else { 0.18 };
        let track_brush = renderer.solid_brush(rgba(255, 255, 255, track_a))?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &track_brush,
            stroke,
            Some(&renderer.round_stroke),
        );

        let pct = if power.has_battery {
            (power.percent as f32 / 100.0).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if pct >= 0.995 {
            let fg_brush = renderer.solid_brush(ring_col)?;
            renderer.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: r,
                    radiusY: r,
                },
                &fg_brush,
                stroke,
                Some(&renderer.round_stroke),
            );
        } else if pct > 0.01 {
            let start_ang = -std::f32::consts::FRAC_PI_2;
            let end_ang = start_ang + pct * std::f32::consts::TAU;
            let sx = cx + r * start_ang.cos();
            let sy = cy + r * start_ang.sin();
            let ex = cx + r * end_ang.cos();
            let ey = cy + r * end_ang.sin();
            if let Ok(geom) = renderer.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(D2D_POINT_2F { x: sx, y: sy }, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: D2D_POINT_2F { x: ex, y: ey },
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if pct > 0.5 {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    if sink.Close().is_ok() {
                        let fg_brush = renderer.solid_brush(ring_col)?;
                        renderer.rt.DrawGeometry(
                            &geom,
                            &fg_brush,
                            stroke,
                            Some(&renderer.round_stroke),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

/// Match the resting smoked glass translucency while the vector silhouette is deforming.
/// Kept balanced because `tokens.shell_sheen_top/bottom` is drawn immediately over it.
pub(super) fn fluid_glass_tint(state: &AppState, tokens: &ThemeTokens) -> D2D1_COLOR_F {
    let alpha = 0.28 + state.frost_anim.clamp(0.0, 1.0) * 0.28;
    rgba(10, 12, 16, alpha * (1.0 - tokens.oled_t.clamp(0.0, 1.0)))
}

fn draw_fluid_media_glow(
    renderer: &GlassRenderer, state: &AppState, tokens: &ThemeTokens, body: RectF,
) -> Result<()> {
    if state.live.media.active && !state.is_battery_banner_active() && !state.is_focus_banner_active() {
        let color = renderer.cached_art_glow.unwrap_or(tokens.accent);
        let alpha = 0.22 + tokens.oled_t.clamp(0.0, 1.0) * 0.08;
        renderer.draw_radial_glow(
            body.x + 26.0, body.y + body.h * 0.5, (body.w * 0.45).max(80.0),
            (body.h * 0.85).max(40.0), D2D1_COLOR_F { a: alpha, ..color },
            D2D1_COLOR_F { a: 0.0, ..color },
        )?;
    }
    Ok(())
}

/// Renders the pure Direct2D fluid drag pass for hold-to-unlock glow,
/// **Mercury Surf** (Top Notch), and **Tethered Gel Droplet** (Floating Pill).
#[allow(clippy::too_many_arguments)]
pub fn draw_drag_fluid_shell(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    top_offset: f32,
    monitor_rect: windows::Win32::Foundation::RECT,
    dpi_scale: f32,
    shell_screen_x: i32,
    px_w: i32,
) -> Result<()> {
    let floating = state.effective_posture() == crate::config::Posture::FloatingPill
        || state.posture_anim > 0.55;
    let charge = state.notch_drag.charge.clamp(0.0, 1.0);
    let flash = state.notch_drag.unlock_flash.clamp(0.0, 1.0);
    let oled = tokens.oled_t.clamp(0.0, 1.0);
    let glass = 1.0 - oled;

    let shell_top = if floating {
        body.y
    } else {
        top_offset
    };

    // 1. Growing hold-to-unlock glow halo around the shell perimeter (clipped below y0 in Notch mode)
    if charge > 0.01 || flash > 0.01 {
        let strength = charge.max(flash * 1.15).clamp(0.0, 1.2);
        let spread = 10.0 + 34.0 * charge + 18.0 * flash;
        let cx = body.x + body.w * 0.5;
        let cy = shell_top + body.h * 0.5;
        let mut inner = tokens.accent;
        inner.a = (0.14 + 0.34 * strength) * (0.68 + 0.32 * glass);
        let mut outer = tokens.accent;
        outer.a = 0.0;
        let draw_glow = || {
            renderer.draw_radial_glow(
                cx,
                cy,
                body.w * 0.5 + spread,
                body.h * 0.55 + spread * 0.72,
                inner,
                outer,
            )
        };
        if floating {
            draw_glow()?;
        } else {
            let clip_rect = RectF::new(
                cx - body.w * 0.5 - spread - 4.0,
                top_offset,
                body.w + (spread + 4.0) * 2.0,
                body.h + spread + 24.0,
            );
            renderer.with_clip(clip_rect, draw_glow)?;
        }
    }

    // Subtle vertical centerline cue when magnetically locked to exact monitor center
    let center_a = state.notch_drag.center_guide_alpha.value.clamp(0.0, 1.0);
    if center_a > 0.01 {
        let cx = body.x + body.w * 0.5;
        let tick_top = shell_top + body.h + 4.0;
        let tick_bot = tick_top + 22.0;
        let mut head = lerp_color(tokens.accent, rgba(255, 255, 255, 1.0), 0.35);
        head.a = center_a * if oled > 0.5 { 0.85 } else { 0.92 };
        let tail = D2D1_COLOR_F { a: 0.0, ..head };
        if let Ok(tick_brush) = renderer.vertical_gradient_brush(tick_top, tick_bot, head, tail) {
            unsafe {
                renderer.rt.DrawLine(
                    D2D_POINT_2F { x: cx, y: tick_top },
                    D2D_POINT_2F { x: cx, y: tick_bot },
                    &tick_brush,
                    1.5,
                    Some(&renderer.round_stroke),
                );
            }
        }
        // Small center tick above the pill in Floating Pill posture
        if floating && shell_top > top_offset + 2.0 {
            let cap_bot = shell_top - 2.0;
            let cap_top = (cap_bot - 6.0).max(top_offset);
            let mut cap_col = head;
            cap_col.a *= 0.72;
            if let Ok(cap_brush) = renderer.solid_brush(cap_col) {
                unsafe {
                    renderer.rt.DrawLine(
                        D2D_POINT_2F { x: cx, y: cap_top },
                        D2D_POINT_2F { x: cx, y: cap_bot },
                        &cap_brush,
                        1.5,
                        Some(&renderer.round_stroke),
                    );
                }
            }
        }
    }

    if floating {
        draw_tethered_gel_shell(
            renderer,
            state,
            tokens,
            body,
            shell_top,
            monitor_rect,
            dpi_scale,
            shell_screen_x,
            px_w,
            charge,
            flash,
        )
    } else {
        draw_mercury_surf_shell(renderer, state, tokens, body, top_offset, charge, flash)
    }
}

/// Top Notch fluid drag: liquid meniscus clinging to `y = 0` with an asymmetric
/// surfing wake stretching behind the direction of motion, shear, sag, and corner squash.
fn draw_mercury_surf_shell(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    top_offset: f32,
    charge: f32,
    flash: f32,
) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    };

    let d = &state.notch_drag;
    let oled = tokens.oled_t.clamp(0.0, 1.0);
    let glass = 1.0 - oled;
    let drag_t = if d.is_dragging() { 1.0 } else { (d.sag.value / 5.0).clamp(0.0, 1.0) };
    let raw_morph = charge.max(drag_t).clamp(0.0, 1.0);
    let morph = raw_morph * raw_morph * (3.0 - 2.0 * raw_morph);
    let squash = d.squash.value.clamp(0.0, 1.0);
    let sag = (d.sag.value + charge * 1.8 - squash * 1.5).max(0.0);
    let wake = d.wake.value.clamp(-1.0, 1.0);
    let shear = d.shear.value.clamp(-14.0, 14.0);

    // Opposite-side surfing wake: starts at 0.0 flare (exact resting notch) and smoothly melts out.
    let base_flare = 14.0 * drag_t + 10.0 * morph;
    let left_tail = base_flare + wake.max(0.0) * 68.0 + squash * 6.0;
    let right_tail = base_flare + (-wake).max(0.0) * 68.0 + squash * 6.0;
    let left_bow_tight = (-wake).max(0.0) * 4.0;
    let right_bow_tight = wake.max(0.0) * 4.0;

    let y0 = top_offset;
    let h = (body.h + sag + flash * 1.5).max(16.0);
    let x_l = body.x + squash * 4.0;
    let x_r = body.x + body.w - squash * 4.0;
    let bx_l = x_l - shear + left_bow_tight;
    let bx_r = x_r - shear - right_bow_tight;
    let resting_br = 8.0_f32.min(h * 0.5);
    let fluid_br = (h * 0.44).clamp(resting_br, 16.0);
    let br = resting_br + (fluid_br - resting_br) * morph;
    let y_bot = y0 + h;

    let content_body = RectF::new(
        (bx_l + bx_r) * 0.5 - body.w * 0.5,
        y0 + sag * 0.52,
        body.w,
        body.h,
    );

    unsafe {
        let mid_x = (bx_l + bx_r) * 0.5;
        let belly_y = y_bot + wake.abs() * 2.2;
        let p_start = D2D_POINT_2F { x: x_l - left_tail, y: y0 };
        let seg1 = D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F {
                x: x_l - left_tail * 0.36,
                y: y0 + 0.5,
            },
            point2: D2D_POINT_2F {
                x: bx_l - 2.0 * morph,
                y: y0 + h * (0.5 - 0.34 * morph),
            },
            point3: D2D_POINT_2F {
                x: bx_l,
                y: y_bot - br,
            },
        };
        let seg2 = D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F { x: bx_l, y: y_bot - br * 0.42 },
            point2: D2D_POINT_2F { x: bx_l + br * 0.42, y: y_bot },
            point3: D2D_POINT_2F { x: bx_l + br, y: y_bot },
        };
        let seg3 = D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F { x: mid_x - (bx_r - bx_l) * 0.18, y: belly_y },
            point2: D2D_POINT_2F { x: mid_x + (bx_r - bx_l) * 0.18, y: belly_y },
            point3: D2D_POINT_2F { x: bx_r - br, y: y_bot },
        };
        let seg4 = D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F { x: bx_r - br * 0.42, y: y_bot },
            point2: D2D_POINT_2F { x: bx_r, y: y_bot - br * 0.42 },
            point3: D2D_POINT_2F { x: bx_r, y: y_bot - br },
        };
        let seg5 = D2D1_BEZIER_SEGMENT {
            point1: D2D_POINT_2F {
                x: bx_r + 2.0 * morph,
                y: y0 + h * (0.5 - 0.34 * morph),
            },
            point2: D2D_POINT_2F {
                x: x_r + right_tail * 0.36,
                y: y0 + 0.5,
            },
            point3: D2D_POINT_2F { x: x_r + right_tail, y: y0 },
        };

        // Closed path for solid fill flush up to top bezel (y = y0) — no white border outline.
        let fill_geom = renderer.d2d_factory.CreatePathGeometry()?;
        let fill_sink = fill_geom.Open()?;
        fill_sink.BeginFigure(p_start, D2D1_FIGURE_BEGIN_FILLED);
        fill_sink.AddBezier(&seg1);
        fill_sink.AddBezier(&seg2);
        fill_sink.AddBezier(&seg3);
        fill_sink.AddBezier(&seg4);
        fill_sink.AddBezier(&seg5);
        fill_sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        fill_sink.Close()?;

        // Exact same smoked Liquid Glass sheen, highlight band & micro-grain as the resting shell.
        // When Windows.UI.Composition is active, the real GPU-composited blur + tint already sits
        // clipped to this exact silhouette underneath, so skip double-stacking `fluid_glass_tint`.
        let fill_brush = renderer.vertical_gradient_brush(
            y0,
            y_bot,
            tokens.shell_sheen_top,
            tokens.shell_sheen_bottom,
        )?;
        if !renderer.is_composited_glass() {
            let tint = renderer.solid_brush(fluid_glass_tint(state, tokens))?;
            renderer.rt.FillGeometry(&fill_geom, &tint, None);
        }
        renderer.rt.FillGeometry(&fill_geom, &fill_brush, None);

        // Clip highlight band, grain texture, and all internal content to the exact liquid silhouette.
        let mask_geom: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
            windows::core::Interface::cast(&fill_geom)?;
        let mut params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
            contentBounds: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: (x_l - left_tail).min(bx_l) - 2.0,
                top: y0,
                right: (x_r + right_tail).max(bx_r) + 2.0,
                bottom: y_bot + 6.0,
            },
            geometricMask: std::mem::ManuallyDrop::new(Some(mask_geom)),
            maskAntialiasMode: windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
        };
        renderer.rt.PushLayer(&params, None);
        if glass > 0.005 {
            let hl_h = (h * 0.38).clamp(6.0, 140.0);
            if let Ok(hl_brush) = renderer.vertical_gradient_brush(
                y0,
                y0 + hl_h,
                tokens.shell_highlight_top,
                tokens.shell_highlight_bottom,
            ) {
                renderer.rt.FillRectangle(
                    &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                        left: (x_l - left_tail).min(bx_l) - 2.0,
                        top: y0,
                        right: (x_r + right_tail).max(bx_r) + 2.0,
                        bottom: y0 + hl_h,
                    },
                    &hl_brush,
                );
            }
            if glass > 0.15 {
                if let Some(ref grain_brush) = renderer.noise_brush {
                    renderer.rt.FillRectangle(
                        &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                            left: (x_l - left_tail).min(bx_l) - 2.0,
                            top: y0,
                            right: (x_r + right_tail).max(bx_r) + 2.0,
                            bottom: y_bot + 6.0,
                        },
                        grain_brush,
                    );
                }
            }
        }
        let res = draw_fluid_media_glow(renderer, state, tokens, content_body)
            .and_then(|_| draw_compact_notch(renderer, state, tokens, content_body, false));
        renderer.rt.PopLayer();
        std::mem::ManuallyDrop::drop(&mut params.geometricMask);

        // Preserve the idle notch's subtle optical glass side/edge reflection (Liquid Glass only,
        // open path so the top screen edge stays completely seamless with zero top outline).
        if glass > 0.005 && (tokens.rim_top.a > 0.002 || tokens.rim_outer.a > 0.002) {
            let rim_geom = renderer.d2d_factory.CreatePathGeometry()?;
            let rim_sink = rim_geom.Open()?;
            rim_sink.BeginFigure(
                p_start,
                windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
            );
            rim_sink.AddBezier(&seg1);
            rim_sink.AddBezier(&seg2);
            rim_sink.AddBezier(&seg3);
            rim_sink.AddBezier(&seg4);
            rim_sink.AddBezier(&seg5);
            rim_sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
            rim_sink.Close()?;
            let rim_brush = renderer.vertical_gradient_brush(
                y0,
                y_bot,
                tokens.rim_top,
                tokens.rim_outer,
            )?;
            renderer.rt.DrawGeometry(&rim_geom, &rim_brush, 1.0, None);
        }
        res
    }
}

/// Floating Pill fluid drag: lifted, squash-and-stretched, banked gel droplet
/// anchored to the top bezel by a whisper-thin elastic glass tether over a fading guide rail.
#[allow(clippy::too_many_arguments)]
fn draw_tethered_gel_shell(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
    shell_top: f32,
    monitor_rect: windows::Win32::Foundation::RECT,
    dpi_scale: f32,
    shell_screen_x: i32,
    px_w: i32,
    charge: f32,
    flash: f32,
) -> Result<()> {
    let d = &state.notch_drag;
    let oled = tokens.oled_t.clamp(0.0, 1.0);
    let glass = 1.0 - oled;
    let lift = d.lift.value.clamp(0.0, 1.2);
    let stretch = d.stretch.value.clamp(-1.0, 1.0);
    let angle = d.swing_angle.value.clamp(-0.14, 0.14);
    let tether_a = d.tether_alpha.value.clamp(0.0, 1.0);
    let guide_a = d.guide_alpha.value.clamp(0.0, 1.0);

    let raw_morph = charge.max(if d.is_dragging() { 1.0 } else { lift }).clamp(0.0, 1.0);
    let morph = raw_morph * raw_morph * (3.0 - 2.0 * raw_morph);
    let cx = body.x + body.w * 0.5;
    let cy = shell_top + body.h * 0.5 + lift * 2.5;
    let scale_x = 1.0 + 0.038 * lift + 0.055 * stretch.abs() + 0.04 * flash;
    let scale_y = 1.0 + 0.038 * lift - 0.035 * stretch.abs() + 0.04 * flash;
    let draw_w = body.w * scale_x;
    let draw_h = body.h * scale_y;
    let pill_rect = RectF::new(cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h);
    let resting_r = 8.0_f32.min(draw_h * 0.5);
    let radius = resting_r + (draw_h * 0.5 - resting_r).max(0.0) * morph;

    // 1. Subtle fading horizontal guide rail along resting pill center Y
    if guide_a > 0.01 {
        let rail_y = shell_top + body.h * 0.5;
        let half_span = (px_w as f32 / dpi_scale) * 0.36;
        let x0 = cx - half_span;
        let x1 = cx + half_span;
        let edge_c = rgba(255, 255, 255, 0.0);
        let mid_c = rgba(255, 255, 255, guide_a * if oled > 0.5 { 0.12 } else { 0.18 });
        if let Ok(rail_brush) = renderer.horizontal_fade_brush(x0, x1, edge_c, mid_c) {
            unsafe {
                renderer.rt.DrawLine(
                    D2D_POINT_2F { x: x0, y: rail_y },
                    D2D_POINT_2F { x: x1, y: rail_y },
                    &rail_brush,
                    1.0,
                    None,
                );
            }
        }
    }

    // 2. Whisper-thin elastic glass tether from pill top center up to monitor top edge
    if tether_a > 0.01 {
        let top_y = (monitor_rect.top as f32 - (monitor_rect.top as f32)) + 0.0; // canvas y = 0 at top edge
        let _ = shell_screen_x;
        let anchor_x = cx + d.tether_anchor_dx.value;
        let attach_x = cx + angle.sin() * (draw_h * 0.45);
        let attach_y = pill_rect.y + 1.0;
        let ctrl_y = (top_y + attach_y) * 0.5;
        unsafe {
            if let Ok(geom) = renderer.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(
                        D2D_POINT_2F { x: anchor_x, y: top_y },
                        windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: anchor_x, y: ctrl_y * 0.8 },
                        point2: D2D_POINT_2F { x: attach_x, y: ctrl_y * 1.1 },
                        point3: D2D_POINT_2F { x: attach_x, y: attach_y },
                    });
                    sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
                    if sink.Close().is_ok() {
                        let t_col = lerp_color(
                            rgba(255, 255, 255, 0.34 * tether_a * (0.65 + 0.35 * glass)),
                            D2D1_COLOR_F { a: 0.42 * tether_a, ..tokens.accent },
                            0.32,
                        );
                        let t_brush = renderer.solid_brush(t_col)?;
                        renderer.rt.DrawGeometry(
                            &geom,
                            &t_brush,
                            1.3,
                            Some(&renderer.round_stroke),
                        );
                        // Tiny anchor bead on top screen edge
                        renderer.rt.FillEllipse(
                            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: anchor_x, y: top_y + 1.5 },
                                radiusX: 2.2,
                                radiusY: 1.6,
                            },
                            &t_brush,
                        );
                    }
                }
            }
        }
    }

    // 3. Soft lifted drop shadow under the floating gel droplet
    if lift > 0.02 {
        renderer.draw_radial_glow(
            cx - stretch * 5.0,
            cy + 5.0 + lift * 4.0,
            draw_w * 0.56,
            draw_h * 0.72,
            rgba(0, 0, 0, 0.34 * lift),
            rgba(0, 0, 0, 0.0),
        )?;
    }

    // 4. Banked, stretched gel droplet body + directional specular rim
    let prev_mtx = renderer.push_scale_at(1.0, cx, cy);
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let rot = windows::Foundation::Numerics::Matrix3x2 {
        M11: cos_a,
        M12: sin_a,
        M21: -sin_a,
        M22: cos_a,
        M31: cx - cos_a * cx + sin_a * cy,
        M32: cy - sin_a * cx - cos_a * cy,
    };
    let mut base_mtx = windows::Foundation::Numerics::Matrix3x2::default();
    unsafe {
        renderer.rt.GetTransform(&mut base_mtx);
        let combined = windows::Foundation::Numerics::Matrix3x2 {
            M11: rot.M11 * base_mtx.M11 + rot.M12 * base_mtx.M21,
            M12: rot.M11 * base_mtx.M12 + rot.M12 * base_mtx.M22,
            M21: rot.M21 * base_mtx.M11 + rot.M22 * base_mtx.M21,
            M22: rot.M21 * base_mtx.M12 + rot.M22 * base_mtx.M22,
            M31: rot.M31 * base_mtx.M11 + rot.M32 * base_mtx.M21 + base_mtx.M31,
            M32: rot.M31 * base_mtx.M12 + rot.M32 * base_mtx.M22 + base_mtx.M32,
        };
        renderer.rt.SetTransform(&combined);
    }

    // Exact same smoked Liquid Glass sheen, highlight band & micro-grain as the resting shell
    // so live DWM Acrylic blur shows through seamlessly from rest → hold → drag → settle.
    let no_rim = rgba(0, 0, 0, 0.0);
    let draw_fallback_tint = || {
        if renderer.is_composited_glass() {
            Ok(())
        } else {
            renderer.draw_rounded_card(pill_rect, radius, fluid_glass_tint(state, tokens), None)
        }
    };
    let res = draw_fallback_tint()
        .and_then(|_| renderer.draw_glass_card(
            pill_rect, radius, tokens.shell_sheen_top, tokens.shell_sheen_bottom,
            no_rim, no_rim,
        ))
        .and_then(|_| {
            let content_body = RectF::new(
                cx - body.w * 0.5,
                cy - body.h * 0.5,
                body.w,
                body.h,
            );
            let d2d_rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                    left: pill_rect.x,
                    top: pill_rect.y,
                    right: pill_rect.x + pill_rect.w,
                    bottom: pill_rect.y + pill_rect.h,
                },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                if let Ok(rr_geom) = renderer.d2d_factory.CreateRoundedRectangleGeometry(&d2d_rr) {
                    if let Ok(mask_geom) = windows::core::Interface::cast::<
                        windows::Win32::Graphics::Direct2D::ID2D1Geometry,
                    >(&rr_geom)
                    {
                        let mut params =
                            windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                                contentBounds: d2d_rr.rect,
                                geometricMask: std::mem::ManuallyDrop::new(Some(mask_geom)),
                                maskAntialiasMode:
                                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform:
                                    windows::Foundation::Numerics::Matrix3x2::identity(),
                                opacity: 1.0,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions:
                                    windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                            };
                        renderer.rt.PushLayer(&params, None);
                        if glass > 0.005 {
                            let hl_h = (pill_rect.h * 0.38).clamp(6.0, 140.0);
                            if let Ok(hl_brush) = renderer.vertical_gradient_brush(
                                pill_rect.y,
                                pill_rect.y + hl_h,
                                tokens.shell_highlight_top,
                                tokens.shell_highlight_bottom,
                            ) {
                                renderer.rt.FillRectangle(
                                    &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                                        left: pill_rect.x,
                                        top: pill_rect.y,
                                        right: pill_rect.x + pill_rect.w,
                                        bottom: pill_rect.y + hl_h,
                                    },
                                    &hl_brush,
                                );
                            }
                            if glass > 0.15 {
                                if let Some(ref grain_brush) = renderer.noise_brush {
                                    renderer.rt.FillRectangle(&d2d_rr.rect, grain_brush);
                                }
                            }
                        }
                        let inner_res = draw_fluid_media_glow(renderer, state, tokens, content_body)
                            .and_then(|_| draw_compact_notch(renderer, state, tokens, content_body, false));
                        renderer.rt.PopLayer();
                        std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                        // Preserve the idle pill's subtle optical glass edge reflection (Liquid Glass only).
                        if glass > 0.005 && (tokens.rim_top.a > 0.002 || tokens.rim_outer.a > 0.002) {
                            if let Ok(rim_brush) = renderer.vertical_gradient_brush(
                                pill_rect.y,
                                pill_rect.y + pill_rect.h,
                                tokens.rim_top,
                                tokens.rim_outer,
                            ) {
                                let outer_rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                                    rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                                        left: pill_rect.x + 0.5,
                                        top: pill_rect.y + 0.5,
                                        right: pill_rect.x + pill_rect.w - 0.5,
                                        bottom: pill_rect.y + pill_rect.h - 0.5,
                                    },
                                    radiusX: (radius - 0.5).max(1.0),
                                    radiusY: (radius - 0.5).max(1.0),
                                };
                                renderer.rt.DrawRoundedRectangle(&outer_rr, &rim_brush, 1.0, None);
                            }
                        }
                        return inner_res;
                    }
                }
            }
            draw_compact_notch(renderer, state, tokens, content_body, false)
        });
    renderer.restore_transform(prev_mtx);
    res
}

/// Closed cubic-Bézier silhouette shared by Direct2D rendering and the GPU
/// `Windows.UI.Composition` host-backdrop clip so blur and sheen never diverge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ShellOutline {
    start: [f32; 2],
    segments: [([f32; 2], [f32; 2], [f32; 2]); 8],
    count: usize,
}

impl ShellOutline {
    /// Rounded rectangle encoded as 8 cubic segments (exact 4-corner kappa arcs + 4 edges).
    pub(super) fn rounded(rect: RectF, radius: f32) -> Self {
        let r = radius.clamp(0.0, (rect.w * 0.5).min(rect.h * 0.5));
        let k = r * 0.552_284_8;
        let l = rect.x;
        let t = rect.y;
        let ri = rect.x + rect.w;
        let b = rect.y + rect.h;
        let line = |a: [f32; 2], c: [f32; 2]| (a, c, c);
        Self {
            start: [l + r, t],
            segments: [
                line([l + r, t], [ri - r, t]),
                ([ri - r + k, t], [ri, t + r - k], [ri, t + r]),
                line([ri, t + r], [ri, b - r]),
                ([ri, b - r + k], [ri - r + k, b], [ri - r, b]),
                line([ri - r, b], [l + r, b]),
                ([l + r - k, b], [l, b - r + k], [l, b - r]),
                line([l, b - r], [l, t + r]),
                ([l, t + r - k], [l + r - k, t], [l + r, t]),
            ],
            count: 8,
        }
    }

    /// Top Notch / Mercury Surf silhouette clinging to `y0` with curved meniscus shoulders,
    /// asymmetric trailing wake, bottom shear, sag, and corner squash.
    pub(super) fn mercury_surf(
        body: RectF,
        top_offset: f32,
        charge: f32,
        flash: f32,
        drag_t: f32,
        wake: f32,
        shear: f32,
        sag: f32,
        squash: f32,
    ) -> (Self, RectF) {
        let raw_morph = charge.max(drag_t).clamp(0.0, 1.0);
        let morph = raw_morph * raw_morph * (3.0 - 2.0 * raw_morph);
        let y0 = top_offset;
        let h = (body.h + sag + flash * 1.5).max(16.0);
        let base_flare = 14.0 * drag_t + 10.0 * morph;
        let left_tail = base_flare + wake.max(0.0) * 68.0 + squash * 6.0;
        let right_tail = base_flare + (-wake).max(0.0) * 68.0 + squash * 6.0;
        let left_bow_tight = (-wake).max(0.0) * 4.0;
        let right_bow_tight = wake.max(0.0) * 4.0;

        let x_l = body.x + squash * 4.0;
        let x_r = body.x + body.w - squash * 4.0;
        let bx_l = x_l - shear + left_bow_tight;
        let bx_r = x_r - shear - right_bow_tight;
        let resting_br = 8.0_f32.min(h * 0.5);
        let fluid_br = (h * 0.44).clamp(resting_br, 16.0);
        let br = resting_br + (fluid_br - resting_br) * morph;
        let y_bot = y0 + h;
        let mid_x = (bx_l + bx_r) * 0.5;
        let belly_y = y_bot + wake.abs() * 2.2;

        let outline = Self {
            start: [x_l - left_tail, y0],
            segments: [
                (
                    [x_l - left_tail * 0.36, y0 + 0.5],
                    [bx_l - 2.0 * morph, y0 + h * (0.5 - 0.34 * morph)],
                    [bx_l, y_bot - br],
                ),
                ([bx_l, y_bot - br * 0.42], [bx_l + br * 0.42, y_bot], [bx_l + br, y_bot]),
                (
                    [mid_x - (bx_r - bx_l) * 0.18, belly_y],
                    [mid_x + (bx_r - bx_l) * 0.18, belly_y],
                    [bx_r - br, y_bot],
                ),
                ([bx_r - br * 0.42, y_bot], [bx_r, y_bot - br * 0.42], [bx_r, y_bot - br]),
                (
                    [bx_r + 2.0 * morph, y0 + h * (0.5 - 0.34 * morph)],
                    [x_r + right_tail * 0.36, y0 + 0.5],
                    [x_r + right_tail, y0],
                ),
                ([x_r + right_tail, y0], [x_l - left_tail, y0], [x_l - left_tail, y0]),
                ([x_l - left_tail, y0], [x_l - left_tail, y0], [x_l - left_tail, y0]),
                ([x_l - left_tail, y0], [x_l - left_tail, y0], [x_l - left_tail, y0]),
            ],
            count: 5,
        };
        let content_body = RectF::new(
            (bx_l + bx_r) * 0.5 - body.w * 0.5,
            y0 + sag * 0.52,
            body.w,
            body.h,
        );
        (outline, content_body)
    }

    /// Rotates every control point around `(cx, cy)` by `angle` radians.
    pub(super) fn rotate(mut self, cx: f32, cy: f32, angle: f32) -> Self {
        if angle.abs() < 0.0001 {
            return self;
        }
        let (s, c) = angle.sin_cos();
        let rot = |p: [f32; 2]| {
            let dx = p[0] - cx;
            let dy = p[1] - cy;
            [cx + dx * c - dy * s, cy + dx * s + dy * c]
        };
        self.start = rot(self.start);
        for seg in &mut self.segments[..self.count] {
            seg.0 = rot(seg.0);
            seg.1 = rot(seg.1);
            seg.2 = rot(seg.2);
        }
        self
    }

    /// Computes the exact unified silhouette and content body rect for any state.
    pub(super) fn for_state(
        state: &AppState,
        body: RectF,
        top_offset: f32,
        drag_fx: bool,
    ) -> (Self, RectF) {
        let d = &state.notch_drag;
        let floating = state.effective_posture() == crate::config::Posture::FloatingPill
            || state.posture_anim > 0.55;
        let charge = d.charge.clamp(0.0, 1.0);
        let flash = d.unlock_flash.clamp(0.0, 1.0);

        if drag_fx && !floating {
            let drag_t = if d.is_dragging() {
                1.0
            } else {
                (d.sag.value / 5.0).clamp(0.0, 1.0)
            };
            let squash = d.squash.value.clamp(0.0, 1.0);
            let sag = (d.sag.value + charge * 1.8 - squash * 1.5).max(0.0);
            let wake = d.wake.value.clamp(-1.0, 1.0);
            let shear = d.shear.value.clamp(-14.0, 14.0);
            return Self::mercury_surf(body, top_offset, charge, flash, drag_t, wake, shear, sag, squash);
        }

        if drag_fx && floating {
            let lift = d.lift.value.clamp(0.0, 1.2);
            let stretch = d.stretch.value.clamp(-1.0, 1.0);
            let angle = d.swing_angle.value.clamp(-0.14, 0.14);
            let raw_morph = charge.max(if d.is_dragging() { 1.0 } else { lift }).clamp(0.0, 1.0);
            let morph = raw_morph * raw_morph * (3.0 - 2.0 * raw_morph);
            let cx = body.x + body.w * 0.5;
            let cy = body.y + body.h * 0.5 + lift * 2.5;
            let scale_x = 1.0 + 0.038 * lift + 0.055 * stretch.abs() + 0.04 * flash;
            let scale_y = 1.0 + 0.038 * lift - 0.035 * stretch.abs() + 0.04 * flash;
            let draw_w = body.w * scale_x;
            let draw_h = body.h * scale_y;
            let pill_rect = RectF::new(cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h);
            let resting_r = 8.0_f32.min(draw_h * 0.5);
            let radius = resting_r + (draw_h * 0.5 - resting_r).max(0.0) * morph;
            let content_body = RectF::new(cx - body.w * 0.5, cy - body.h * 0.5, body.w, body.h);
            return (Self::rounded(pill_rect, radius).rotate(cx, cy, angle), content_body);
        }

        // Resting / expanding / corner bloom / punch-hole
        let corner_r = if state.is_corner_mode() && body.w < 80.0 && state.expand_progress <= 0.001 {
            let mix = crate::render::smooth(25.0, 80.0, body.w);
            (body.h * 0.5 + (8.0 - body.h * 0.5) * mix).min(body.w * 0.5).min(body.h * 0.5)
        } else {
            8.0_f32.min(body.w * 0.5).min(body.h * 0.5)
        };
        let full_rect = if state.posture_anim < 0.99 {
            // Top Notch extends up to canvas y = 0 (hidden bleed above monitor edge).
            RectF::new(body.x, 0.0, body.w, body.y + body.h)
        } else {
            body
        };
        (Self::rounded(full_rect, corner_r), body)
    }

    /// Builds a Direct2D `ID2D1PathGeometry` transformed by `(scale, dx, dy)`.
    pub(super) fn geometry_at(
        &self,
        factory: &windows::Win32::Graphics::Direct2D::ID2D1Factory,
        scale: f32,
        dx: f32,
        dy: f32,
    ) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
        };
        let pt = |p: [f32; 2]| D2D_POINT_2F {
            x: p[0] * scale + dx,
            y: p[1] * scale + dy,
        };
        unsafe {
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            sink.BeginFigure(pt(self.start), D2D1_FIGURE_BEGIN_FILLED);
            for &(p1, p2, p3) in &self.segments[..self.count] {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(p1),
                    point2: pt(p2),
                    point3: pt(p3),
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(geom)
        }
    }

    /// Samples 64 points along the outline in screen pixels for tight compositor bounds.
    pub(super) fn points(
        &self,
        scale: f32,
        dx: f32,
        dy: f32,
    ) -> [windows::Win32::Foundation::POINT; 64] {
        let mut out = [windows::Win32::Foundation::POINT::default(); 64];
        let mut idx = 0usize;
        let per = (64 / self.count.max(1)).max(1);
        let mut p0 = self.start;
        for &(p1, p2, p3) in &self.segments[..self.count] {
            for s in 0..per {
                if idx >= 64 {
                    break;
                }
                let t = s as f32 / per as f32;
                let u = 1.0 - t;
                let x = u * u * u * p0[0]
                    + 3.0 * u * u * t * p1[0]
                    + 3.0 * u * t * t * p2[0]
                    + t * t * t * p3[0];
                let y = u * u * u * p0[1]
                    + 3.0 * u * u * t * p1[1]
                    + 3.0 * u * t * t * p2[1]
                    + t * t * t * p3[1];
                out[idx] = windows::Win32::Foundation::POINT {
                    x: (x * scale + dx).round() as i32,
                    y: (y * scale + dy).round() as i32,
                };
                idx += 1;
            }
            p0 = p3;
        }
        while idx < 64 {
            out[idx] = out[idx.saturating_sub(1)];
            idx += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::compact_page_dots;

    #[test]
    fn compact_page_dots_caps_at_five_and_fades_overflow_edges() {
        // <= 5 pages render all dots without edge fading.
        let three = compact_page_dots(3, 1);
        assert_eq!(three.len(), 3);
        assert!(three[1].2 > three[0].2);
        assert_eq!(three[0].2, three[2].2);

        // 8 pages centered on page 4 show [2..7] with faded edge dots on both ends.
        let mid = compact_page_dots(8, 4);
        assert_eq!(mid.len(), 5);
        assert_eq!(mid.iter().map(|d| d.0).collect::<Vec<_>>(), vec![2, 3, 4, 5, 6]);
        assert!(mid[0].1 < mid[1].1 && mid[1].1 < mid[2].1);
        assert!(mid[4].1 < mid[3].1 && mid[3].1 < mid[2].1);
        assert!(mid[0].2 < mid[1].2 && mid[1].2 < mid[2].2);

        // Start of list only fades bottom edge; end of list only fades top edge.
        let head = compact_page_dots(8, 0);
        assert_eq!(head[0].0, 0);
        assert!(head[0].2 > 0.9);
        assert!(head[4].2 < head[3].2);

        let tail = compact_page_dots(8, 7);
        assert_eq!(tail[4].0, 7);
        assert!(tail[4].2 > 0.9);
        assert!(tail[0].2 < tail[1].2);
    }
}
