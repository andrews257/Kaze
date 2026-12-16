use crate::render::{
    apps, clipboard, controls, draw_chevron_up, draw_gear_icon, icons, lerp_color, lyrics, power,
    settings, shelf, stats, today, wallpaper, GlassRenderer, TextAlign,
};
use crate::state::{AppState, HitAction, HitRegion, RectF, TabId};
use crate::theme::{metrics, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::core::Result;

/// Renders the compact notch: sleek frosted glass with hover bloom when idle,
/// or smooth Now Playing pill with reactive 5-bar equalizer when media is active.
pub fn draw_compact_notch(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    state.hit_regions.push(HitRegion {
        rect: body,
        action: HitAction::ExpandPill,
    });

    if !state.live.media.active {
        let hover_t = state.hover_t(HitAction::ExpandPill);
        if hover_t > 0.01 {
            let hover_fill = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.09 * hover_t,
            };
            let pad_x = 4.0 - hover_t * 2.0;
            renderer.draw_rounded_card(
                RectF::new(
                    body.x + pad_x,
                    body.y + 1.5,
                    (body.w - pad_x * 2.0).max(8.0),
                    (body.h - 3.0).max(4.0),
                ),
                6.0,
                hover_fill,
                None,
            )?;
        }

        // Subtle centered micro-handle / status indicator inside idle notch
        let bar_w = 24.0 + hover_t * 14.0;
        let bar_h = 2.4;
        let bar_rect = RectF::new(
            body.x + (body.w - bar_w) * 0.5,
            body.y + (body.h - bar_h) * 0.5,
            bar_w,
            bar_h,
        );
        let base_bar = if state.focus_running || !state.live.shelf.is_empty() {
            let mut c = tokens.accent;
            c.a = 0.55 + hover_t * 0.35;
            c
        } else {
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.14 + hover_t * 0.24,
            }
        };
        renderer.draw_rounded_card(bar_rect, 1.2, base_bar, None)?;
        return Ok(());
    }

    // Smoothly fade in compact media content as the notch widens
    let media_alpha = ((body.w - 190.0) / 80.0).clamp(0.0, 1.0);
    if media_alpha <= 0.01 {
        return Ok(());
    }
    let mt = tokens.with_alpha(media_alpha);
    let ambient = renderer.cached_art_glow.unwrap_or(mt.accent);
    let mut ambient_tint = ambient;
    ambient_tint.a *= media_alpha;

    let art_rect = RectF::new(body.x + 8.0, body.y + (body.h - 26.0) * 0.5, 26.0, 26.0);
    if !renderer.draw_album_art(art_rect, 6.5)? {
        renderer.draw_rounded_card(art_rect, 6.5, mt.nav_pill_hover, None)?;
        icons::draw_music_note(
            renderer,
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            ambient_tint,
        )?;
    }
    // Delicate specular rim on album art
    renderer.draw_rounded_card(
        art_rect,
        6.5,
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
        Some(mt.card_rim_top),
    )?;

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
        let line = state.active_lyric_text().1.to_string();
        let text_rect = RectF::new(title_x, body.y + 2.0, title_w, body.h - 4.0);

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
            color.a *= (0.18 + 0.82 * ease).clamp(0.0, 1.0);

            renderer.push_clip(text_rect);
            renderer.draw_lyric_text(
                &line,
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
) -> Result<()> {
    let dock_y = body.y + 8.0;
    let dock_h = 31.0;
    let left_pad = 12.0;

    // Right utility capsule (Settings + Collapse)
    let util_w = 60.0;
    let util_rect = RectF::new(body.x + body.w - left_pad - util_w, dock_y, util_w, dock_h);
    renderer.draw_rounded_card(util_rect, 10.5, tokens.nav_dock_bg, Some(tokens.nav_dock_rim))?;

    let gear_rect = RectF::new(util_rect.x + 2.5, dock_y + 2.5, 26.0, dock_h - 5.0);
    let collapse_rect = RectF::new(util_rect.x + 31.5, dock_y + 2.5, 26.0, dock_h - 5.0);

    state.hit_regions.push(HitRegion {
        rect: gear_rect,
        action: HitAction::ToggleSettings,
    });
    state.hit_regions.push(HitRegion {
        rect: collapse_rect,
        action: HitAction::Collapse,
    });

    let settings_t = state.spring_settings.value.clamp(0.0, 1.0);
    let gear_hover = state.hover_t(HitAction::ToggleSettings);
    let gear_press = state.press_t(HitAction::ToggleSettings);
    if settings_t > 0.01 || gear_hover > 0.01 {
        let inset = gear_press * 1.0;
        let gr = RectF::new(
            gear_rect.x + inset,
            gear_rect.y + inset,
            gear_rect.w - inset * 2.0,
            gear_rect.h - inset * 2.0,
        );
        let ft = lerp_color(
            lerp_color(
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
                tokens.card_hover_top,
                gear_hover,
            ),
            tokens.accent_soft_top,
            settings_t,
        );
        let fb = lerp_color(
            lerp_color(
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
                tokens.card_hover_bottom,
                gear_hover,
            ),
            tokens.accent_soft_bottom,
            settings_t,
        );
        let rt = lerp_color(tokens.card_rim_top, tokens.accent_stroke, settings_t);
        renderer.draw_glass_card(gr, 8.0, ft, fb, rt, tokens.card_rim_bottom)?;
    }
    draw_gear_icon(
        renderer,
        gear_rect.x + gear_rect.w * 0.5,
        gear_rect.y + gear_rect.h * 0.5,
        6.0,
        lerp_color(
            lerp_color(tokens.text_secondary, tokens.text_primary, gear_hover),
            tokens.accent,
            settings_t,
        ),
    )?;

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

    let visible_tabs = state.visible_tabs();
    let inner_pad = 3.0;
    let nav_y = dock_rect.y + 2.5;
    let nav_h = dock_h - 5.0;
    let available_w = (dock_rect.w - inner_pad * 2.0).max(120.0);
    let gap = 3.0;
    let ideal_widths: Vec<f32> = visible_tabs
        .iter()
        .map(|t| (t.label().len() as f32 * 6.3 + 20.0).max(46.0))
        .collect();
    let total_ideal: f32 =
        ideal_widths.iter().sum::<f32>() + gap * (visible_tabs.len().saturating_sub(1) as f32);
    let scale = if total_ideal > available_w && total_ideal > 0.0 {
        (available_w - gap * (visible_tabs.len().saturating_sub(1) as f32))
            / ideal_widths.iter().sum::<f32>()
    } else {
        1.0
    };

    let mut tab_rects = Vec::with_capacity(visible_tabs.len());
    let mut cur_x = dock_rect.x + inner_pad;
    for (idx, tab) in visible_tabs.iter().enumerate() {
        let tab_w = (ideal_widths[idx] * scale).max(40.0);
        let tab_rect = RectF::new(cur_x, nav_y, tab_w, nav_h);
        tab_rects.push(tab_rect);
        cur_x += tab_w + gap;

        state.hit_regions.push(HitRegion {
            rect: tab_rect,
            action: HitAction::SelectTab(*tab),
        });

        if *tab == state.active_tab {
            state.tab_pill_target = Some((tab_rect.x, tab_rect.w));
            if !state.tab_pill_init {
                state.tab_pill_x.set(tab_rect.x);
                state.tab_pill_w.set(tab_rect.w);
                state.tab_pill_init = true;
            }
        }

        let is_active = !state.settings_open && state.active_tab == *tab;
        let hover_t = state.hover_t(HitAction::SelectTab(*tab));
        if !is_active && hover_t > 0.01 {
            let mut hc = tokens.nav_pill_hover;
            hc.a *= hover_t;
            renderer.draw_rounded_card(tab_rect, 8.0, hc, None)?;
        }
    }

    // Draw the gliding active tab pill + subtle glowing accent underline inside the dock
    let pill_alpha = (1.0 - settings_t).clamp(0.0, 1.0);
    if state.tab_pill_init && pill_alpha > 0.01 {
        let pt = tokens.with_alpha(pill_alpha);
        let pill_rect = RectF::new(
            state.tab_pill_x.value,
            nav_y,
            state.tab_pill_w.value.max(30.0),
            nav_h,
        );
        renderer.draw_glass_card(
            pill_rect,
            8.0,
            pt.nav_pill_active_top,
            pt.nav_pill_active_bottom,
            pt.card_rim_top,
            pt.card_rim_bottom,
        )?;
        let ind_w = (pill_rect.w * 0.38).clamp(12.0, 22.0);
        let ind_rect = RectF::new(
            pill_rect.x + (pill_rect.w - ind_w) * 0.5,
            pill_rect.y + pill_rect.h - 2.2,
            ind_w,
            1.8,
        );
        renderer.draw_rounded_card(ind_rect, 0.9, pt.accent, None)?;
    }

    // Tab labels
    for (idx, tab) in visible_tabs.iter().enumerate() {
        let tab_rect = tab_rects[idx];
        let is_active = !state.settings_open && state.active_tab == *tab;
        let hover_t = state.hover_t(HitAction::SelectTab(*tab));
        let text_color = if is_active {
            tokens.text_primary
        } else {
            lerp_color(tokens.text_muted, tokens.text_secondary, hover_t)
        };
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

    let content = RectF::new(
        body.x + 16.0,
        body.y + metrics::NAV_BAR_HEIGHT + 10.0,
        body.w - 32.0,
        body.h - metrics::NAV_BAR_HEIGHT - 22.0,
    );

    renderer.push_clip(content);
    let t = state.spring_tab.value.clamp(0.0, 1.0);
    let ease = t * t * (3.0 - 2.0 * t);

    if ease >= 0.995 {
        if state.settings_open {
            settings::draw_settings_view(renderer, state, tokens, content)?;
        } else {
            draw_tab_content(renderer, state, tokens, content, state.active_tab, true)?;
        }
    } else {
        let alpha = (0.14 + 0.86 * ease).clamp(0.0, 1.0);
        let in_tokens = tokens.with_alpha(alpha);
        let dx = if state.settings_open {
            0.0
        } else {
            state.tab_dir * 16.0 * (1.0 - ease)
        };
        let dy = if state.settings_open {
            (1.0 - ease) * 8.0
        } else {
            0.0
        };
        let scale = 0.982 + 0.018 * ease;

        renderer.set_local_transform(
            dx,
            dy,
            scale,
            content.x + content.w * 0.5,
            content.y + content.h * 0.5,
        );
        if state.settings_open {
            settings::draw_settings_view(renderer, state, &in_tokens, content)?;
        } else {
            draw_tab_content(renderer, state, &in_tokens, content, state.active_tab, true)?;
        }
        renderer.reset_local_transform();
    }
    renderer.pop_clip();

    Ok(())
}

fn draw_tab_content(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    tab: TabId,
    interactive: bool,
) -> Result<()> {
    let hit_start = state.hit_regions.len();
    match tab {
        TabId::Controls => controls::draw_controls_tab(renderer, state, tokens, content)?,
        TabId::Lyrics => lyrics::draw_lyrics_tab(renderer, state, tokens, content)?,
        TabId::Power => power::draw_power_tab(renderer, state, tokens, content)?,
        TabId::Stats => stats::draw_stats_tab(renderer, state, tokens, content)?,
        TabId::Clipboard => clipboard::draw_clipboard_tab(renderer, state, tokens, content)?,
        TabId::Today => today::draw_today_tab(renderer, state, tokens, content)?,
        TabId::Apps => apps::draw_apps_tab(renderer, state, tokens, content)?,
        TabId::Wallpaper => wallpaper::draw_wallpaper_tab(renderer, state, tokens, content)?,
        TabId::Shelf => shelf::draw_shelf_tab(renderer, state, tokens, content)?,
    }
    if !interactive {
        state.hit_regions.truncate(hit_start);
    }
    Ok(())
}
