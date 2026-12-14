use crate::render::{
    controls::format_mm_ss, icons, lerp_color, palette_from_seed, GlassRenderer, TextAlign,
};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::theme::ThemeTokens;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F};
use windows::core::Result;

/// Renders the dedicated Apple Music–style Lyrics view with beat-reactive accent glow,
/// smooth continuous scrolling (`-1` previous, current, `+3` upcoming), and a compact bottom bar.
pub fn draw_lyrics_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let gap = 10.0;
    let bar_h = 58.0;
    let stage = RectF::new(
        content.x,
        content.y,
        content.w,
        (content.h - bar_h - gap).max(160.0),
    );
    let bar = RectF::new(content.x, stage.y + stage.h + gap, content.w, bar_h);

    draw_lyrics_stage(renderer, state, tokens, stage)?;
    draw_bottom_bar(renderer, state, tokens, bar)?;
    Ok(())
}

fn draw_lyrics_stage(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    stage: RectF,
) -> Result<()> {
    let view_alpha = (tokens.text_primary.a / 0.97).clamp(0.0, 1.0);
    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);
    let palette = renderer
        .cached_art_palette
        .unwrap_or_else(|| palette_from_seed(ambient));

    let pulse = if state.live.media.playing {
        state.liquid_pulse.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let rim_top = lerp_color(tokens.card_rim_top, ambient, 0.14 * view_alpha);
    renderer.draw_glass_card(
        stage,
        20.0,
        tokens.card_top,
        tokens.card_bottom,
        rim_top,
        tokens.card_rim_bottom,
    )?;

    // Apple Music–style liquid mesh:
    // 1. Steady luminous thumbnail colors drifting slowly (never flashing)
    // 2. Deep dark shadow pools pulsing by growing & shrinking with the beat
    let glow_rect = RectF::new(stage.x + 1.0, stage.y + 1.0, stage.w - 2.0, stage.h - 2.0);
    let stage_cx = stage.x + stage.w * 0.5;
    let stage_cy = stage.y + stage.h * 0.5;
    let active_cy = stage.y + stage.h * 0.33;

    let (s1, c1) = state.liquid_phase.sin_cos();
    let (s2, c2) = (state.liquid_phase * 2.0).sin_cos();

    let grad_alpha = 0.25 * view_alpha;
    let mut s0_col = palette.light_a;
    let mut s1_col = palette.mid;
    let mut s2_col = palette.light_b;
    for c in [&mut s0_col, &mut s1_col, &mut s2_col] {
        c.a = grad_alpha;
    }
    let grad_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: s0_col,
        },
        D2D1_GRADIENT_STOP {
            position: 0.48,
            color: s1_col,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: s2_col,
        },
    ];
    let gx_off = c1 * stage.w * 0.16;
    let gy_off = s1 * stage.h * 0.18;
    renderer.draw_rounded_multi_gradient(
        glow_rect,
        19.0,
        D2D_POINT_2F {
            x: stage.x + gx_off,
            y: stage.y + gy_off,
        },
        D2D_POINT_2F {
            x: stage.x + stage.w - gx_off,
            y: stage.y + stage.h - gy_off,
        },
        &grad_stops,
    )?;

    // Steady light & midtone pools
    let light_pools = [
        (
            palette.light_a,
            stage.x + stage.w * (0.24 + 0.11 * c1),
            stage.y + stage.h * (0.28 + 0.13 * s1),
            stage.w * 0.46,
            stage.h * 0.68,
            0.23 * view_alpha,
        ),
        (
            palette.light_b,
            stage.x + stage.w * (0.76 - 0.11 * s1),
            stage.y + stage.h * (0.70 - 0.13 * c1),
            stage.w * 0.46,
            stage.h * 0.68,
            0.22 * view_alpha,
        ),
        (
            palette.mid,
            stage.x + stage.w * (0.52 + 0.14 * s2),
            stage.y + stage.h * (0.34 - 0.11 * c2),
            stage.w * 0.44,
            stage.h * 0.62,
            0.20 * view_alpha,
        ),
    ];

    for (base_col, px, py, rx, ry, alpha) in light_pools {
        let mut inner = base_col;
        inner.a = alpha;
        let mut outer = base_col;
        outer.a = 0.0;
        renderer.draw_rounded_radial_glow(glow_rect, 19.0, px, py, rx, ry, inner, outer)?;
    }

    // Dark shadow pools that pulse by expanding & contracting with the beat/bass
    let dark_c = lerp_color(palette.dark_a, palette.dark_b, 0.5);
    let dark_pools = [
        (
            palette.dark_a,
            stage.x + stage.w * (0.72 - 0.13 * c1),
            stage.y + stage.h * (0.26 + 0.12 * s2),
            stage.w * (0.32 + pulse * 0.26),
            stage.h * (0.46 + pulse * 0.36),
            0.54 * view_alpha,
        ),
        (
            palette.dark_b,
            stage.x + stage.w * (0.28 + 0.13 * s1),
            stage.y + stage.h * (0.74 - 0.12 * c1),
            stage.w * (0.31 + pulse * 0.25),
            stage.h * (0.45 + pulse * 0.35),
            0.52 * view_alpha,
        ),
        (
            dark_c,
            stage_cx + c2 * stage.w * 0.10,
            stage_cy + s1 * stage.h * 0.10,
            stage.w * (0.25 + pulse * 0.22),
            stage.h * (0.38 + pulse * 0.28),
            0.40 * view_alpha,
        ),
    ];

    for (base_col, px, py, rx, ry, alpha) in dark_pools {
        let mut inner = base_col;
        inner.a = alpha;
        let mut outer = base_col;
        outer.a = 0.0;
        renderer.draw_rounded_radial_glow(glow_rect, 19.0, px, py, rx, ry, inner, outer)?;
    }

    // Scrolling lyrics viewport: 1 previous line (-1), highlighted active line (0), 3 upcoming lines (+1..+3)
    let clip_rect = RectF::new(
        stage.x + 14.0,
        stage.y + 8.0,
        (stage.w - 28.0).max(80.0),
        (stage.h - 16.0).max(40.0),
    );
    renderer.push_clip(clip_rect);

    let scroll = state.lyric_scroll_pos;
    let lines = &state.live.lyrics.lines;
    let text_w = (clip_rect.w - 40.0).max(160.0);

    if !state.live.media.active {
        let mut head_col = tokens.text_secondary;
        head_col.a *= view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "Nothing playing",
            &renderer.font_lyric_active,
            RectF::new(stage_cx - text_w * 0.5, stage_cy - 24.0, text_w, 30.0),
            head_col,
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Play music to view live synced lyrics",
            &renderer.font_small,
            RectF::new(stage_cx - text_w * 0.5, stage_cy + 10.0, text_w, 18.0),
            sub_col,
            TextAlign::Center,
        )?;
        renderer.pop_clip();
        return Ok(());
    }

    if state.is_lyrics_loading() {
        // Gentle breathing wave while waiting for track duration / LRCLIB response
        draw_instrumental_wave(
            renderer,
            state,
            tokens,
            ambient,
            stage_cx,
            stage_cy - 24.0,
            132.0,
            0.78 * view_alpha,
        )?;
        let mut head_col = tokens.text_primary;
        head_col.a *= 0.88 * view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "Loading lyrics...",
            &renderer.font_lyric_active,
            RectF::new(stage_cx - text_w * 0.5, stage_cy + 4.0, text_w, 30.0),
            head_col,
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Checking synced lyrics for this track",
            &renderer.font_small,
            RectF::new(stage_cx - text_w * 0.5, stage_cy + 36.0, text_w, 18.0),
            sub_col,
            TextAlign::Center,
        )?;
        renderer.pop_clip();
        return Ok(());
    }

    if !state.has_synced_lyrics() {
        let mut head_col = tokens.text_primary;
        head_col.a *= 0.88 * view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "No synced lyrics for this song",
            &renderer.font_lyric_active,
            RectF::new(stage_cx - text_w * 0.5, stage_cy - 22.0, text_w, 32.0),
            head_col,
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Use the controls below to skip or switch tabs",
            &renderer.font_small,
            RectF::new(stage_cx - text_w * 0.5, stage_cy + 14.0, text_w, 18.0),
            sub_col,
            TextAlign::Center,
        )?;
        renderer.pop_clip();
        return Ok(());
    }

    // Intro instrumental wave before timestamp 0 (glides smoothly up as line 0 enters)
    if scroll < 0.55 {
        let rel_intro = -1.0 - scroll;
        if (-1.55..=1.55).contains(&rel_intro) {
            let y = lyric_row_y(active_cy, rel_intro);
            let focus = (1.0 - rel_intro.abs()).clamp(0.0, 1.0);
            let ease = focus * focus * (3.0 - 2.0 * focus);
            let edge_fade = row_edge_fade(y, clip_rect);
            let alpha = (ease * edge_fade * view_alpha).clamp(0.0, 1.0);
            if alpha > 0.02 {
                draw_instrumental_wave(renderer, state, tokens, ambient, stage_cx, y, 168.0, alpha)?;
            }
        }
    }

    for (i, line) in lines.iter().enumerate() {
        let rel = i as f32 - scroll;
        if !(-1.60..=3.60).contains(&rel) {
            continue;
        }
        let y = lyric_row_y(active_cy, rel);
        let focus = (1.0 - rel.abs()).clamp(0.0, 1.0);
        let focus_ease = focus * focus * (3.0 - 2.0 * focus);
        let row_alpha = lyric_row_alpha(rel, focus_ease) * row_edge_fade(y, clip_rect) * view_alpha;
        if row_alpha <= 0.015 {
            continue;
        }

        if line.text.is_empty() {
            draw_instrumental_wave(
                renderer,
                state,
                tokens,
                ambient,
                stage_cx,
                y,
                168.0,
                row_alpha,
            )?;
        } else {
            let scale = 0.79 + 0.21 * focus_ease;
            let base_text = lerp_color(tokens.text_secondary, tokens.text_primary, focus_ease);
            let mut color = lerp_color(base_text, ambient, focus_ease * 0.05);
            color.a = row_alpha.clamp(0.0, 1.0);

            let line_rect = RectF::new(stage_cx - text_w * 0.5, y - 26.0, text_w, 52.0);
            let prev = renderer.push_scale_at(scale, stage_cx, y);
            renderer.draw_text(
                &line.text,
                &renderer.font_lyric_active,
                line_rect,
                color,
                TextAlign::Center,
            )?;
            renderer.restore_transform(prev);
        }
    }

    renderer.pop_clip();
    Ok(())
}

