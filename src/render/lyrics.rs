use crate::config::{LyricsBackdrop, LyricsLayout};
use crate::render::{
    controls::format_mm_ss, icons, lerp_color, GlassRenderer, TextAlign,
};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::theme::{metrics, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::core::Result;

/// Renders the dedicated Apple Music–style Lyrics view in either:
/// - `LyricsLayout::Stacked`: liquid-mesh lyrics stage on top + compact bottom player bar;
/// - `LyricsLayout::Split`: unified liquid-mesh stage with album art & controls on the left
///   and left-aligned scrolling lyrics on the right.
pub fn draw_lyrics_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    layout: LyricsLayout,
    moving_cover: Option<RectF>,
) -> Result<()> {
    match layout {
        LyricsLayout::Stacked => draw_stacked_lyrics_tab(renderer, state, tokens, content),
        LyricsLayout::Split => draw_split_lyrics_tab(renderer, state, tokens, content, moving_cover),
    }
}

fn draw_stacked_lyrics_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let gap = 10.0;
    let bar_h = 68.0;
    let stage = RectF::new(
        content.x,
        content.y,
        content.w,
        (content.h - bar_h - gap).max(160.0),
    );
    let bar = RectF::new(content.x, stage.y + stage.h + gap, content.w, bar_h);

    let view_alpha = (tokens.text_primary.a / 0.97).clamp(0.0, 1.0);
    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);

    let clip_rect = RectF::new(
        stage.x + 14.0,
        stage.y + 8.0,
        (stage.w - 28.0).max(80.0),
        (stage.h - 16.0).max(40.0),
    );
    renderer.push_clip(clip_rect);
    let result = draw_stacked_scrolling_lyrics(
        renderer, state, tokens, clip_rect, view_alpha, ambient,
    );
    renderer.pop_clip();
    result?;

    draw_bottom_bar(renderer, state, tokens, bar, false)?;
    Ok(())
}

/// Renders true edge-to-edge fullscreen Lyrics with no shell chrome, menu, or tabs.
/// The ambient color field fills the entire monitor (including the top edge in OLED mode)
/// while lyrics and player controls animate smoothly on entry/exit and Split↔Stacked switches.
pub fn draw_fullscreen_lyrics(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    full: RectF,
) -> Result<()> {
    let p = state.lyrics_fs_progress.clamp(0.0, 1.0);
    let ease = p * p * (3.0 - 2.0 * p);
    if ease <= 0.002 {
        return Ok(());
    }
    let oled = tokens.oled_t >= 0.5;
    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);
    let base = if oled {
        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: ease }
    } else {
        D2D1_COLOR_F { r: 0.035, g: 0.04, b: 0.055, a: ease }
    };
    renderer.draw_rounded_card(full, 0.0, base, None)?;
    // Always pass `oled = false` in fullscreen so lights flow all the way to the top edge
    // instead of reserving a pure-black notch blending band.
    draw_fullbleed_lyrics_mesh(renderer, state, full, 0.0, ease, ambient, false)?;

    // Choose a balanced vector scale so lyrics & art feel lush at 1080p, 1440p, and 4K
    // without recreating DirectWrite font formats on resize.
    let base_s = (full.w / 920.0).min(full.h / 540.0).clamp(1.0, 2.4);
    let entry_s = 0.91 + 0.09 * ease;
    let s = base_s * entry_s;
    let vw = full.w / base_s;
    let vh = full.h / base_s;
    let cx = full.x + full.w * 0.5;
    let cy = full.y + full.h * 0.5 + (1.0 - ease) * 14.0;
    let ox = cx - vw * s * 0.5;
    let oy = cy - vh * s * 0.5;

    let hit_start = state.hit_regions.len();
    state.media_seek_rect = None;

    let current_layout = state.config.lyrics_layout;
    let t = state.spring_tab.value.clamp(0.0, 1.0);
    let tab_ease = t * t * (3.0 - 2.0 * t);
    let prev_layout = match state.previous_view {
        Some(crate::state::PanelView::Lyrics(old)) if old != current_layout && t < 0.999 => Some(old),
        _ => None,
    };
    let dir = state.tab_dir;

    let prev = renderer.push_scale_translate(s, ox, oy);
    let layout_res = (|| -> Result<()> {
        if let Some(old_layout) = prev_layout {
            // Outgoing layout: gentle fade + opposite slide + subtle shrink
            let out_alpha = ((1.0 - tab_ease) * ease).clamp(0.0, 1.0);
            if out_alpha > 0.01 {
                let out_hit_start = state.hit_regions.len();
                let out_prev_seek = state.media_seek_rect;
                let out_s = 1.0 - 0.03 * tab_ease;
                let out_dx = -dir * 26.0 * tab_ease;
                let mtx = renderer.push_scale_translate(
                    out_s,
                    vw * 0.5 * (1.0 - out_s) + out_dx,
                    vh * 0.5 * (1.0 - out_s),
                );
                let out_res = renderer.fade(RectF::new(0.0, 0.0, vw, vh), out_alpha, || {
                    draw_fs_layout_content(renderer, state, tokens, vw, vh, old_layout, ambient, out_alpha)
                });
                renderer.restore_transform(mtx);
                state.hit_regions.truncate(out_hit_start);
                state.media_seek_rect = out_prev_seek;
                out_res?;
            }
            // Incoming layout: gentle fade-in + slide from target side
            let in_alpha = (tab_ease * ease).clamp(0.0, 1.0);
            let in_hit_start = state.hit_regions.len();
            let in_s = 0.97 + 0.03 * tab_ease;
            let in_dx = dir * 26.0 * (1.0 - tab_ease);
            let mtx = renderer.push_scale_translate(
                in_s,
                vw * 0.5 * (1.0 - in_s) + in_dx,
                vh * 0.5 * (1.0 - in_s),
            );
            let in_res = renderer.fade(RectF::new(0.0, 0.0, vw, vh), in_alpha, || {
                draw_fs_layout_content(renderer, state, tokens, vw, vh, current_layout, ambient, in_alpha)
            });
            renderer.restore_transform(mtx);
            if t < 0.6 {
                state.hit_regions.truncate(in_hit_start);
            }
            in_res
        } else {
            renderer.fade(RectF::new(0.0, 0.0, vw, vh), ease, || {
                draw_fs_layout_content(renderer, state, tokens, vw, vh, current_layout, ambient, ease)
            })
        }
    })();
    renderer.restore_transform(prev);

    // Transform newly emitted hit regions & seek rect from virtual coords to screen DIPs.
    if state.lyrics_fullscreen && p > 0.7 {
        for hr in &mut state.hit_regions[hit_start..] {
            hr.rect = RectF::new(
                ox + hr.rect.x * s,
                oy + hr.rect.y * s,
                hr.rect.w * s,
                hr.rect.h * s,
            );
        }
        if let Some(seek) = state.media_seek_rect {
            state.media_seek_rect = Some(RectF::new(
                ox + seek.x * s,
                oy + seek.y * s,
                seek.w * s,
                seek.h * s,
            ));
        }
    } else {
        state.hit_regions.truncate(hit_start);
        state.media_seek_rect = None;
    }
    layout_res?;

    // Auto-hiding top-right edge controls: [Split/Stack] [Exit Fullscreen]
    let hud_alpha = (state.lyrics_fs_hud_alpha * ease).clamp(0.0, 1.0);
    if hud_alpha > 0.01 {
        let btn_w = 36.0;
        let btn_h = 32.0;
        let btn_gap = 8.0;
        let exit_rect = RectF::new(full.x + full.w - 20.0 - btn_w, full.y + 18.0, btn_w, btn_h);
        let layout_rect = RectF::new(exit_rect.x - btn_gap - btn_w, exit_rect.y, btn_w, btn_h);
        let is_split = current_layout == LyricsLayout::Split;
        let hud_bounds = RectF::new(layout_rect.x - 4.0, layout_rect.y - 4.0, btn_w * 2.0 + btn_gap + 8.0, btn_h + 8.0);
        renderer.fade(hud_bounds, hud_alpha, || {
            draw_fs_edge_button(renderer, state, tokens, layout_rect, HitAction::ToggleLyricsLayout)?;
            let lay_h = state.hover_t(HitAction::ToggleLyricsLayout);
            let lay_col = lerp_color(tokens.text_secondary, tokens.text_primary, 0.55 + lay_h * 0.45);
            icons::draw_lyrics_layout(
                renderer,
                layout_rect.x + layout_rect.w * 0.5,
                layout_rect.y + layout_rect.h * 0.5,
                is_split,
                lay_col,
            )?;

            draw_fs_edge_button(renderer, state, tokens, exit_rect, HitAction::ToggleLyricsFullscreen)?;
            let exit_h = state.hover_t(HitAction::ToggleLyricsFullscreen);
            let exit_col = lerp_color(tokens.text_secondary, tokens.text_primary, 0.55 + exit_h * 0.45);
            icons::draw_lyrics_fullscreen(
                renderer,
                exit_rect.x + exit_rect.w * 0.5,
                exit_rect.y + exit_rect.h * 0.5,
                true,
                exit_col,
            )
        })?;
    }
    Ok(())
}

