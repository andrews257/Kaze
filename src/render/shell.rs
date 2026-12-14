use crate::render::{
    apps, clipboard, controls, draw_chevron_up, draw_gear_icon, icons, power, settings, shelf,
    stats, today, wallpaper, GlassRenderer, TextAlign,
};
use crate::state::{AppState, HitAction, HitRegion, RectF, TabId};
use crate::theme::{metrics, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::core::Result;

/// Renders the compact notch: blank thin frosted glass when idle, or sleek Now Playing pill when media is active.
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
        if state.hover_action == Some(HitAction::ExpandPill) {
            let hover_fill = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.08,
            };
            renderer.draw_rounded_card(
                RectF::new(body.x + 2.0, body.y + 1.0, body.w - 4.0, body.h - 3.0),
                6.0,
                hover_fill,
                None,
            )?;
        }
        return Ok(());
    }

    // Active media compact pill (only shown when width has morphed enough to fit cleanly)
    if body.w < 210.0 {
        return Ok(());
    }

    let art_rect = RectF::new(body.x + 8.0, body.y + (body.h - 24.0) * 0.5, 24.0, 24.0);
    if !renderer.draw_album_art(art_rect, 6.0)? {
        renderer.draw_rounded_card(art_rect, 6.0, tokens.nav_pill_hover, None)?;
        icons::draw_music_note(
            renderer,
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            tokens.accent,
        )?;
    }

    // Mini Play/Pause toggle button on the right
    let pp_rect = RectF::new(body.x + body.w - 52.0, body.y + (body.h - 22.0) * 0.5, 22.0, 22.0);
    state.hit_regions.push(HitRegion {
        rect: pp_rect,
        action: HitAction::MediaPlayPause,
    });
    let pp_hover = state.hover_action == Some(HitAction::MediaPlayPause);
    if pp_hover {
        renderer.draw_rounded_card(pp_rect, 11.0, tokens.nav_pill_active_top, None)?;
    }
    if state.live.media.playing {
        icons::draw_pause(
            renderer,
            pp_rect.x + pp_rect.w * 0.5,
            pp_rect.y + pp_rect.h * 0.5,
            4.0,
            tokens.text_primary,
        )?;
    } else {
        icons::draw_play(
            renderer,
            pp_rect.x + pp_rect.w * 0.5 + 0.8,
            pp_rect.y + pp_rect.h * 0.5,
            4.2,
            tokens.text_primary,
        )?;
    }

    // Track title
    let title_x = art_rect.x + art_rect.w + 8.0;
    let title_w = (pp_rect.x - 6.0 - title_x).max(40.0);
    renderer.draw_text(
        &state.live.media.title,
        &renderer.font_label,
        RectF::new(title_x, body.y, title_w, body.h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    // Subtle live audio bars on far right (static dots when paused, reactive when playing)
    let bars_x = body.x + body.w - 24.0;
    let cy = body.y + body.h * 0.5;
    let peak = state.live.audio.peak;
    for i in 0..3 {
        let phase_h = if state.live.media.playing {
            let w = ((state.wave_phase + i as f32 * 1.3).sin() * 0.5 + 0.5) * 6.0;
            4.0 + w + peak * 7.0
        } else {
            3.5
        };
        let bh = phase_h.clamp(3.0, 14.0);
        let color = if i == 1 && state.live.media.playing {
            tokens.accent
        } else {
            tokens.text_secondary
        };
        renderer.draw_rounded_card(
            RectF::new(bars_x + i as f32 * 4.5, cy - bh * 0.5, 2.4, bh),
            1.2,
            color,
            None,
        )?;
    }

    Ok(())
}

/// Renders the expanded top navigation bar and either Settings or the active Section tab.
pub fn draw_expanded_shell(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    body: RectF,
) -> Result<()> {
    let nav_y = body.y + 8.0;
    let nav_h = 28.0;
    let left_pad = 12.0;

    let collapse_rect = RectF::new(body.x + body.w - 38.0, nav_y, 26.0, nav_h);
    let gear_rect = RectF::new(body.x + body.w - 68.0, nav_y, 26.0, nav_h);

    state.hit_regions.push(HitRegion {
        rect: gear_rect,
        action: HitAction::ToggleSettings,
    });
    state.hit_regions.push(HitRegion {
        rect: collapse_rect,
        action: HitAction::Collapse,
    });

    if state.settings_open {
        renderer.draw_glass_card(
            gear_rect,
            8.0,
            tokens.accent_soft_top,
            tokens.accent_soft_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    } else if state.hover_action == Some(HitAction::ToggleSettings) {
        renderer.draw_glass_card(
            gear_rect,
            8.0,
            tokens.card_hover_top,
            tokens.card_hover_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
    }
    draw_gear_icon(
        renderer,
        gear_rect.x + gear_rect.w * 0.5,
        gear_rect.y + gear_rect.h * 0.5,
        6.2,
        if state.settings_open {
            tokens.accent
        } else {
            tokens.text_secondary
        },
    )?;

    if state.hover_action == Some(HitAction::Collapse) {
        renderer.draw_glass_card(
            collapse_rect,
            8.0,
            tokens.card_hover_top,
            tokens.card_hover_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
    }
    draw_chevron_up(
        renderer,
        collapse_rect.x + collapse_rect.w * 0.5,
        collapse_rect.y + collapse_rect.h * 0.5,
        4.2,
        tokens.text_secondary,
    )?;

    // Single-line horizontal glass tab pills
    let available_w = (gear_rect.x - 10.0) - (body.x + left_pad);
    let gap = 4.0;
    let ideal_widths: Vec<f32> = TabId::ALL
        .iter()
        .map(|t| (t.label().len() as f32 * 6.3 + 20.0).max(46.0))
        .collect();
    let total_ideal: f32 = ideal_widths.iter().sum::<f32>() + gap * (TabId::ALL.len() as f32 - 1.0);
    let scale = if total_ideal > available_w && total_ideal > 0.0 {
        (available_w - gap * (TabId::ALL.len() as f32 - 1.0))
            / ideal_widths.iter().sum::<f32>()
    } else {
        1.0
    };

    let mut cur_x = body.x + left_pad;
    for (idx, tab) in TabId::ALL.iter().enumerate() {
        let tab_w = (ideal_widths[idx] * scale).max(42.0);
        let tab_rect = RectF::new(cur_x, nav_y, tab_w, nav_h);
        cur_x += tab_w + gap;

        let is_active = !state.settings_open && state.active_tab == *tab;
        let is_hover = state.hover_action == Some(HitAction::SelectTab(*tab));

        state.hit_regions.push(HitRegion {
            rect: tab_rect,
            action: HitAction::SelectTab(*tab),
        });

        if is_active {
            renderer.draw_glass_card(
                tab_rect,
                9.0,
                tokens.nav_pill_active_top,
                tokens.nav_pill_active_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
        } else if is_hover {
            renderer.draw_rounded_card(tab_rect, 9.0, tokens.nav_pill_hover, None)?;
        }

        let text_color = if is_active {
            tokens.text_primary
        } else if is_hover {
            tokens.text_secondary
        } else {
            tokens.text_muted
        };
        renderer.draw_text(
            tab.label(),
            &renderer.font_small,
            tab_rect,
            text_color,
            TextAlign::Center,
        )?;
    }

    // Subtle hairline separator under tab bar
    unsafe {
        let sep_brush = renderer.solid_brush(tokens.card_rim_bottom)?;
        let y = body.y + metrics::NAV_BAR_HEIGHT;
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: body.x + 14.0,
                y,
            },
            D2D_POINT_2F {
                x: body.x + body.w - 14.0,
                y,
            },
            &sep_brush,
            1.0,
            None,
        );
    }

    let content = RectF::new(
        body.x + 16.0,
        body.y + metrics::NAV_BAR_HEIGHT + 10.0,
        body.w - 32.0,
        body.h - metrics::NAV_BAR_HEIGHT - 22.0,
    );

    if state.settings_open {
        settings::draw_settings_view(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Controls {
        controls::draw_controls_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Power {
        power::draw_power_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Stats {
        stats::draw_stats_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Clipboard {
        clipboard::draw_clipboard_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Today {
        today::draw_today_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Apps {
        apps::draw_apps_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Wallpaper {
        wallpaper::draw_wallpaper_tab(renderer, state, tokens, content)?;
    } else if state.active_tab == TabId::Shelf {
        shelf::draw_shelf_tab(renderer, state, tokens, content)?;
    } else {
        draw_section_preview_card(renderer, state, tokens, content)?;
    }

    Ok(())
}

/// Glassmorphism preview card for sections not yet implemented.
fn draw_section_preview_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let tab = state.active_tab;
    renderer.draw_glass_card(
        content,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let pad_x = content.x + 18.0;
    let inner_w = (content.w - 36.0).max(80.0);

    renderer.draw_text(
        &format!("{} — Section {}", tab.label(), tab.section_number()),
        &renderer.font_title,
        RectF::new(pad_x, content.y + 14.0, inner_w, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    if content.h > 84.0 {
        renderer.draw_text(
            tab.summary(),
            &renderer.font_body,
            RectF::new(pad_x, content.y + 42.0, inner_w, 40.0),
            tokens.text_secondary,
            TextAlign::LeftTop,
        )?;
    }

    if content.h > 118.0 {
        let btn = RectF::new(pad_x, content.y + content.h - 42.0, 178.0, 28.0);
        let hovered = state.hover_action == Some(HitAction::ToggleSettings);
        state.hit_regions.push(HitRegion {
            rect: btn,
            action: HitAction::ToggleSettings,
        });
        if hovered {
            renderer.draw_glass_card(
                btn,
                9.0,
                tokens.accent,
                tokens.accent,
                tokens.card_rim_top,
                tokens.accent_stroke,
            )?;
        } else {
            renderer.draw_glass_card(
                btn,
                9.0,
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )?;
        }
        renderer.draw_text(
            "Customize glass & accent",
            &renderer.font_small,
            btn,
            if hovered {
                tokens.accent_text_on
            } else {
                tokens.accent
            },
            TextAlign::Center,
        )?;
    }

    Ok(())
}