#[inline]
fn lyric_row_y(active_cy: f32, rel: f32) -> f32 {
    active_cy
        + rel * 41.0
        + if rel > 0.0 {
            rel.min(1.0) * 8.0
        } else {
            rel.max(-1.0) * 6.0
        }
}

#[inline]
fn lyric_row_alpha(rel: f32, focus_ease: f32) -> f32 {
    if rel <= 0.0 {
        if rel >= -1.0 {
            0.35 + 0.65 * focus_ease
        } else {
            let fade = (1.0 - ((-rel - 1.0) / 0.58)).clamp(0.0, 1.0);
            0.35 * fade
        }
    } else if rel <= 1.0 {
        0.56 + 0.44 * focus_ease
    } else if rel <= 2.0 {
        let t = rel - 1.0;
        0.56 * (1.0 - t) + 0.34 * t
    } else if rel <= 3.0 {
        let t = rel - 2.0;
        0.34 * (1.0 - t) + 0.17 * t
    } else {
        let fade = (1.0 - ((rel - 3.0) / 0.58)).clamp(0.0, 1.0);
        0.17 * fade
    }
}

#[inline]
fn row_edge_fade(y: f32, clip_rect: RectF) -> f32 {
    let top_dist = (y - clip_rect.y).max(0.0);
    let bot_dist = (clip_rect.y + clip_rect.h - y).max(0.0);
    let edge = top_dist.min(bot_dist);
    (edge / 22.0).clamp(0.0, 1.0)
}