fn draw_fs_layout_content(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    vw: f32,
    vh: f32,
    layout: LyricsLayout,
    ambient: D2D1_COLOR_F,
    view_alpha: f32,
) -> Result<()> {
    match layout {
        LyricsLayout::Split => {
            let pad_x = (vw * 0.06).clamp(32.0, 84.0);
            let pad_y = (vh * 0.06).clamp(26.0, 58.0);
            let content = RectF::new(pad_x, pad_y, (vw - pad_x * 2.0).max(400.0), (vh - pad_y * 2.0).max(260.0));
            let left_pane = split_pane(content);
            let art = split_art_rect(content);
            draw_split_controls_pane(renderer, state, tokens, left_pane, art, view_alpha, ambient, None)?;

            let right_x = content.x + left_pane.w + 22.0;
            let lyrics_clip = RectF::new(
                right_x,
                content.y + 8.0,
                (content.x + content.w - right_x).max(220.0),
                (content.h - 16.0).max(160.0),
            );
            renderer.push_clip(lyrics_clip);
            let r = draw_split_scrolling_lyrics(renderer, state, tokens, lyrics_clip, view_alpha, ambient);
            renderer.pop_clip();
            r
        }
        LyricsLayout::Stacked => {
            let pad_x = (vw * 0.08).clamp(36.0, 120.0);
            let pad_top = (vh * 0.06).clamp(24.0, 56.0);
            let pad_bot = (vh * 0.04).clamp(18.0, 34.0);
            let gap = 14.0;
            let bar_h = 68.0;
            let bar_w = (vw - pad_x * 2.0).min(860.0).max(420.0);
            let bar_x = (vw - bar_w) * 0.5;
            let stage_h = (vh - pad_top - pad_bot - bar_h - gap).max(180.0);
            let stage = RectF::new(pad_x, pad_top, (vw - pad_x * 2.0).max(320.0), stage_h);
            let bar = RectF::new(bar_x, stage.y + stage.h + gap, bar_w, bar_h);

            renderer.push_clip(stage);
            let r = draw_stacked_scrolling_lyrics(renderer, state, tokens, stage, view_alpha, ambient);
            renderer.pop_clip();
            r?;
            draw_bottom_bar(renderer, state, tokens, bar, true)
        }
    }
}

fn draw_fs_edge_button(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    action: HitAction,
) -> Result<()> {
    state.hit_regions.push(HitRegion { rect, action });
    let h = state.hover_t(action);
    let fill = D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.08 + h * 0.14,
    };
    let rim = D2D1_COLOR_F {
        r: tokens.card_rim_top.r,
        g: tokens.card_rim_top.g,
        b: tokens.card_rim_top.b,
        a: (0.16 + h * 0.24).clamp(0.0, 1.0),
    };
    renderer.draw_rounded_card(rect, 10.0, fill, Some(rim))
}

fn draw_split_lyrics_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    moving_cover: Option<RectF>,
) -> Result<()> {
    let view_alpha = (tokens.text_primary.a / 0.97).clamp(0.0, 1.0);
    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);

    // Subtle top-right layout & fullscreen toggle icons (unobtrusive until hovered, matching Apple Music)
    let util_y = content.y + 12.0;
    let inset = (content.w + 32.0 - state.anim_w).max(0.0) * 0.5;
    let right_edge = content.x + content.w - 14.0 - inset;
    let layout_rect = RectF::new(right_edge - 24.0, util_y, 24.0, 22.0);
    let fs_rect = RectF::new(layout_rect.x - 28.0, util_y, 24.0, 22.0);
    draw_fullscreen_toggle_button(renderer, state, tokens, fs_rect, true)?;
    draw_layout_toggle_button(renderer, state, tokens, layout_rect, true)?;

    // Left half: artwork, centered track info, inline scrubber, and minimal transport
    let left_pane = split_pane(content);
    let art = split_art_rect(content);
    draw_split_controls_pane(renderer, state, tokens, left_pane, art, view_alpha, ambient, moving_cover)?;

    let right_x = content.x + left_pane.w + 6.0;
    let lyrics_clip = RectF::new(
        right_x,
        content.y + 8.0,
        (content.x + content.w - 18.0 - right_x).max(220.0),
        (content.h - 16.0).max(160.0),
    );
    // Scale the column as a unit while space opens up, retaining all line breaks.
    let scale = if moving_cover.is_some() {
        (1.0 - (inset - 20.0).max(0.0) / lyrics_clip.w).clamp(0.65, 1.0)
    } else {
        1.0
    };
    let prev = renderer.push_scale_at(scale, right_x, lyrics_clip.y);
    renderer.push_clip(lyrics_clip);
    let result = draw_split_scrolling_lyrics(renderer, state, tokens, lyrics_clip, view_alpha, ambient);
    renderer.pop_clip();
    renderer.restore_transform(prev);
    result?;

    Ok(())
}

