use crate::config::{ACCENT_PRESETS, AppearanceMode, Posture, VisibilityMode};
use crate::render::{lerp_color, GlassRenderer, TextAlign};
use crate::state::{ActiveDrag, AppState, HitAction, HitRegion, RectF};
use crate::sys::updater::UpdateStatus;
use crate::theme::{rgb_with_alpha, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;
use windows::core::Result;

/// Clean glassmorphism Settings view for app preferences, updates, clipboard, and weather privacy.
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

    // --- Left Column: Visibility, Startup & Clipboard History ---
    let update_action = match &state.update_status {
        UpdateStatus::Available(candidate) => {
            renderer.draw_text(
                &format!("v{} found - install?", candidate.version),
                &renderer.font_micro,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.accent,
                TextAlign::LeftCenter,
            )?;
            let install = RectF::new(left_x + left_w - 110.0, content.y, 56.0, 20.0);
            let later = RectF::new(left_x + left_w - 50.0, content.y, 50.0, 20.0);
            for (rect, action, label) in [
                (install, HitAction::InstallUpdate, "Install"),
                (later, HitAction::DismissUpdate, "Later"),
            ] {
                state.hit_regions.push(HitRegion { rect, action });
                renderer.draw_interactive_card(state, rect, 7.0, false, action, tokens)?;
                renderer.draw_text(
                    label,
                    &renderer.font_micro,
                    rect,
                    tokens.text_primary,
                    TextAlign::Center,
                )?;
            }
            None
        }
        UpdateStatus::Checking => {
            renderer.draw_text(
                "Visibility & Fullscreen Behavior",
                &renderer.font_label,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;
            draw_update_status_button(
                renderer,
                state,
                RectF::new(left_x + left_w - 112.0, content.y, 112.0, 20.0),
                "Checking...",
                tokens,
            )?;
            None
        }
        UpdateStatus::Installing => {
            renderer.draw_text(
                "Installing update...",
                &renderer.font_micro,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.accent,
                TextAlign::LeftCenter,
            )?;
            draw_update_status_button(
                renderer,
                state,
                RectF::new(left_x + left_w - 112.0, content.y, 112.0, 20.0),
                "Please wait",
                tokens,
            )?;
            None
        }
        UpdateStatus::UpToDate => {
            renderer.draw_text(
                "Visibility & Fullscreen Behavior",
                &renderer.font_label,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;
            Some("Up to date")
        }
        UpdateStatus::Failed(error) => {
            renderer.draw_text(
                error,
                &renderer.font_micro,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.danger,
                TextAlign::LeftCenter,
            )?;
            Some("Try again")
        }
        UpdateStatus::Idle => {
            renderer.draw_text(
                "Visibility & Fullscreen Behavior",
                &renderer.font_label,
                RectF::new(left_x, content.y, left_w - 118.0, 20.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;
            Some("Check for updates")
        }
    };
    if let Some(label) = update_action {
        let rect = RectF::new(left_x + left_w - 112.0, content.y, 112.0, 20.0);
        state.hit_regions.push(HitRegion {
            rect,
            action: HitAction::CheckForUpdates,
        });
        renderer.draw_interactive_card(
            state,
            rect,
            7.0,
            false,
            HitAction::CheckForUpdates,
            tokens,
        )?;
        renderer.draw_text(
            label,
            &renderer.font_micro,
            rect,
            tokens.text_primary,
            TextAlign::Center,
        )?;
    }

    let modes = [
        VisibilityMode::SmartFullscreenHide,
        VisibilityMode::AlwaysVisible,
        VisibilityMode::AutoHideTopHover,
    ];
    let mut y = content.y + 24.0;
    for mode in modes {
        let card = RectF::new(left_x, y, left_w, 56.0);
        let active = state.config.visibility_mode == mode;
        let action = HitAction::SetVisibility(mode);

        state.hit_regions.push(HitRegion { rect: card, action });
        renderer.draw_interactive_card(state, card, 12.0, active, action, tokens)?;

        renderer.draw_text(
            mode.label(),
            &renderer.font_label,
            RectF::new(card.x + 12.0, card.y + 6.0, card.w - 24.0, 17.0),
            if active {
                tokens.accent
            } else {
                tokens.text_primary
            },
            TextAlign::LeftCenter,
        )?;

        renderer.draw_text(
            mode.description(),
            &renderer.font_micro,
            RectF::new(card.x + 12.0, card.y + 24.0, card.w - 24.0, 28.0),
            tokens.text_secondary,
            TextAlign::LeftTop,
        )?;

        y += 62.0;
    }

    // Live fullscreen detector indicator
    let fs_pill = RectF::new(left_x, y, left_w, 28.0);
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
    let startup_card = RectF::new(left_x, fs_pill.y + 34.0, left_w, 34.0);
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

    // Clipboard History card (opt-in local storage control)
    let clip_y = startup_card.y + 42.0;
    let clip_h = (content.y + content.h - clip_y).max(96.0);
    let clip_card = RectF::new(left_x, clip_y, left_w, clip_h);
    renderer.draw_glass_card(
        clip_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let clip_on = state.config.clipboard_enabled;
    renderer.draw_text(
        "Clipboard History",
        &renderer.font_label,
        RectF::new(clip_card.x + 12.0, clip_card.y + 8.0, clip_card.w - 88.0, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    let clip_tog = RectF::new(clip_card.x + clip_card.w - 64.0, clip_card.y + 8.0, 52.0, 22.0);
    state.hit_regions.push(HitRegion {
        rect: clip_tog,
        action: HitAction::ToggleClipboardEnabled,
    });
    renderer.draw_interactive_card(
        state,
        clip_tog,
        7.0,
        clip_on,
        HitAction::ToggleClipboardEnabled,
        tokens,
    )?;
    renderer.draw_text(
        if clip_on { "On" } else { "Off" },
        &renderer.font_small,
        clip_tog,
        if clip_on {
            tokens.accent
        } else {
            tokens.text_muted
        },
        TextAlign::Center,
    )?;

    renderer.draw_text(
        "Saves copied text & images locally on this PC",
        &renderer.font_micro,
        RectF::new(clip_card.x + 12.0, clip_card.y + 33.0, clip_card.w - 24.0, 15.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        "in %APPDATA%\\Kaze\\clipboard. Off by default.",
        &renderer.font_micro,
        RectF::new(clip_card.x + 12.0, clip_card.y + 47.0, clip_card.w - 24.0, 15.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    let clr_clip = RectF::new(clip_card.x + 12.0, clip_card.y + clip_card.h - 32.0, 108.0, 24.0);
    let clr_hover = state.hover_t(HitAction::ClearUnpinnedClips);
    state.hit_regions.push(HitRegion {
        rect: clr_clip,
        action: HitAction::ClearUnpinnedClips,
    });
    renderer.draw_interactive_card(
        state,
        clr_clip,
        7.0,
        false,
        HitAction::ClearUnpinnedClips,
        tokens,
    )?;
    renderer.draw_text(
        "Clear History",
        &renderer.font_micro,
        clr_clip,
        lerp_color(tokens.text_secondary, tokens.danger, clr_hover),
        TextAlign::Center,
    )?;

    renderer.draw_text(
        &format!("{} saved", state.live.clipboard.len()),
        &renderer.font_micro,
        RectF::new(
            clr_clip.x + clr_clip.w + 8.0,
            clr_clip.y,
            clip_card.x + clip_card.w - (clr_clip.x + clr_clip.w + 20.0),
            24.0,
        ),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    // --- Right Column: Posture, Appearance, Glass Frost, Accent, and Weather & Location Privacy ---
    renderer.draw_text(
        "Posture & Appearance",
        &renderer.font_label,
        RectF::new(right_x, content.y, right_w - 108.0, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &format!("Version {}", env!("CARGO_PKG_VERSION")),
        &renderer.font_micro,
        RectF::new(right_x + right_w - 100.0, content.y, 100.0, 20.0),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    let half_w = (right_w - 8.0) * 0.5;
    for (idx, posture) in [Posture::Notch, Posture::FloatingPill].iter().enumerate() {
        let btn = RectF::new(
            right_x + idx as f32 * (half_w + 8.0),
            content.y + 24.0,
            half_w,
            30.0,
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

    for (idx, mode) in [AppearanceMode::LiquidGlass, AppearanceMode::OledBlack]
        .iter()
        .enumerate()
    {
        let btn = RectF::new(
            right_x + idx as f32 * (half_w + 8.0),
            content.y + 60.0,
            half_w,
            30.0,
        );
        let active = state.config.appearance_mode == *mode;
        let action = HitAction::SetAppearanceMode(*mode);
        state.hit_regions.push(HitRegion { rect: btn, action });
        renderer.draw_interactive_card(state, btn, 10.0, active, action, tokens)?;
        renderer.draw_text(
            mode.label(),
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

    // Glass Frost slider (in Liquid Glass) or OLED Black summary (in OLED Black)
    let slider_card = RectF::new(right_x, content.y + 96.0, right_w, 56.0);
    renderer.draw_glass_card(
        slider_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let oled_alpha = tokens.oled_t.clamp(0.0, 1.0);
    let glass_alpha = (1.0 - oled_alpha).clamp(0.0, 1.0);

    if oled_alpha > 0.01 {
        let ot = tokens.with_alpha(oled_alpha);
        renderer.draw_text(
            "OLED Black Mode",
            &renderer.font_small,
            RectF::new(slider_card.x + 12.0, slider_card.y + 9.0, 160.0, 17.0),
            ot.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "#000000",
            &renderer.font_mono,
            RectF::new(
                slider_card.x + slider_card.w - 76.0,
                slider_card.y + 9.0,
                64.0,
                17.0,
            ),
            ot.accent,
            TextAlign::RightCenter,
        )?;
        renderer.draw_text(
            "Pure black backdrop · borderless floating text",
            &renderer.font_micro,
            RectF::new(
                slider_card.x + 12.0,
                slider_card.y + 30.0,
                slider_card.w - 24.0,
                16.0,
            ),
            ot.text_secondary,
            TextAlign::LeftCenter,
        )?;
    }

    if glass_alpha > 0.01 {
        let gt = tokens.with_alpha(glass_alpha);
        let frost_pct = (state.config.glass_frost * 100.0).round() as i32;
        renderer.draw_text(
            "Glass Frost",
            &renderer.font_small,
            RectF::new(slider_card.x + 12.0, slider_card.y + 7.0, 120.0, 17.0),
            gt.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            &format!("{}%", frost_pct),
            &renderer.font_mono,
            RectF::new(
                slider_card.x + slider_card.w - 64.0,
                slider_card.y + 7.0,
                52.0,
                17.0,
            ),
            gt.accent,
            TextAlign::RightCenter,
        )?;

        let track = RectF::new(
            slider_card.x + 14.0,
            slider_card.y + 33.0,
            slider_card.w - 28.0,
            10.0,
        );
        if state.config.appearance_mode == AppearanceMode::LiquidGlass {
            let track_hit = RectF::new(track.x - 4.0, track.y - 8.0, track.w + 8.0, 26.0);
            state.frost_slider_rect = Some(track);
            state.hit_regions.push(HitRegion {
                rect: track_hit,
                action: HitAction::FrostSlider,
            });
        }

        renderer.draw_sunken_field(track, 5.0, &gt)?;
        let fill_w = (track.w * state.config.glass_frost).max(10.0);
        renderer.draw_rounded_card(
            RectF::new(track.x, track.y, fill_w, track.h),
            5.0,
            gt.accent,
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
            let thumb_brush = renderer.solid_brush(gt.text_primary)?;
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
    }

    // Accent color picker
    renderer.draw_text(
        "Accent Personality",
        &renderer.font_label,
        RectF::new(right_x, content.y + 160.0, right_w, 18.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let swatch_card = RectF::new(right_x, content.y + 182.0, right_w, 84.0);
    renderer.draw_glass_card(
        swatch_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let swatch_r = 10.5;
    let gap = 8.0;
    let start_x = swatch_card.x + 14.0;
    let row_y = swatch_card.y + 22.0;

    for (i, (_name, color)) in ACCENT_PRESETS.iter().enumerate() {
        let cx = start_x + swatch_r + i as f32 * (swatch_r * 2.0 + gap);
        let hit = RectF::new(cx - 13.0, row_y - 13.0, 26.0, 26.0);
        state.hit_regions.push(HitRegion {
            rect: hit,
            action: HitAction::SelectAccent(*color),
        });

        let selected = !state.config.accent_from_wallpaper && state.config.accent == *color;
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

    // "Wallpaper" auto-accent toggle pill on the right of the swatch row
    let wp_btn = RectF::new(
        swatch_card.x + swatch_card.w - 108.0,
        row_y - 12.0,
        96.0,
        24.0,
    );
    let wp_active = state.config.accent_from_wallpaper;
    state.hit_regions.push(HitRegion {
        rect: wp_btn,
        action: HitAction::UseWallpaperAccent,
    });
    renderer.draw_interactive_card(
        state,
        wp_btn,
        8.0,
        wp_active,
        HitAction::UseWallpaperAccent,
        tokens,
    )?;
    let wp_dot_color = state
        .live
        .active_wallpaper_accent
        .unwrap_or(state.config.accent);
    unsafe {
        let dot_brush = renderer.solid_brush(rgb_with_alpha(wp_dot_color, 1.0))?;
        renderer.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: wp_btn.x + 12.0,
                    y: row_y,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &dot_brush,
        );
    }
    renderer.draw_text(
        "Wallpaper",
        &renderer.font_micro,
        RectF::new(wp_btn.x + 21.0, wp_btn.y, wp_btn.w - 26.0, wp_btn.h),
        if wp_active {
            tokens.accent
        } else {
            tokens.text_secondary
        },
        TextAlign::LeftCenter,
    )?;

    // Custom hex input glass button
    let hex_btn = RectF::new(
        swatch_card.x + 12.0,
        swatch_card.y + 46.0,
        swatch_card.w - 24.0,
        28.0,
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
    } else if state.config.accent_from_wallpaper {
        if let Some(wp_c) = state.live.active_wallpaper_accent {
            format!("Wallpaper: {} (click for custom hex)", wp_c.to_hex())
        } else {
            "Wallpaper Auto (click for custom hex)".to_string()
        }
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

    // Weather & Location Privacy card
    let w_y = swatch_card.y + swatch_card.h + 8.0;
    let w_h = (content.y + content.h - w_y).max(120.0);
    let w_card = RectF::new(right_x, w_y, right_w, w_h);
    renderer.draw_glass_card(
        w_card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let w_on = state.config.weather_enabled;
    renderer.draw_text(
        "Weather & Location",
        &renderer.font_label,
        RectF::new(w_card.x + 12.0, w_card.y + 8.0, w_card.w - 84.0, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    let w_tog = RectF::new(w_card.x + w_card.w - 64.0, w_card.y + 8.0, 52.0, 22.0);
    state.hit_regions.push(HitRegion {
        rect: w_tog,
        action: HitAction::ToggleWeatherEnabled,
    });
    renderer.draw_interactive_card(
        state,
        w_tog,
        7.0,
        w_on,
        HitAction::ToggleWeatherEnabled,
        tokens,
    )?;
    renderer.draw_text(
        if w_on { "On" } else { "Off" },
        &renderer.font_small,
        w_tog,
        if w_on {
            tokens.accent
        } else {
            tokens.text_muted
        },
        TextAlign::Center,
    )?;

    let auto_on = state.config.weather_auto_location;
    renderer.draw_text(
        "Auto IP Location",
        &renderer.font_small,
        RectF::new(w_card.x + 12.0, w_card.y + 34.0, w_card.w - 84.0, 22.0),
        if w_on {
            tokens.text_primary
        } else {
            tokens.text_muted
        },
        TextAlign::LeftCenter,
    )?;
    let auto_tog = RectF::new(w_card.x + w_card.w - 64.0, w_card.y + 34.0, 52.0, 22.0);
    state.hit_regions.push(HitRegion {
        rect: auto_tog,
        action: HitAction::ToggleWeatherAutoLocation,
    });
    renderer.draw_interactive_card(
        state,
        auto_tog,
        7.0,
        w_on && auto_on,
        HitAction::ToggleWeatherAutoLocation,
        tokens,
    )?;
    renderer.draw_text(
        if auto_on { "On" } else { "Off" },
        &renderer.font_small,
        auto_tog,
        if w_on && auto_on {
            tokens.accent
        } else {
            tokens.text_muted
        },
        TextAlign::Center,
    )?;

    let (privacy_l1, privacy_l2) = if !w_on {
        (
            "Weather is off. No location or weather",
            "requests are sent over the network.",
        )
    } else if auto_on {
        (
            "Sends your IP to ipwho.is (HTTPS) and",
            "approximate coords to Open-Meteo (HTTPS).",
        )
    } else {
        (
            "Auto IP is off. Sends only your manual city",
            "name to Open-Meteo Geocoding (HTTPS).",
        )
    };
    renderer.draw_text(
        privacy_l1,
        &renderer.font_micro,
        RectF::new(w_card.x + 12.0, w_card.y + 59.0, w_card.w - 24.0, 14.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        privacy_l2,
        &renderer.font_micro,
        RectF::new(w_card.x + 12.0, w_card.y + 72.0, w_card.w - 24.0, 14.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Manual City input box (+ inline Clear button if a city is saved)
    let has_city = !state.config.weather_city.trim().is_empty();
    let clr_w = if has_city { 48.0 } else { 0.0 };
    let city_box = RectF::new(
        w_card.x + 12.0,
        w_card.y + 90.0,
        w_card.w - 24.0 - if has_city { clr_w + 6.0 } else { 0.0 },
        28.0,
    );
    let city_hover = state.hover_t(HitAction::FocusCityInput);
    state.hit_regions.push(HitRegion {
        rect: city_box,
        action: HitAction::FocusCityInput,
    });
    if state.city_input_active {
        renderer.draw_glass_card(
            city_box,
            8.0,
            tokens.nav_pill_active_top,
            tokens.nav_pill_active_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    } else if city_hover > 0.01 {
        renderer.draw_rounded_card(
            city_box,
            8.0,
            lerp_color(tokens.surface_sunken, tokens.card_hover_top, city_hover * 0.45),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, city_hover)),
        )?;
    } else {
        renderer.draw_sunken_field(city_box, 8.0, tokens)?;
    }

    let city_label = if state.city_input_active {
        if state.city_buffer.is_empty() {
            "Type city & press Enter...".to_string()
        } else {
            format!("{}|", state.city_buffer)
        }
    } else if has_city {
        format!("City: {} (click to edit)", state.config.weather_city)
    } else {
        "Manual city (click to set)...".to_string()
    };
    renderer.draw_text(
        &city_label,
        &renderer.font_small,
        RectF::new(city_box.x + 10.0, city_box.y, city_box.w - 20.0, city_box.h),
        if state.city_input_active || has_city {
            tokens.text_primary
        } else {
            tokens.text_muted
        },
        TextAlign::LeftCenter,
    )?;

    if has_city {
        let clr_btn = RectF::new(city_box.x + city_box.w + 6.0, city_box.y, clr_w, 28.0);
        let clr_h = state.hover_t(HitAction::ClearManualCity);
        state.hit_regions.push(HitRegion {
            rect: clr_btn,
            action: HitAction::ClearManualCity,
        });
        renderer.draw_interactive_card(
            state,
            clr_btn,
            8.0,
            false,
            HitAction::ClearManualCity,
            tokens,
        )?;
        renderer.draw_text(
            "Clear",
            &renderer.font_micro,
            clr_btn,
            lerp_color(tokens.text_secondary, tokens.danger, clr_h),
            TextAlign::Center,
        )?;
    }

    let w_status = if !w_on {
        "Weather by Open-Meteo.com".to_string()
    } else if let Some(ref err) = state.live.today.weather.error {
        format!("{} · Open-Meteo.com", err)
    } else {
        "Weather data by Open-Meteo.com".to_string()
    };
    renderer.draw_text(
        &w_status,
        &renderer.font_micro,
        RectF::new(w_card.x + 12.0, w_card.y + w_card.h - 22.0, w_card.w - 24.0, 16.0),
        if w_on && state.live.today.weather.error.is_some() {
            tokens.danger
        } else {
            tokens.text_muted
        },
        TextAlign::LeftCenter,
    )?;

    Ok(())
}

fn draw_update_status_button(
    renderer: &GlassRenderer,
    state: &AppState,
    rect: RectF,
    label: &str,
    tokens: &ThemeTokens,
) -> Result<()> {
    renderer.draw_interactive_card(
        state,
        rect,
        7.0,
        false,
        HitAction::CheckForUpdates,
        tokens,
    )?;
    renderer.draw_text(
        label,
        &renderer.font_micro,
        rect,
        tokens.text_muted,
        TextAlign::Center,
    )
}