fn draw_instrumental_wave(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    ambient: D2D1_COLOR_F,
    cx: f32,
    cy: f32,
    width: f32,
    alpha: f32,
) -> Result<()> {
    let pitch = 6.2;
    let bar_w = 2.6;
    let max_bars = ((width - 8.0) / pitch).floor().clamp(10.0, 24.0) as usize;
    let span_w = (max_bars.saturating_sub(1)) as f32 * pitch + bar_w;
    let start_x = cx - span_w * 0.5;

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
            let band_val = state.wave_bars[b_lo] * (1.0 - frac) + state.wave_bars[b_hi] * frac;
            let ripple = 0.5 + 0.5 * (state.wave_phase - dist * 4.6).sin();
            let kick_boost = state.beat_kick * (1.0 - dist * 0.72) * 0.45;
            ((band_val * (0.76 + 0.28 * ripple) + kick_boost) * envelope).clamp(0.10, 1.0)
        } else {
            (0.18 * envelope).clamp(0.10, 1.0)
        };
        let bh = (3.0 + level * 18.0).clamp(3.0, 21.0);
        let mut color = lerp_color(tokens.text_secondary, ambient, 0.28 + 0.72 * level);
        color.a *= alpha;
        renderer.draw_rounded_card(
            RectF::new(start_x + i as f32 * pitch, cy - bh * 0.5, bar_w, bh),
            bar_w * 0.5,
            color,
            None,
        )?;
    }
    Ok(())
}