/// Full-bleed, bottom-weighted dark liquid color pool for OLED Black Lyrics mode.
/// Keeps the upper bezel edge (`y <= body_y`) pure #000000 with zero hard cut.
pub fn draw_oled_lyrics_backdrop(
    renderer: &GlassRenderer,
    state: &AppState,
    full: RectF,
    body_y: f32,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
) -> Result<()> {
    draw_fullbleed_lyrics_mesh(renderer, state, full, body_y, view_alpha, ambient, true)
}

/// Full-bleed edge-to-edge liquid color pool for Liquid Glass Lyrics mode,
/// softly attenuated across the top nav strip so tab labels stay crisp.
pub fn draw_glass_lyrics_backdrop(
    renderer: &GlassRenderer,
    state: &AppState,
    full: RectF,
    body_y: f32,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
) -> Result<()> {
    draw_fullbleed_lyrics_mesh(renderer, state, full, body_y, view_alpha, ambient, false)
}

fn draw_fullbleed_lyrics_mesh(
    renderer: &GlassRenderer,
    state: &AppState,
    full: RectF,
    body_y: f32,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
    oled: bool,
) -> Result<()> {
    if view_alpha <= 0.005 {
        return Ok(());
    }
    let palette = renderer.lyrics_palette(ambient);
    let pulse = if state.live.media.playing {
        state.liquid_pulse.clamp(0.0, 1.0)
    } else {
        0.0
    };

    if state.config.lyrics_backdrop == LyricsBackdrop::Silk {
        return renderer.draw_apple_fluid_mesh(
            state,
            full,
            body_y,
            view_alpha,
            oled,
            &palette,
            state.liquid_phase,
            pulse,
        );
    }

    let (s1, c1) = state.liquid_phase.sin_cos();
    let (s2, c2) = (state.liquid_phase * 2.0).sin_cos();

    let top_floor = if oled { body_y + 12.0 } else { body_y };
    let avail_h = (full.h - top_floor).max(60.0);

    let mut g_top = palette.mid;
    g_top.a = if oled { 0.0 } else { 0.075 };
    let mut g_mid = if oled {
        palette.mid
    } else {
        lerp_color(palette.mid, palette.light_a, 0.45)
    };
    g_mid.a = if oled { 0.18 } else { 0.24 };
    let shade = 0.5 + 0.5 * s1;
    let mut g_bot = lerp_color(palette.light_a, palette.light_b, shade);
    g_bot.a = if oled { 0.24 } else { 0.23 };
    let mid_x = full.x + full.w * 0.5;

    let (py1, ry1, a1, py2, ry2, a2, py3, ry3, a3) = if oled {
        (
            top_floor + avail_h * (0.76 + 0.07 * s1),
            avail_h * (0.68 + pulse * 0.08),
            0.22 + pulse * 0.06,
            top_floor + avail_h * (0.80 - 0.07 * c1),
            avail_h * (0.70 + pulse * 0.08),
            0.21 + pulse * 0.06,
            top_floor + avail_h * (0.68 - 0.06 * c2),
            avail_h * (0.62 + pulse * 0.07),
            0.19 + pulse * 0.05,
        )
    } else {
        (
            top_floor + avail_h * (0.42 + 0.11 * s1),
            avail_h * (0.72 + pulse * 0.09),
            0.24 + pulse * 0.07,
            top_floor + avail_h * (0.74 - 0.11 * c1),
            avail_h * (0.74 + pulse * 0.09),
            0.23 + pulse * 0.06,
            top_floor + avail_h * (0.48 - 0.09 * c2),
            avail_h * (0.66 + pulse * 0.08),
            0.21 + pulse * 0.06,
        )
    };

    let dark_scale = if oled { 0.45 } else { 1.0 };
    let dark_a = D2D1_COLOR_F {
        r: palette.dark_a.r * dark_scale,
        g: palette.dark_a.g * dark_scale,
        b: palette.dark_a.b * dark_scale,
        a: palette.dark_a.a,
    };
    let dark_b = D2D1_COLOR_F {
        r: palette.dark_b.r * dark_scale,
        g: palette.dark_b.g * dark_scale,
        b: palette.dark_b.b * dark_scale,
        a: palette.dark_b.a,
    };
    let dark_c = lerp_color(dark_a, dark_b, 0.5);
    let (dpy1, dry1, da1, dpy2, dry2, da2, dpy3, dry3, da3) = if oled {
        (
            top_floor + avail_h * (0.64 + 0.08 * s2),
            avail_h * (0.50 + pulse * 0.14),
            0.30 + pulse * 0.06,
            top_floor + avail_h * (0.78 - 0.07 * c1),
            avail_h * (0.52 + pulse * 0.14),
            0.28 + pulse * 0.06,
            top_floor + avail_h * (0.70 + 0.06 * s1),
            avail_h * (0.44 + pulse * 0.12),
            0.24 + pulse * 0.05,
        )
    } else {
        (
            top_floor + avail_h * (0.34 + 0.11 * s2),
            avail_h * (0.60 + pulse * 0.16),
            0.38 + pulse * 0.08,
            top_floor + avail_h * (0.76 - 0.11 * c1),
            avail_h * (0.58 + pulse * 0.16),
            0.36 + pulse * 0.08,
            top_floor + avail_h * (0.54 + 0.10 * s1),
            avail_h * (0.50 + pulse * 0.14),
            0.28 + pulse * 0.06,
        )
    };

    let pools: [(D2D1_COLOR_F, f32, f32, f32, f32, f32); 6] = [
        (palette.light_a, full.x + full.w * (0.24 + 0.12 * c1), py1, full.w * (0.58 + pulse * 0.08), ry1, a1),
        (palette.light_b, full.x + full.w * (0.76 - 0.12 * s1), py2, full.w * (0.58 + pulse * 0.08), ry2, a2),
        (palette.mid, full.x + full.w * (0.50 + 0.15 * s2), py3, full.w * (0.54 + pulse * 0.07), ry3, a3),
        (dark_a, full.x + full.w * (0.72 - 0.13 * c1), dpy1, full.w * (0.48 + pulse * 0.14), dry1, da1),
        (dark_b, full.x + full.w * (0.28 + 0.13 * s1), dpy2, full.w * (0.46 + pulse * 0.14), dry2, da2),
        (dark_c, mid_x + c2 * full.w * 0.10, dpy3, full.w * (0.40 + pulse * 0.12), dry3, da3),
    ];

    renderer.draw_lyrics_mesh_bitmap(full, body_y, view_alpha, oled, g_top, g_mid, g_bot, &pools)
}

