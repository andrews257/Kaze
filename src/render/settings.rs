use crate::config::{ACCENT_PRESETS, Posture, VisibilityMode};
use crate::render::{lerp_color, GlassRenderer, TextAlign};
use crate::state::{ActiveDrag, AppState, HitAction, HitRegion, RectF};
use crate::theme::{rgb_with_alpha, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;
use windows::core::Result;

/// Clean glassmorphism Settings view: Visibility, Posture, single Glass Frost slider, and Accent.
pub fn draw_settings_view(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let col_gap = 14.0;
    let left_w = (content.w - col_gap) * 0.50;
    let right_w = content.w - col_gap - left_w;

    let left_x = content.x;
    let right_x = content.x + left_w + col_gap;

    // --- Left Column: Visibility & Fullscreen Behavior ---
    renderer.draw_text(
        "Visibility & Fullscreen Behavior",
        &renderer.font_label,
        RectF::new(left_x, content.y, left_w, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let modes = [
        VisibilityMode::SmartFullscreenHide,
        VisibilityMode::AlwaysVisible,
        VisibilityMode::AutoHideTopHover,
    ];
    let mut y = content.y + 26.0;
    for mode in modes {
        let card = RectF::new(left_x, y, left_w, 64.0);
        let active = state.config.visibility_mode == mode;
        let action = HitAction::SetVisibility(mode);

        state.hit_regions.push(HitRegion { rect: card, action });
        renderer.draw_interactive_card(state, card, 12.0, active, action, tokens)?;

        renderer.draw_text(
            mode.label(),
            &renderer.font_label,
            RectF::new(card.x + 12.0, card.y + 8.0, card.w - 24.0, 18.0),
            if active {
                tokens.accent
            } else {
                tokens.text_primary
            },
            TextAlign::LeftCenter,
        )?;

        renderer.draw_text(
            mode.description(),
            &renderer.font_small,
            RectF::new(card.x + 12.0, card.y + 27.0, card.w - 24.0, 32.0),
            tokens.text_secondary,
            TextAlign::LeftTop,
        )?;

        y += 71.0;
    }

    // Live fullscreen detector indicator
    let fs_pill = RectF::new(left_x, y + 3.0, left_w, 30.0);
    renderer.draw_glass_card(
        fs_pill,
        9.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        if state.fullscreen_active {
            "Detector: Fullscreen / maximized active"
        } else {
            "Detector: Desktop / windowed"
        },
        &renderer.font_small,
        RectF::new(fs_pill.x + 12.0, fs_pill.y, fs_pill.w - 24.0, fs_pill.h),
        if state.fullscreen_active {
            tokens.accent
        } else {
            tokens.text_secondary
        },
        TextAlign::LeftCenter,
    )?;

    // Launch on Windows startup toggle
    let startup_card = RectF::new(left_x, y + 40.0, left_w, 36.0);
    let startup_on = state.config.launch_on_startup;
    state.hit_regions.push(HitRegion {
        rect: startup_card,
        action: HitAction::ToggleLaunchOnStartup,
    });
    renderer.draw_interactive_card(
        state,
        startup_card,
        10.0,
        startup_on,
        HitAction::ToggleLaunchOnStartup,
        tokens,
    )?;
    renderer.draw_text(
        "Launch on Windows startup",
        &renderer.font_small,
        RectF::new(
            startup_card.x + 12.0,
            startup_card.y,
            startup_card.w - 64.0,
            startup_card.h,
        ),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        if startup_on { "On" } else { "Off" },
        &renderer.font_label,
        RectF::new(
            startup_card.x + startup_card.w - 54.0,
            startup_card.y,
            42.0,
            startup_card.h,
        ),
        if startup_on {
            tokens.accent
        } else {
            tokens.text_muted
        },
        TextAlign::RightCenter,
    )?;

    // --- Right Column: Posture, Glass Frost Slider & Accent Personality ---
    renderer.draw_text(
        "Posture & Frosted Glass",
        &renderer.font_label,
        RectF::new(right_x, content.y, right_w, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let half_w = (right_w - 8.0) * 0.5;
    for (idx, posture) in [Posture::Notch, Posture::FloatingPill].iter().enumerate() {
        let btn = RectF::new(
            right_x + idx as f32 * (half_w + 8.0),
            content.y + 26.0,
            half_w,
            32.0,
        );
        let active = state.config.posture == *posture;
        let action = HitAction::SetPosture(*posture);
        state.hit_regions.push(HitRegion { rect: btn, action });
        renderer.draw_interactive_card(state, btn, 10.0, active, action, tokens)?;
        renderer.draw_text(
            posture.label(),
            &renderer.font_small,
            btn,
            if active {
                tokens.accent
            } else {
                tokens.text_primary
            },
            TextAlign::Center,
        )?;
    }

    // Single clean Glass Frost slider
    let frost_pct = (state.config.glass_frost * 100.0).round() as i32;
    let slider_card = RectF::new(right_x, content.y + 66.0, right_w, 60.0);
    renderer.draw_glass_card(
        slider_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    renderer.draw_text(
        "Glass Frost",
        &renderer.font_small,
        RectF::new(slider_card.x + 12.0, slider_card.y + 8.0, 120.0, 18.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &format!("{}%", frost_pct),
        &renderer.font_mono,
        RectF::new(
            slider_card.x + slider_card.w - 64.0,
            slider_card.y + 8.0,
            52.0,
            18.0,
        ),
        tokens.accent,
        TextAlign::RightCenter,
    )?;

    let track = RectF::new(
        slider_card.x + 14.0,
        slider_card.y + 35.0,
        slider_card.w - 28.0,
        10.0,
    );
    let track_hit = RectF::new(track.x - 4.0, track.y - 8.0, track.w + 8.0, 26.0);
    state.frost_slider_rect = Some(track);
    state.hit_regions.push(HitRegion {
        rect: track_hit,
        action: HitAction::FrostSlider,
    });

    renderer.draw_sunken_field(track, 5.0, tokens)?;
    let fill_w = (track.w * state.config.glass_frost).max(10.0);
    renderer.draw_rounded_card(
        RectF::new(track.x, track.y, fill_w, track.h),
        5.0,
        tokens.accent,
        None,
    )?;

    let thumb_x = (track.x + track.w * state.config.glass_frost)
        .clamp(track.x + 5.0, track.x + track.w - 5.0);
    let thumb_y = track.y + track.h * 0.5;
    let frost_boost = if state.active_drag == Some(ActiveDrag::Frost) {
        1.0
    } else {
        state.hover_t(HitAction::FrostSlider)
    };
    let fr = 7.0 + frost_boost * 2.0;
    unsafe {
        let thumb_brush = renderer.solid_brush(tokens.text_primary)?;
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: thumb_x,
                    y: thumb_y,
                },
                radiusX: fr,
                radiusY: fr,
            },
            &thumb_brush,
        );
    }

    // Accent color picker
    renderer.draw_text(
        "Accent Personality",
        &renderer.font_label,
        RectF::new(right_x, content.y + 140.0, right_w, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let swatch_card = RectF::new(right_x, content.y + 165.0, right_w, 102.0);
    renderer.draw_glass_card(
        swatch_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let swatch_r = 11.0;
    let gap = 8.0;
    let start_x = swatch_card.x + 14.0;
    let row_y = swatch_card.y + 26.0;

    for (i, (_name, color)) in ACCENT_PRESETS.iter().enumerate() {
        let cx = start_x + swatch_r + i as f32 * (swatch_r * 2.0 + gap);
        let hit = RectF::new(cx - 13.0, row_y - 13.0, 26.0, 26.0);
        state.hit_regions.push(HitRegion {
            rect: hit,
            action: HitAction::SelectAccent(*color),
        });

        let selected = state.config.accent == *color;
        let hovered = state.hover_action == Some(HitAction::SelectAccent(*color));
        unsafe {
            let fill = renderer.solid_brush(rgb_with_alpha(*color, 1.0))?;
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: row_y },
                    radiusX: swatch_r,
                    radiusY: swatch_r,
                },
                &fill,
            );
            if selected || hovered {
                let ring = renderer.solid_brush(if selected {
                    tokens.text_primary
                } else {
                    tokens.text_secondary
                })?;
                renderer.rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: row_y },
                        radiusX: swatch_r + 3.0,
                        radiusY: swatch_r + 3.0,
                    },
                    &ring,
                    1.5,
                    None,
                );
            }
        }
    }

    // Custom hex input glass button
    let hex_btn = RectF::new(
        swatch_card.x + 12.0,
        swatch_card.y + 56.0,
        swatch_card.w - 24.0,
        32.0,
    );
    state.hit_regions.push(HitRegion {
        rect: hex_btn,
        action: HitAction::OpenCustomHexPrompt,
    });
    let hex_hover = state.hover_t(HitAction::OpenCustomHexPrompt);
    if state.hex_error || state.hex_input_active {
        renderer.draw_glass_card(
            hex_btn,
            9.0,
            tokens.nav_pill_active_top,
            tokens.nav_pill_active_bottom,
            if state.hex_error {
                tokens.danger
            } else {
                tokens.accent_stroke
            },
            tokens.card_rim_bottom,
        )?;
    } else if hex_hover > 0.01 {
        renderer.draw_rounded_card(
            hex_btn,
            9.0,
            lerp_color(tokens.surface_sunken, tokens.card_hover_top, hex_hover * 0.5),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, hex_hover)),
        )?;
    } else {
        renderer.draw_sunken_field(hex_btn, 9.0, tokens)?;
    }

    let hex_label = if state.hex_input_active {
        format!("Type hex: #{} (Enter to apply)", state.hex_buffer)
    } else {
        format!("Custom Hex: {} (click to edit)", state.config.accent.to_hex())
    };
    renderer.draw_text(
        &hex_label,
        &renderer.font_mono,
        hex_btn,
        if state.hex_error {
            tokens.danger
        } else {
            tokens.text_primary
        },
        TextAlign::Center,
    )?;

    Ok(())
}