fn draw_bottom_bar(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    bar: RectF,
) -> Result<()> {
    renderer.draw_glass_card(
        bar,
        16.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);
    let content_cy = bar.y + (bar.h - 6.0) * 0.5;

    // 1. Left: Album Art + Track Title / Artist
    let art_size = 36.0;
    let art_rect = RectF::new(bar.x + 10.0, content_cy - art_size * 0.5, art_size, art_size);
    if !renderer.draw_album_art(art_rect, 8.5)? {
        renderer.draw_rounded_card(art_rect, 8.5, tokens.nav_pill_hover, None)?;
        icons::draw_music_note(
            renderer,
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            ambient,
        )?;
    } else {
        renderer.draw_rounded_card(
            art_rect,
            8.5,
            D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            Some(tokens.card_rim_top),
        )?;
    }

    // 2. Center: Transport Controls (Prev / Play-Pause / Next)
    let center_x = bar.x + bar.w * 0.5;
    let play_rect = RectF::new(center_x - 17.0, content_cy - 17.0, 34.0, 34.0);
    let prev_rect = RectF::new(play_rect.x - 36.0, content_cy - 14.0, 28.0, 28.0);
    let next_rect = RectF::new(play_rect.x + play_rect.w + 8.0, content_cy - 14.0, 28.0, 28.0);

    let title_x = art_rect.x + art_rect.w + 10.0;
    let title_w = (prev_rect.x - 14.0 - title_x).max(60.0);
    let title = if state.live.media.title.is_empty() {
        "Now Playing"
    } else {
        state.live.media.title.as_str()
    };
    let artist = if state.live.media.artist.is_empty() {
        state.live.media.app_id.as_str()
    } else {
        state.live.media.artist.as_str()
    };
    renderer.draw_text(
        title,
        &renderer.font_label,
        RectF::new(title_x, art_rect.y + 1.0, title_w, 17.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        artist,
        &renderer.font_small,
        RectF::new(title_x, art_rect.y + 18.0, title_w, 16.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;

    for (rect, is_next, act) in [
        (prev_rect, false, HitAction::MediaPrev),
        (next_rect, true, HitAction::MediaNext),
    ] {
        state.hit_regions.push(HitRegion { rect, action: act });
        let h = state.hover_t(act);
        let p = state.press_t(act);
        let inset = p * 1.0;
        let dr = RectF::new(
            rect.x + inset,
            rect.y + inset,
            rect.w - inset * 2.0,
            rect.h - inset * 2.0,
        );
        renderer.draw_glass_card(
            dr,
            dr.w * 0.5,
            lerp_color(tokens.card_top, tokens.card_hover_top, h),
            lerp_color(tokens.card_bottom, tokens.card_hover_bottom, h),
            lerp_color(tokens.card_rim_top, tokens.accent_stroke, h * 0.35),
            tokens.card_rim_bottom,
        )?;
        icons::draw_skip(
            renderer,
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            is_next,
            lerp_color(tokens.text_secondary, tokens.text_primary, h),
        )?;
    }

    state.hit_regions.push(HitRegion {
        rect: play_rect,
        action: HitAction::MediaPlayPause,
    });
    let play_h = state.hover_t(HitAction::MediaPlayPause);
    let play_p = state.press_t(HitAction::MediaPlayPause);
    let mut pg_in = tokens.accent;
    pg_in.a = 0.20 + play_h * 0.14;
    let mut pg_out = tokens.accent;
    pg_out.a = 0.0;
    renderer.draw_radial_glow(
        play_rect.x + play_rect.w * 0.5,
        play_rect.y + play_rect.h * 0.5,
        26.0,
        26.0,
        pg_in,
        pg_out,
    )?;
    let p_inset = play_p * 1.3;
    let play_draw = RectF::new(
        play_rect.x + p_inset,
        play_rect.y + p_inset,
        play_rect.w - p_inset * 2.0,
        play_rect.h - p_inset * 2.0,
    );
    renderer.draw_rounded_card(
        play_draw,
        play_draw.w * 0.5,
        lerp_color(tokens.accent, tokens.text_primary, play_h),
        None,
    )?;
    if state.live.media.playing {
        icons::draw_pause(
            renderer,
            play_rect.x + play_rect.w * 0.5,
            play_rect.y + play_rect.h * 0.5,
            4.8,
            tokens.accent_text_on,
        )?;
    } else {
        icons::draw_play(
            renderer,
            play_rect.x + play_rect.w * 0.5 + 1.0,
            play_rect.y + play_rect.h * 0.5,
            4.8,
            tokens.accent_text_on,
        )?;
    }

    // 3. Right: Timestamp + Sync Nudge (- / offset / +) + Lyrics Toggle Pill
    let toggle_rect = RectF::new(bar.x + bar.w - 38.0, content_cy - 13.0, 28.0, 26.0);
    state.hit_regions.push(HitRegion {
        rect: toggle_rect,
        action: HitAction::ToggleLyrics,
    });
    renderer.draw_interactive_card(
        state,
        toggle_rect,
        8.0,
        true,
        HitAction::ToggleLyrics,
        tokens,
    )?;
    icons::draw_lyrics(
        renderer,
        toggle_rect.x + toggle_rect.w * 0.5,
        toggle_rect.y + toggle_rect.h * 0.5,
        tokens.accent,
    )?;

    let has_lyrics = state.has_synced_lyrics();
    let time_right_limit = if has_lyrics {
        let plus_rect = RectF::new(toggle_rect.x - 28.0, content_cy - 10.0, 20.0, 20.0);
        let offset_w = 40.0;
        let offset_rect = RectF::new(plus_rect.x - offset_w - 4.0, content_cy - 10.0, offset_w, 20.0);
        let minus_rect = RectF::new(offset_rect.x - 24.0, content_cy - 10.0, 20.0, 20.0);

        for (rect, is_plus, act) in [
            (minus_rect, false, HitAction::NudgeLyrics(-1)),
            (plus_rect, true, HitAction::NudgeLyrics(1)),
        ] {
            state.hit_regions.push(HitRegion { rect, action: act });
            renderer.draw_interactive_card(state, rect, 10.0, false, act, tokens)?;
            let h = state.hover_t(act);
            icons::draw_plus_minus(
                renderer,
                rect.x + rect.w * 0.5,
                rect.y + rect.h * 0.5,
                is_plus,
                lerp_color(tokens.text_secondary, tokens.text_primary, h),
            )?;
        }

        let offset_label = if state.lyric_offset_secs.abs() > 0.05 {
            format!("{:+.1}s", state.lyric_offset_secs)
        } else {
            "Sync".to_string()
        };
        renderer.draw_text(
            &offset_label,
            &renderer.font_micro,
            offset_rect,
            if state.lyric_offset_secs.abs() > 0.05 {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::Center,
        )?;
        minus_rect.x - 10.0
    } else {
        toggle_rect.x - 10.0
    };

    // Compact position / duration readout between Next and `-`/Lyrics toggle if space permits
    let dur = state.live.media.duration_secs;
    let pos = state.current_playback_pos().min(dur.max(0.0));
    let time_x = next_rect.x + next_rect.w + 12.0;
    let time_w = (time_right_limit - time_x).max(0.0);
    if time_w >= 64.0 {
        let time_str = if dur > 0.5 {
            format!("{} / {}", format_mm_ss(pos), format_mm_ss(dur))
        } else {
            "--:--".to_string()
        };
        renderer.draw_text(
            &time_str,
            &renderer.font_micro,
            RectF::new(time_x, content_cy - 8.0, time_w, 16.0),
            tokens.text_muted,
            TextAlign::RightCenter,
        )?;
    }

    // 4. Sleek integrated timeline progress hairline along the bottom edge of the bar
    let tl_x = bar.x + 12.0;
    let tl_w = (bar.w - 24.0).max(40.0);
    let tl_y = bar.y + bar.h - 5.5;
    let tl_track = RectF::new(tl_x, tl_y, tl_w, 2.5);
    renderer.draw_sunken_field(tl_track, 1.25, tokens)?;
    let ratio = if dur > 0.5 {
        (pos / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    if ratio > 0.0 {
        let fill_w = (tl_w * ratio).max(3.0);
        renderer.draw_rounded_card(
            RectF::new(tl_x, tl_y, fill_w, 2.5),
            1.25,
            tokens.accent,
            None,
        )?;
    }

    Ok(())
}