fn draw_stacked_scrolling_lyrics(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    clip_rect: RectF,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
) -> Result<()> {
    let stage_cx = clip_rect.x + clip_rect.w * 0.5;
    let stage_cy = clip_rect.y + clip_rect.h * 0.5;
    let active_cy = clip_rect.y + clip_rect.h * 0.33;
    let text_w = (clip_rect.w - 40.0).max(160.0);
    let scroll = state.lyric_scroll_pos;
    let lines = &state.live.lyrics.lines;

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
        return Ok(());
    }

    if !state.config.lyrics_enabled {
        let mut head_col = tokens.text_primary;
        head_col.a *= 0.90 * view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "Lyrics are disabled",
            &renderer.font_lyric_active,
            RectF::new(stage_cx - text_w * 0.5, stage_cy - 38.0, text_w, 32.0),
            head_col,
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Turn on synced lyrics to follow along",
            &renderer.font_small,
            RectF::new(stage_cx - text_w * 0.5, stage_cy - 4.0, text_w, 18.0),
            sub_col,
            TextAlign::Center,
        )?;
        let btn_w = 138.0;
        let btn_h = 30.0;
        let btn_rect = RectF::new(stage_cx - btn_w * 0.5, stage_cy + 24.0, btn_w, btn_h);
        state.hit_regions.push(HitRegion {
            rect: btn_rect,
            action: HitAction::EnableLyrics,
        });
        renderer.draw_interactive_card(
            state,
            btn_rect,
            btn_h * 0.5,
            true,
            HitAction::EnableLyrics,
            tokens,
        )?;
        let mut label_col = tokens.accent_text;
        label_col.a *= view_alpha;
        renderer.draw_text(
            "Turn on Lyrics",
            &renderer.font_label,
            btn_rect,
            label_col,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    if state.is_lyrics_loading() {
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

    let lo = (scroll - 1.6).max(0.0) as usize;
    let hi = ((scroll + 4.6) as usize).min(lines.len());
    let count = hi.saturating_sub(lo).min(10);
    let mut extra_h = [0.0f32; 10];
    let mut raw_heights = [32.0f32; 10];
    for idx in 0..count {
        let i = lo + idx;
        let rel = i as f32 - scroll;
        let focus = (1.0 - rel.abs()).clamp(0.0, 1.0);
        let focus_ease = focus * focus * (3.0 - 2.0 * focus);
        let scale = 0.79 + 0.21 * focus_ease;
        let raw_h = if lines[i].text.is_empty() {
            28.0
        } else {
            renderer
                .measure_lyric_wrapped_height(&lines[i].text, &renderer.font_lyric_active, text_w)
                .max(28.0)
        };
        raw_heights[idx] = raw_h;
        extra_h[idx] = (raw_h - 32.0).max(0.0) * scale;
    }
    let wrap_shift = |idx: usize| {
        let fi = (lo + idx) as f32;
        let mut shift = 0.0f32;
        for (k, &eh) in extra_h.iter().take(count).enumerate() {
            if eh <= 0.5 {
                continue;
            }
            let fk = (lo + k) as f32;
            let sep = (fi - fk).clamp(-1.0, 1.0) * 0.5 * eh;
            let anchor_sep = (fk - scroll).clamp(-1.0, 1.0) * 0.5 * eh;
            shift += sep - anchor_sep;
        }
        shift
    };

    for idx in 0..count {
        let i = lo + idx;
        let line = &lines[i];
        let rel = i as f32 - scroll;
        if !(-1.60..=3.60).contains(&rel) {
            continue;
        }
        let y = lyric_row_y(active_cy, rel) + wrap_shift(idx);
        let focus = (1.0 - rel.abs()).clamp(0.0, 1.0);
        let focus_ease = focus * focus * (3.0 - 2.0 * focus);
        let row_alpha = lyric_row_alpha(rel, focus_ease) * row_edge_fade(y, clip_rect) * view_alpha;
        if row_alpha <= 0.015 {
            continue;
        }

        if line.text.is_empty() {
            draw_instrumental_wave(
                renderer, state, tokens, ambient, stage_cx, y, 168.0, row_alpha,
            )?;
        } else {
            let scale = 0.79 + 0.21 * focus_ease;
            let action = HitAction::SeekLyricLine(i);
            let can_seek = state.can_seek_media();
            let hov = if can_seek { state.hover_t(action) } else { 0.0 };
            let rect_h = (raw_heights[idx] + 12.0).max(64.0);
            let line_rect = RectF::new(stage_cx - text_w * 0.5, y - rect_h * 0.5, text_w, rect_h);

            if can_seek {
                let hit_h = (raw_heights[idx] * scale + 14.0).clamp(28.0, rect_h);
                let top = (y - hit_h * 0.5).max(clip_rect.y);
                let bot = (y + hit_h * 0.5).min(clip_rect.y + clip_rect.h);
                if bot - top > 10.0 {
                    state.hit_regions.push(HitRegion {
                        rect: RectF::new(line_rect.x, top, line_rect.w, bot - top),
                        action,
                    });
                }
                if hov > 0.01 {
                    let mut pill = tokens.text_primary;
                    pill.a = 0.065 * hov * view_alpha;
                    renderer.draw_rounded_card(
                        RectF::new(line_rect.x - 10.0, top, line_rect.w + 20.0, bot - top),
                        10.0,
                        pill,
                        None,
                    )?;
                }
            }

            let base_text = lerp_color(tokens.text_secondary, tokens.text_primary, (focus_ease + hov * 0.45).clamp(0.0, 1.0));
            let mut color = lerp_color(base_text, ambient, focus_ease * 0.05);
            color.a = (row_alpha + hov * 0.28 * view_alpha).clamp(0.0, 1.0);

            let prev = renderer.push_scale_at(scale, stage_cx, y);
            let result = renderer.draw_lyric_text(
                &line.text,
                &renderer.font_lyric_active,
                line_rect,
                color,
                TextAlign::Center,
                focus_ease,
            );
            renderer.restore_transform(prev);
            result?;
        }
    }

    Ok(())
}

fn draw_split_scrolling_lyrics(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    clip_rect: RectF,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
) -> Result<()> {
    let text_x = clip_rect.x + 2.0;
    let text_w = (clip_rect.w - 44.0).clamp(200.0, 426.0);
    let stage_cy = clip_rect.y + clip_rect.h * 0.5;
    let active_cy = clip_rect.y + clip_rect.h * 0.43;
    let lyric_font = &renderer.font_lyric_split;
    let wave_w = 148.0;
    let wave_cx = text_x + wave_w * 0.5;

    let scroll = state.lyric_scroll_pos;
    let lines = &state.live.lyrics.lines;

    if !state.live.media.active {
        let mut head_col = tokens.text_secondary;
        head_col.a *= view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "Nothing playing",
            lyric_font,
            RectF::new(text_x, stage_cy - 26.0, text_w, 34.0),
            head_col,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Play music to view live synced lyrics",
            &renderer.font_small,
            RectF::new(text_x, stage_cy + 12.0, text_w, 18.0),
            sub_col,
            TextAlign::LeftCenter,
        )?;
        return Ok(());
    }

    if !state.config.lyrics_enabled {
        let mut head_col = tokens.text_primary;
        head_col.a *= 0.90 * view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "Lyrics are disabled",
            lyric_font,
            RectF::new(text_x, stage_cy - 42.0, text_w, 36.0),
            head_col,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Turn on synced lyrics to follow along",
            &renderer.font_small,
            RectF::new(text_x, stage_cy - 4.0, text_w, 18.0),
            sub_col,
            TextAlign::LeftCenter,
        )?;
        let btn_w = 138.0;
        let btn_h = 30.0;
        let btn_rect = RectF::new(text_x, stage_cy + 24.0, btn_w, btn_h);
        state.hit_regions.push(HitRegion {
            rect: btn_rect,
            action: HitAction::EnableLyrics,
        });
        renderer.draw_interactive_card(
            state,
            btn_rect,
            btn_h * 0.5,
            true,
            HitAction::EnableLyrics,
            tokens,
        )?;
        let mut label_col = tokens.accent_text;
        label_col.a *= view_alpha;
        renderer.draw_text(
            "Turn on Lyrics",
            &renderer.font_label,
            btn_rect,
            label_col,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    if state.is_lyrics_loading() {
        draw_instrumental_wave(
            renderer,
            state,
            tokens,
            ambient,
            text_x + 66.0,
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
            lyric_font,
            RectF::new(text_x, stage_cy + 4.0, text_w, 34.0),
            head_col,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Checking synced lyrics for this track",
            &renderer.font_small,
            RectF::new(text_x, stage_cy + 40.0, text_w, 18.0),
            sub_col,
            TextAlign::LeftCenter,
        )?;
        return Ok(());
    }

    if !state.has_synced_lyrics() {
        let mut head_col = tokens.text_primary;
        head_col.a *= 0.88 * view_alpha;
        let mut sub_col = tokens.text_muted;
        sub_col.a *= view_alpha;
        renderer.draw_text(
            "No synced lyrics for this song",
            lyric_font,
            RectF::new(text_x, stage_cy - 24.0, text_w, 36.0),
            head_col,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Use the controls on the left to skip or switch modes",
            &renderer.font_small,
            RectF::new(text_x, stage_cy + 16.0, text_w, 18.0),
            sub_col,
            TextAlign::LeftCenter,
        )?;
        return Ok(());
    }

    if lines.is_empty() {
        return Ok(());
    }

    let base = scroll.floor() as isize;
    let frac = scroll - base as f32;
    let lo = (base - 5).max(0) as usize;
    let hi = ((base + 6).max(0) as usize).min(lines.len() - 1);
    if lo > hi {
        return Ok(());
    }
    let count = hi - lo + 1;
    let row_gap = 18.0;
    let min_scale = 0.85;

    // Five previous lines, the anchor and six upcoming lines.
    let mut eff_h = [30.0f32; 12];
    let mut focus_eases = [0.0f32; 12];
    let mut scales = [min_scale; 12];
    let mut rels = [0.0f32; 12];

    for idx in 0..count {
        let i = lo + idx;
        let rel = i as f32 - scroll;
        let focus = (1.0 - rel.abs()).clamp(0.0, 1.0);
        let focus_ease = focus * focus * (3.0 - 2.0 * focus);
        let scale = min_scale + (1.0 - min_scale) * focus_ease;
        let raw_h = if lines[i].text.is_empty() {
            28.0
        } else {
            renderer
                .measure_lyric_wrapped_height(&lines[i].text, lyric_font, text_w)
                .max(28.0)
        };
        eff_h[idx] = raw_h * scale;
        focus_eases[idx] = focus_ease;
        scales[idx] = scale;
        rels[idx] = rel;
    }

    let mut ys = [active_cy; 12];
    if base < 0 {
        // Pre-line-0 intro: anchor line 0 below active_cy smoothly
        let d0 = eff_h[0] + row_gap;
        ys[0] = active_cy + (0.0 - scroll) * d0;
        for idx in 1..count {
            ys[idx] = ys[idx - 1] + 0.5 * eff_h[idx - 1] + row_gap + 0.5 * eff_h[idx];
        }
    } else if (base as usize) >= lines.len() {
        let last_idx = count - 1;
        let last_i = lo + last_idx;
        let d_last = eff_h[last_idx] + row_gap;
        ys[last_idx] = active_cy - (scroll - last_i as f32) * d_last;
        for idx in (0..last_idx).rev() {
            ys[idx] = ys[idx + 1] - (0.5 * eff_h[idx + 1] + row_gap + 0.5 * eff_h[idx]);
        }
    } else {
        let anchor_idx = (base as usize) - lo;
        let next_h = if anchor_idx + 1 < count {
            eff_h[anchor_idx + 1]
        } else {
            eff_h[anchor_idx]
        };
        let d_anchor = 0.5 * eff_h[anchor_idx] + row_gap + 0.5 * next_h;
        ys[anchor_idx] = active_cy - frac * d_anchor;
        for idx in (0..anchor_idx).rev() {
            ys[idx] = ys[idx + 1] - (0.5 * eff_h[idx + 1] + row_gap + 0.5 * eff_h[idx]);
        }
        for idx in (anchor_idx + 1)..count {
            ys[idx] = ys[idx - 1] + 0.5 * eff_h[idx - 1] + row_gap + 0.5 * eff_h[idx];
        }
    }

    // Intro instrumental wave before timestamp 0
    if scroll < 0.65 {
        let rel_intro = -1.0 - scroll;
        let y_intro = ys[0] - (0.5 * eff_h[0] + row_gap + 14.0);
        let focus = (1.0 - rel_intro.abs()).clamp(0.0, 1.0);
        let ease = focus * focus * (3.0 - 2.0 * focus);
        let edge_fade = split_edge_fade(y_intro, 24.0, clip_rect);
        let alpha = (ease * edge_fade * view_alpha).clamp(0.0, 1.0);
        if alpha > 0.02 {
            draw_instrumental_wave(
                renderer, state, tokens, ambient, wave_cx, y_intro, wave_w, alpha,
            )?;
        }
    }

    for idx in 0..count {
        let rel = rels[idx];
        if !(-3.8..=5.0).contains(&rel) {
            continue;
        }
        let y = ys[idx];
        let h = eff_h[idx];
        let edge_fade = split_edge_fade(y, h, clip_rect);
        let row_alpha = split_row_alpha(rel, focus_eases[idx]) * edge_fade * view_alpha;
        if row_alpha <= 0.015 {
            continue;
        }

        let line = &lines[lo + idx];
        if line.text.is_empty() {
            draw_instrumental_wave(
                renderer, state, tokens, ambient, wave_cx, y, wave_w, row_alpha,
            )?;
        } else {
            let line_idx = lo + idx;
            let scale = scales[idx];
            let focus_ease = focus_eases[idx];
            let action = HitAction::SeekLyricLine(line_idx);
            let can_seek = state.can_seek_media();
            let hov = if can_seek { state.hover_t(action) } else { 0.0 };

            // Box is unscaled height (`h / scale + 24`), scaled from `(text_x, y)`
            let box_h = (h / scale) + 24.0;
            let line_rect = RectF::new(text_x, y - box_h * 0.5, text_w, box_h);

            if can_seek {
                let hit_h = (h + 12.0).max(26.0);
                let top = (y - hit_h * 0.5).max(clip_rect.y);
                let bot = (y + hit_h * 0.5).min(clip_rect.y + clip_rect.h);
                if bot - top > 10.0 {
                    state.hit_regions.push(HitRegion {
                        rect: RectF::new(text_x, top, text_w, bot - top),
                        action,
                    });
                }
                if hov > 0.01 {
                    let mut pill = tokens.text_primary;
                    pill.a = 0.065 * hov * view_alpha;
                    renderer.draw_rounded_card(
                        RectF::new(text_x - 8.0, top, text_w + 16.0, bot - top),
                        10.0,
                        pill,
                        None,
                    )?;
                }
            }

            let base_text = lerp_color(tokens.text_secondary, tokens.text_primary, (focus_ease + hov * 0.45).clamp(0.0, 1.0));
            let mut color = lerp_color(base_text, ambient, focus_ease * 0.03);
            color.a = (row_alpha + hov * 0.28 * view_alpha).clamp(0.0, 1.0);

            let prev = renderer.push_scale_at(scale, text_x, y);
            let result = renderer.draw_lyric_text(
                &line.text,
                lyric_font,
                line_rect,
                color,
                TextAlign::LeftCenter,
                focus_ease,
            );
            renderer.restore_transform(prev);
            result?;
        }
    }

    Ok(())
}

#[inline]
fn split_row_alpha(rel: f32, focus_ease: f32) -> f32 {
    if rel <= 0.0 {
        if rel >= -1.0 {
            0.34 + 0.66 * focus_ease
        } else if rel >= -2.5 {
            let t = (-rel - 1.0) / 1.5;
            0.34 * (1.0 - t) + 0.22 * t
        } else {
            let fade = (1.0 - ((-rel - 2.5) / 1.3)).clamp(0.0, 1.0);
            0.22 * fade
        }
    } else if rel <= 1.0 {
        0.38 + 0.62 * focus_ease
    } else if rel <= 3.5 {
        let t = (rel - 1.0) / 2.5;
        0.38 * (1.0 - t) + 0.22 * t
    } else {
        let fade = (1.0 - ((rel - 3.5) / 1.5)).clamp(0.0, 1.0);
        0.22 * fade
    }
}

#[inline]
fn split_edge_fade(y: f32, h: f32, clip_rect: RectF) -> f32 {
    let top_edge = (y - h * 0.5) - clip_rect.y;
    let bot_edge = (clip_rect.y + clip_rect.h) - (y + h * 0.5);
    let margin = top_edge.min(bot_edge);
    if margin <= 0.0 {
        0.0
    } else {
        let t = (margin / 44.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

fn split_pane(content: RectF) -> RectF {
    RectF::new(content.x, content.y, (content.w * 0.42).clamp(300.0, 344.0), content.h)
}

pub(super) fn split_art_rect(content: RectF) -> RectF {
    let pane = split_pane(content);
    let size = (pane.h * 0.48).clamp(168.0, 204.0);
    // Reserve the sync row while lyrics load so the cover stays anchored.
    let top = ((pane.h - size - 156.0) * 0.5).max(18.0);
    RectF::new(pane.x + (pane.w - size) * 0.5, pane.y + top, size, size)
}

pub(super) fn draw_cover(renderer: &GlassRenderer, tokens: &ThemeTokens, rect: RectF, radius: f32) -> Result<()> {
    if !renderer.draw_album_art(rect, radius)? {
        renderer.draw_rounded_card(rect, radius, tokens.nav_pill_hover, None)?;
        icons::draw_music_note(renderer, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, tokens.accent)?;
    }
    renderer.draw_rounded_card(rect, radius, D2D1_COLOR_F::default(), Some(tokens.card_rim_top))
}

fn draw_split_controls_pane(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    pane: RectF,
    art_rect: RectF,
    view_alpha: f32,
    ambient: D2D1_COLOR_F,
    moving_cover: Option<RectF>,
) -> Result<()> {
    let has_lyrics = state.has_synced_lyrics();
    let cover = moving_cover.unwrap_or(art_rect);
    let cx = cover.x + cover.w * 0.5;
    let art_size = art_rect.w;

    let glass_glow = (1.0 - tokens.oled_t).clamp(0.0, 1.0);
    if glass_glow > 0.01 {
        let mut glow_in = ambient;
        glow_in.a = 0.22 * view_alpha * glass_glow;
        let mut glow_out = ambient;
        glow_out.a = 0.0;
        renderer.draw_radial_glow(
            cx,
            art_rect.y + art_rect.h * 0.5,
            art_size * 0.72,
            art_size * 0.72,
            glow_in,
            glow_out,
        )?;
    }

    if moving_cover.is_none() {
        draw_cover(renderer, tokens, art_rect, 12.0)?;
    }

    // Centered Title & Artist directly under the artwork (Apple Music style)
    let title_y = cover.y + cover.h + 16.0;
    let info_w = (pane.w - 36.0).max(160.0);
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

    let text_alpha = if moving_cover.is_some() {
        view_alpha * crate::render::smooth(0.45, 0.78, state.expand_progress)
    } else {
        view_alpha
    };
    let mut title_col = tokens.text_primary;
    title_col.a *= text_alpha;
    let mut artist_col = lerp_color(tokens.text_secondary, tokens.text_primary, 0.10);
    artist_col.a *= 0.72 * text_alpha;

    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(cx - info_w * 0.5, title_y, info_w, 21.0),
        title_col,
        TextAlign::Center,
    )?;
    renderer.draw_text(
        artist,
        &renderer.font_small,
        RectF::new(cx - info_w * 0.5, title_y + 21.0, info_w, 17.0),
        artist_col,
        TextAlign::Center,
    )?;

    // Reveal the whole transport only when it fits below the growing cover.
    let bottom = title_y + if has_lyrics { 135.0 } else { 108.0 };
    let room = state.anim_h + pane.y - metrics::NAV_BAR_HEIGHT - 10.0 - bottom;
    let alpha = if moving_cover.is_some() {
        crate::render::smooth(0.0, 40.0, room)
    } else {
        1.0
    };
    let start = state.hit_regions.len();
    renderer.fade(pane, alpha, || {
        // Inline timestamps + sleek progress scrubber matching Apple Music
        let dur = state.live.media.duration_secs;
        let pos = state.current_playback_pos().min(dur.max(0.0));
        let (pos_str, dur_str) = if dur > 0.5 {
            (format_mm_ss(pos), format_mm_ss(dur))
        } else {
            ("--:--".to_string(), "--:--".to_string())
        };
        let row_y = title_y + 52.0;
        let total_scrubber_w = (art_size + 18.0).min(pane.w - 32.0);
        let time_w = 32.0;
        let time_gap = 8.0;
        let bar_w = (total_scrubber_w - (time_w + time_gap) * 2.0).max(80.0);
        let scrubber_x = cx - total_scrubber_w * 0.5;
        let bar_x = scrubber_x + time_w + time_gap;
        let bar_y = row_y + 6.5;

        let mut time_col = tokens.text_secondary;
        time_col.a *= 0.65 * view_alpha;
        renderer.draw_text(
            &pos_str,
            &renderer.font_micro,
            RectF::new(scrubber_x, row_y, time_w, 16.0),
            time_col,
            TextAlign::RightCenter,
        )?;
        renderer.draw_text(
            &dur_str,
            &renderer.font_micro,
            RectF::new(bar_x + bar_w + time_gap, row_y, time_w, 16.0),
            time_col,
            TextAlign::LeftCenter,
        )?;

        let ratio = if dur > 0.5 {
            (pos / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let mut track_col = tokens.text_primary;
        track_col.a = 0.20 * view_alpha;
        let mut fill_col = tokens.text_primary;
        fill_col.a = 0.90 * view_alpha;
        let max_amp = if state.live.media.playing { 3.2 } else { 0.0 };
        renderer.draw_seekable_progress_bar_glass(
            state,
            tokens,
            RectF::new(bar_x, bar_y - 0.25, bar_w, 3.5),
            ratio,
            pos,
            max_amp,
            fill_col,
            track_col,
            fill_col,
            true,
            8.0,
            18.0,
        )?;

        // Minimal clean transport glyphs centered beneath scrubber
        let btn_cy = row_y + 34.0;
        draw_transport_controls(renderer, state, tokens, cx, btn_cy, 34.0, 28.0, 14.0, true)?;

        // Quiet sync nudge below transport if synced lyrics exist
        if has_lyrics {
            let sync_cy = btn_cy + 29.0;
            let minus_rect = RectF::new(cx - 42.0, sync_cy - 10.0, 20.0, 20.0);
            let offset_rect = RectF::new(cx - 19.0, sync_cy - 10.0, 38.0, 20.0);
            let plus_rect = RectF::new(cx + 22.0, sync_cy - 10.0, 20.0, 20.0);
            draw_sync_nudge_controls(
                renderer, state, tokens, minus_rect, offset_rect, plus_rect, true,
            )?;
        }
        Ok(())
    })?;
    if alpha < 0.6 {
        state.hit_regions.truncate(start);
    }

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
    in_fullscreen: bool,
) -> Result<()> {
    let ambient = renderer.cached_art_glow.unwrap_or(tokens.accent);
    let content_cy = bar.y + (bar.h - 14.0) * 0.5;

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
    let play_size = 34.0;
    let skip_size = 28.0;
    let btn_gap = 8.0;
    let prev_x = center_x - play_size * 0.5 - btn_gap - skip_size;
    let next_right = center_x + play_size * 0.5 + btn_gap + skip_size;

    let title_x = art_rect.x + art_rect.w + 10.0;
    let title_w = (prev_x - 14.0 - title_x).max(60.0);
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

    draw_transport_controls(
        renderer, state, tokens, center_x, content_cy, play_size, skip_size, btn_gap, false,
    )?;

    // 3. Right: Timestamp + Sync Nudge (- / offset / +) + Fullscreen & Layout Toggles
    let right_anchor = if in_fullscreen {
        bar.x + bar.w - 10.0
    } else {
        let layout_rect = RectF::new(bar.x + bar.w - 36.0, content_cy - 13.0, 26.0, 26.0);
        draw_layout_toggle_button(renderer, state, tokens, layout_rect, false)?;
        let fs_rect = RectF::new(layout_rect.x - 30.0, content_cy - 13.0, 26.0, 26.0);
        draw_fullscreen_toggle_button(renderer, state, tokens, fs_rect, false)?;
        fs_rect.x
    };

    let has_lyrics = state.has_synced_lyrics();
    let time_right_limit = if has_lyrics {
        let plus_rect = RectF::new(right_anchor - 28.0, content_cy - 10.0, 20.0, 20.0);
        let offset_w = 40.0;
        let offset_rect =
            RectF::new(plus_rect.x - offset_w - 4.0, content_cy - 10.0, offset_w, 20.0);
        let minus_rect = RectF::new(offset_rect.x - 24.0, content_cy - 10.0, 20.0, 20.0);

        draw_sync_nudge_controls(
            renderer, state, tokens, minus_rect, offset_rect, plus_rect, false,
        )?;
        minus_rect.x - 10.0
    } else {
        right_anchor - 10.0
    };

    // Compact position / duration readout between Next and `-`/Layout toggle if space permits
    let dur = state.live.media.duration_secs;
    let pos = state.current_playback_pos().min(dur.max(0.0));
    let time_x = next_right + 12.0;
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

    // 4. Trial wavy progress line along the bottom edge of the bar
    let tl_x = bar.x + 12.0;
    let tl_w = (bar.w - 24.0).max(40.0);
    let tl_y = bar.y + bar.h - 13.0;
    let ratio = if dur > 0.5 {
        (pos / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let max_amp = if state.live.media.playing { 2.0 } else { 0.0 };
    let mut track_col = tokens.text_primary;
    track_col.a *= 0.16;
    renderer.draw_seekable_progress_bar(
        state,
        tokens,
        RectF::new(tl_x, tl_y, tl_w, 3.0),
        ratio,
        pos,
        max_amp,
        tokens.accent,
        track_col,
        tokens.text_primary,
        false,
        6.0,
        11.5,
    )?;

    Ok(())
}

fn draw_transport_controls(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    cx: f32,
    cy: f32,
    play_size: f32,
    skip_size: f32,
    gap: f32,
    monochrome_glass: bool,
) -> Result<()> {
    let play_rect = RectF::new(
        cx - play_size * 0.5,
        cy - play_size * 0.5,
        play_size,
        play_size,
    );
    let prev_rect = RectF::new(
        play_rect.x - gap - skip_size,
        cy - skip_size * 0.5,
        skip_size,
        skip_size,
    );
    let next_rect = RectF::new(
        play_rect.x + play_rect.w + gap,
        cy - skip_size * 0.5,
        skip_size,
        skip_size,
    );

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
        if monochrome_glass {
            let mut bg = tokens.text_primary;
            bg.a = h * 0.12;
            if bg.a > 0.01 {
                renderer.draw_rounded_card(dr, dr.w * 0.5, bg, None)?;
            }
        } else {
            renderer.draw_glass_card(
                dr,
                dr.w * 0.5,
                lerp_color(tokens.card_top, tokens.card_hover_top, h),
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, h),
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, h * 0.35),
                tokens.card_rim_bottom,
            )?;
        }
        icons::draw_skip(
            renderer,
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            is_next,
            lerp_color(tokens.text_secondary, tokens.text_primary, 0.35 + h * 0.65),
        )?;
    }

    state.hit_regions.push(HitRegion {
        rect: play_rect,
        action: HitAction::MediaPlayPause,
    });
    let play_h = state.hover_t(HitAction::MediaPlayPause);
    let play_p = state.press_t(HitAction::MediaPlayPause);
    let p_inset = play_p * 1.3;
    let play_draw = RectF::new(
        play_rect.x + p_inset,
        play_rect.y + p_inset,
        play_rect.w - p_inset * 2.0,
        play_rect.h - p_inset * 2.0,
    );
    let icon_r = play_size * 0.165;
    if monochrome_glass {
        let mut bg = tokens.text_primary;
        bg.a = play_h * 0.14;
        if bg.a > 0.01 {
            renderer.draw_rounded_card(play_draw, play_draw.w * 0.5, bg, None)?;
        }
        let mut icon_col = tokens.text_primary;
        icon_col.a *= 0.90 + play_h * 0.10;
        if state.live.media.playing {
            icons::draw_pause(renderer, cx, cy, icon_r, icon_col)?;
        } else {
            icons::draw_play(renderer, cx + 1.0, cy, icon_r, icon_col)?;
        }
    } else {
        let mut pg_in = tokens.accent;
        pg_in.a = 0.20 + play_h * 0.14;
        let mut pg_out = tokens.accent;
        pg_out.a = 0.0;
        renderer.draw_radial_glow(cx, cy, play_size * 0.76, play_size * 0.76, pg_in, pg_out)?;
        renderer.draw_rounded_card(
            play_draw,
            play_draw.w * 0.5,
            lerp_color(tokens.accent, tokens.text_primary, play_h),
            None,
        )?;
        if state.live.media.playing {
            icons::draw_pause(renderer, cx, cy, icon_r, tokens.accent_text_on)?;
        } else {
            icons::draw_play(renderer, cx + 1.0, cy, icon_r, tokens.accent_text_on)?;
        }
    }
    Ok(())
}

fn draw_ghost_pill(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    radius: f32,
    action: HitAction,
) -> Result<f32> {
    state.hit_regions.push(HitRegion { rect, action });
    let h = state.hover_t(action);
    let p = state.press_t(action);
    let inset = p * 0.9;
    let dr = RectF::new(
        rect.x + inset,
        rect.y + inset,
        rect.w - inset * 2.0,
        rect.h - inset * 2.0,
    );
    let mut bg = tokens.text_primary;
    bg.a = 0.03 + h * 0.12;
    let rim = if h > 0.02 {
        let mut r = tokens.text_primary;
        r.a = 0.14 * h;
        Some(r)
    } else {
        None
    };
    renderer.draw_rounded_card(dr, radius, bg, rim)?;
    Ok(h)
}

fn draw_sync_nudge_controls(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    minus_rect: RectF,
    offset_rect: RectF,
    plus_rect: RectF,
    ghost_style: bool,
) -> Result<()> {
    for (rect, is_plus, act) in [
        (minus_rect, false, HitAction::NudgeLyrics(-1)),
        (plus_rect, true, HitAction::NudgeLyrics(1)),
    ] {
        let h = if ghost_style {
            draw_ghost_pill(renderer, state, tokens, rect, 10.0, act)?
        } else {
            state.hit_regions.push(HitRegion { rect, action: act });
            renderer.draw_interactive_card(state, rect, 10.0, false, act, tokens)?;
            state.hover_t(act)
        };
        icons::draw_plus_minus(
            renderer,
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            is_plus,
            lerp_color(tokens.text_secondary, tokens.text_primary, 0.25 + h * 0.75),
        )?;
    }

    let has_offset = state.lyric_offset_secs.abs() > 0.05;
    let offset_label = if has_offset {
        format!("{:+.1}s", state.lyric_offset_secs)
    } else {
        "Sync".to_string()
    };
    let offset_col = if has_offset {
        if ghost_style {
            tokens.text_primary
        } else {
            tokens.accent_text
        }
    } else if ghost_style {
        let mut c = tokens.text_secondary;
        c.a *= 0.80;
        c
    } else {
        tokens.text_muted
    };
    let nt = state.spring_lyric_nudge.value.clamp(0.0, 1.0);
    if nt < 0.999 {
        let ease = nt * nt * (3.0 - 2.0 * nt);
        let dir = state.lyric_nudge_dir;
        let prev_label = state.lyric_nudge_prev.clone();
        renderer.with_clip(offset_rect, || {
            if let Some(old) = prev_label.as_deref() {
                let mut old_col = offset_col;
                old_col.a *= 1.0 - ease;
                renderer.draw_text(
                    old,
                    &renderer.font_micro,
                    offset_rect.offset(-dir * 10.0 * ease, 0.0),
                    old_col,
                    TextAlign::Center,
                )?;
            }
            let mut in_col = offset_col;
            in_col.a *= ease;
            renderer.draw_text(
                &offset_label,
                &renderer.font_micro,
                offset_rect.offset(dir * 10.0 * (1.0 - ease), 0.0),
                in_col,
                TextAlign::Center,
            )
        })?;
    } else {
        renderer.draw_text(
            &offset_label,
            &renderer.font_micro,
            offset_rect,
            offset_col,
            TextAlign::Center,
        )?;
    }
    Ok(())
}

fn draw_layout_toggle_button(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    is_split: bool,
) -> Result<()> {
    let icon_col = if is_split {
        let h = draw_ghost_pill(renderer, state, tokens, rect, 8.0, HitAction::ToggleLyricsLayout)?;
        lerp_color(tokens.text_secondary, tokens.text_primary, 0.45 + h * 0.55)
    } else {
        state.hit_regions.push(HitRegion {
            rect,
            action: HitAction::ToggleLyricsLayout,
        });
        renderer.draw_interactive_card(
            state,
            rect,
            8.0,
            false,
            HitAction::ToggleLyricsLayout,
            tokens,
        )?;
        let h = state.hover_t(HitAction::ToggleLyricsLayout);
        lerp_color(tokens.text_secondary, tokens.text_primary, h)
    };
    icons::draw_lyrics_layout(
        renderer,
        rect.x + rect.w * 0.5,
        rect.y + rect.h * 0.5,
        is_split,
        icon_col,
    )?;
    Ok(())
}

fn draw_fullscreen_toggle_button(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    is_split: bool,
) -> Result<()> {
    let icon_col = if is_split {
        let h = draw_ghost_pill(renderer, state, tokens, rect, 8.0, HitAction::ToggleLyricsFullscreen)?;
        lerp_color(tokens.text_secondary, tokens.text_primary, 0.45 + h * 0.55)
    } else {
        state.hit_regions.push(HitRegion {
            rect,
            action: HitAction::ToggleLyricsFullscreen,
        });
        renderer.draw_interactive_card(
            state,
            rect,
            8.0,
            false,
            HitAction::ToggleLyricsFullscreen,
            tokens,
        )?;
        let h = state.hover_t(HitAction::ToggleLyricsFullscreen);
        lerp_color(tokens.text_secondary, tokens.text_primary, h)
    };
    icons::draw_lyrics_fullscreen(
        renderer,
        rect.x + rect.w * 0.5,
        rect.y + rect.h * 0.5,
        false,
        icon_col,
    )?;
    Ok(())
}
