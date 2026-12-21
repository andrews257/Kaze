use crate::render::{
    apps, clipboard, controls, draw_chevron_up, icons, lerp_color, lyrics, power,
    settings, shelf, stats, today, wallpaper, GlassRenderer, TextAlign,
};
use crate::state::{AppState, PanelView, BatteryBannerKind, HitAction, HitRegion, RectF, TabId};
use crate::theme::{metrics, rgba, ThemeTokens};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::core::Result;

/// Renders the compact notch: priority battery event banners (even over music / fullscreen),
/// sleek Time + minimal Battery pill when idle, or reactive Now Playing pill when media is active.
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

    if state.is_dev_msg_banner_active() {
        return draw_compact_dev_message_banner(renderer, state, tokens, body);
    }

    if let Some(banner) = state.battery_banner {
        if state.is_battery_banner_active() {
            return draw_compact_battery_banner(renderer, state, tokens, body, banner);
        }
    }

    if !state.live.media.active {
        let alpha = 1.0 - crate::render::smooth(0.0, 0.95, state.spring_media.value);
        return renderer.fade(body, alpha, || draw_compact_idle_notch(renderer, state, tokens, body));
    }

    // Smoothly fade in compact media content as the notch widens
    let s = (body.h / metrics::COMPACT_MEDIA_HEIGHT)
        .clamp(1.0, metrics::COMPACT_MEDIA_HOVER_SCALE);
    let unscaled_body = RectF::new(body.x, body.y, body.w / s, body.h / s);

    let media_alpha = ((unscaled_body.w - 190.0) / 80.0).clamp(0.0, 1.0)
        .min(crate::render::smooth(0.0, 0.8, state.spring_media.value));
    if media_alpha <= 0.01 {
        return Ok(());
    }

    let hit_start = state.hit_regions.len();
    let prev_mtx = if (s - 1.0).abs() > 0.001 {
        Some(renderer.push_scale_at(s, body.x, body.y))
    } else {
        None
    };

    let res = renderer.fade(unscaled_body, media_alpha, || {
        draw_compact_media_inner(renderer, state, tokens, unscaled_body, shared_art)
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

    if media_alpha < 0.6 {
        state.hit_regions.truncate(hit_start);
    }
    res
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
    let has_status_dot = state.focus_running || !state.live.shelf.is_empty() || has_unread_reply;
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

        // Left: Crisp Time + optional Focus/Shelf status dot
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
    let width = state.anim_w.min(body.w);
    let dock_alpha = crate::render::smooth(580.0, 675.0, width);
    if dock_alpha > 0.001 {
        let dock = RectF::new(body.x + (body.w - width) * 0.5, body.y, width, body.h);
        let start = state.hit_regions.len();
        draw_navigation(renderer, state, &tokens.with_alpha(dock_alpha), dock)?;
        if dock_alpha < 0.6 {
            state.hit_regions.truncate(start);
        }
    }

    let content = content_rect(body);
    let t = crate::render::smooth(0.0, 1.0, state.spring_tab.value);
    let current = state.panel_view();
    let content_clip = RectF::new(content.x - 2.0, content.y - 2.0, content.w + 4.0, content.h + 4.0);
    renderer.push_clip(content_clip);
    let result = (|| {
        if let Some(old) = state.previous_view.filter(|_| t < 0.999) {
            let start = state.hit_regions.len();
            let (w, h) = state.previous_size;
            let old_body = RectF::new(body.x + (body.w - w) * 0.5, body.y, w, h);
            let old_content = content_rect(old_body).offset(-state.tab_dir * 10.0 * t, 0.0);
            renderer.fade(content, 1.0 - t, || {
                draw_view(renderer, state, tokens, old_content, old, None)
            })?;
            state.hit_regions.truncate(start);
            state.volume_slider_rect = None;
            state.mic_volume_slider_rect = None;
            state.brightness_slider_rect = None;
            state.frost_slider_rect = None;
        }
        let start = state.hit_regions.len();
        let offset = 1.0 - t;
        let incoming = if state.settings_open {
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
    }
    result
}

fn draw_toast_overlay(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let Some(toast) = state.active_toast() else {
        return Ok(());
    };
    let text_w = renderer.measure_text_width(&toast.message, &renderer.font_small);
    let max_w = (body.w - 48.0).max(160.0);
    let pill_w = (text_w + 38.0).clamp(140.0, max_w);
    let pill_h = 28.0;
    let pill = RectF::new(
        body.x + (body.w - pill_w) * 0.5,
        body.y + body.h - pill_h - 10.0,
        pill_w,
        pill_h,
    );
    let rim = if toast.is_error {
        tokens.danger
    } else {
        tokens.accent_stroke
    };
    let bg_top = if tokens.oled_t > 0.5 {
        rgba(18, 18, 22, 0.96)
    } else {
        rgba(22, 26, 36, 0.94)
    };
    let bg_bot = if tokens.oled_t > 0.5 {
        rgba(10, 10, 14, 0.98)
    } else {
        rgba(12, 15, 22, 0.96)
    };
    renderer.draw_glass_card(pill, 14.0, bg_top, bg_bot, rim, tokens.card_rim_bottom)?;
    let dot_color = if toast.is_error {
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
        &toast.message,
        &renderer.font_small,
        RectF::new(pill.x + 24.0, pill.y, pill.w - 34.0, pill.h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )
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
        PanelView::Settings(section) => {
            return settings::draw_settings_view(renderer, state, tokens, content, section);
        }
        PanelView::Lyrics(layout) => return lyrics::draw_lyrics_tab(renderer, state, tokens, content, layout, moving_cover),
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
    if state.feedback_store.has_unread_reply() {
        renderer.draw_rounded_card(
            RectF::new(settings_rect.x + settings_rect.w - 8.5, settings_rect.y + 3.5, 6.0, 6.0),
            3.0,
            tokens.danger,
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
