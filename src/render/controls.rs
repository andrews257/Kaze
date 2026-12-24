use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{ActiveDrag, AppState, ControlsSubView, HitAction, HitRegion, RectF};
use crate::sys::worker::PickerFeedbackStatus;
use crate::theme::ThemeTokens;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::core::Result;

#[derive(Clone, Copy)]
enum TileIcon {
    Wifi,
    Bluetooth,
    Audio(bool),
    NightLight,
    DarkMode,
    KeepAwake,
}

/// Renders Section 2's Controls tab. Transitions to Wi-Fi / Bluetooth / Audio pickers
/// are driven natively by `PanelView::ControlsPicker` inside `shell::draw_expanded_shell`.
pub fn draw_controls_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    draw_main_controls(renderer, state, tokens, content, true)
}

pub fn draw_picker_view(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    which: ControlsSubView,
    interactive: bool,
) -> Result<()> {
    match which {
        ControlsSubView::WifiPicker => draw_wifi_picker(renderer, state, tokens, content, interactive),
        ControlsSubView::BluetoothPicker => {
            draw_bt_picker(renderer, state, tokens, content, interactive)
        }
        ControlsSubView::AudioPicker => {
            draw_audio_picker(renderer, state, tokens, content, interactive)
        }
        ControlsSubView::Main => draw_main_controls(renderer, state, tokens, content, interactive),
    }
}

fn push_hit(state: &mut AppState, interactive: bool, rect: RectF, action: HitAction) {
    if interactive {
        state.hit_regions.push(HitRegion { rect, action });
    }
}

fn push_clipped_hit(
    hit_regions: &mut Vec<HitRegion>,
    interactive: bool,
    rect: RectF,
    clip: RectF,
    action: HitAction,
) {
    if interactive {
        if let Some(visible) = rect.intersect(clip) {
            hit_regions.push(HitRegion {
                rect: visible,
                action,
            });
        }
    }
}

fn draw_main_controls(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    let gap = 10.0;
    let conn_w = 206.0;
    let pill_w = 58.0;
    let disp_w = 98.0;
    let np_w = (content.w - conn_w - pill_w * 2.0 - disp_w - gap * 4.0).max(180.0);

    let multi_disp = state.brightness_monitors().len() > 1;
    let bri_selector_h = 26.0;
    let bri_selector_gap = 6.0;
    let bri_h = if multi_disp {
        (content.h - bri_selector_h - bri_selector_gap).max(80.0)
    } else {
        content.h
    };
    let conn_rect = RectF::new(content.x, content.y, conn_w, content.h);
    let vol_rect = RectF::new(conn_rect.x + conn_w + gap, content.y, pill_w, content.h);
    let bri_rect = RectF::new(vol_rect.x + pill_w + gap, content.y, pill_w, bri_h);
    let disp_x = bri_rect.x + pill_w + gap;
    let np_rect = RectF::new(disp_x + disp_w + gap, content.y, np_w, content.h);

    // 1. Connectivity 2x2 iOS Control Pod
    draw_connectivity_pod(renderer, state, tokens, conn_rect, interactive)?;

    // 2. Vertical iOS Liquid Pill Sliders (Volume & Brightness)
    let vol_val = state.volume_anim.clamp(0.0, 1.0);
    draw_vertical_ios_slider(
        renderer,
        state,
        tokens,
        vol_rect,
        &format!("{}%", (vol_val * 100.0).round() as i32),
        vol_val,
        true,
        HitAction::VolumeSlider,
        SliderIconKind::Speaker(state.live.audio.muted),
        interactive,
    )?;
    if interactive {
        state.volume_slider_rect = Some(vol_rect);
    }

    let (bri_val, bri_label, bri_enabled) = match state.live.controls.brightness {
        Some(_) => {
            let v = state.brightness_anim.clamp(0.0, 1.0);
            (v, format!("{}%", (v * 100.0).round() as i32), true)
        }
        None => (0.0, "N/A".to_string(), false),
    };
    draw_vertical_ios_slider(
        renderer,
        state,
        tokens,
        bri_rect,
        &bri_label,
        bri_val,
        bri_enabled,
        HitAction::BrightnessSlider,
        SliderIconKind::Sun,
        interactive,
    )?;
    if interactive {
        state.brightness_slider_rect = if bri_enabled { Some(bri_rect) } else { None };
    }
    if multi_disp {
        let sel_rect = RectF::new(
            bri_rect.x,
            bri_rect.y + bri_rect.h + bri_selector_gap,
            pill_w,
            bri_selector_h,
        );
        renderer.draw_glass_card(
            sel_rect,
            10.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        let arrow_w = 18.0;
        let prev_rect = RectF::new(sel_rect.x, sel_rect.y, arrow_w, sel_rect.h);
        let next_rect = RectF::new(
            sel_rect.x + sel_rect.w - arrow_w,
            sel_rect.y,
            arrow_w,
            sel_rect.h,
        );
        let prev_action = HitAction::CycleBrightnessMonitor(-1);
        let next_action = HitAction::CycleBrightnessMonitor(1);
        let prev_hover = state.hover_t(prev_action).max(state.press_t(prev_action));
        let next_hover = state.hover_t(next_action).max(state.press_t(next_action));
        if prev_hover > 0.01 {
            let mut fill = tokens.nav_pill_hover;
            fill.a *= prev_hover;
            renderer.draw_rounded_card(
                RectF::new(
                    prev_rect.x + 1.0,
                    prev_rect.y + 1.0,
                    prev_rect.w - 2.0,
                    prev_rect.h - 2.0,
                ),
                8.0,
                fill,
                None,
            )?;
        }
        if next_hover > 0.01 {
            let mut fill = tokens.nav_pill_hover;
            fill.a *= next_hover;
            renderer.draw_rounded_card(
                RectF::new(
                    next_rect.x + 1.0,
                    next_rect.y + 1.0,
                    next_rect.w - 2.0,
                    next_rect.h - 2.0,
                ),
                8.0,
                fill,
                None,
            )?;
        }
        let cy = sel_rect.y + sel_rect.h * 0.5;
        icons::draw_chevron_h(
            renderer,
            prev_rect.x + prev_rect.w * 0.5,
            cy,
            false,
            3.2,
            tokens.text_secondary,
        )?;
        icons::draw_chevron_h(
            renderer,
            next_rect.x + next_rect.w * 0.5,
            cy,
            true,
            3.2,
            tokens.text_secondary,
        )?;
        let disp_num = state.brightness_monitor_index() + 1;
        renderer.draw_text(
            &format!("D{}", disp_num),
            &renderer.font_small,
            RectF::new(
                sel_rect.x + arrow_w - 2.0,
                sel_rect.y,
                sel_rect.w - arrow_w * 2.0 + 4.0,
                sel_rect.h,
            ),
            tokens.text_primary,
            TextAlign::Center,
        )?;
        if interactive {
            state.hit_regions.push(HitRegion {
                rect: prev_rect,
                action: prev_action,
            });
            state.hit_regions.push(HitRegion {
                rect: next_rect,
                action: next_action,
            });
        }
    }

    // 3. Display Ambience Stack (Night Light & Dark Mode)
    let card_h = (content.h - gap) * 0.5;
    let nl_rect = RectF::new(disp_x, content.y, disp_w, card_h);
    let dm_rect = RectF::new(disp_x, content.y + card_h + gap, disp_w, card_h);

    let nl_on = state.live.controls.night_light_on;
    draw_display_squircle(
        renderer,
        state,
        tokens,
        nl_rect,
        "Night Light",
        if nl_on { "On" } else { "Off" },
        nl_on,
        HitAction::ToggleNightLight,
        TileIcon::NightLight,
        interactive,
    )?;

    let dm_on = state.live.controls.dark_mode_on;
    draw_display_squircle(
        renderer,
        state,
        tokens,
        dm_rect,
        "Dark Mode",
        if dm_on { "On" } else { "Light" },
        dm_on,
        HitAction::ToggleDarkMode,
        TileIcon::DarkMode,
        interactive,
    )?;

    // 4. Square iOS Now Playing Media Card
    draw_now_playing_square(renderer, state, tokens, np_rect, interactive)?;

    Ok(())
}

fn draw_connectivity_pod(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    pod: RectF,
    interactive: bool,
) -> Result<()> {
    renderer.draw_glass_card(
        pod,
        20.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let wifi_on = state.live.controls.wifi_on;
    let bt_on = state.live.controls.bluetooth_on;
    let audio_on = !state.live.audio.muted;
    let awake_on = state.live.controls.keep_awake_on;

    let connected_ssid = state
        .live
        .wifi_networks
        .iter()
        .find(|n| n.connected)
        .map(|n| n.ssid.as_str());
    let connected_bt = state
        .live
        .bt_devices
        .iter()
        .find(|d| d.connected)
        .map(|d| d.name.as_str());

    struct ConnNode<'a> {
        title: &'a str,
        sub: String,
        active: bool,
        available: bool,
        circle_action: HitAction,
        label_action: HitAction,
        icon: TileIcon,
    }

    let nodes = [
        ConnNode {
            title: if wifi_on.is_some() { "Wi-Fi ›" } else { "Wi-Fi" },
            sub: match wifi_on {
                Some(true) => connected_ssid.unwrap_or("On").to_string(),
                Some(false) => "Off".to_string(),
                None => "N/A".to_string(),
            },
            active: wifi_on == Some(true),
            available: wifi_on.is_some(),
            circle_action: HitAction::ToggleWifi,
            label_action: HitAction::OpenWifiPicker,
            icon: TileIcon::Wifi,
        },
        ConnNode {
            title: if bt_on.is_some() { "Bluetooth ›" } else { "Bluetooth" },
            sub: match bt_on {
                Some(true) => connected_bt.unwrap_or("On").to_string(),
                Some(false) => "Off".to_string(),
                None => "N/A".to_string(),
            },
            active: bt_on == Some(true),
            available: bt_on.is_some(),
            circle_action: HitAction::ToggleBluetooth,
            label_action: HitAction::OpenBluetoothPicker,
            icon: TileIcon::Bluetooth,
        },
        ConnNode {
            title: "Audio ›",
            sub: if !audio_on {
                "Muted".to_string()
            } else {
                state.live.audio.device_name.clone()
            },
            active: audio_on,
            available: true,
            circle_action: HitAction::ToggleMute,
            label_action: HitAction::OpenAudioPicker,
            icon: TileIcon::Audio(!audio_on),
        },
        ConnNode {
            title: "Stay Awake",
            sub: "Off".to_string(),
            active: awake_on,
            available: true,
            circle_action: HitAction::ToggleKeepAwake,
            label_action: HitAction::ToggleKeepAwake,
            icon: TileIcon::KeepAwake,
        },
    ];

    let pad = 10.0;
    let cell_gap = 6.0;
    let cell_w = (pod.w - pad * 2.0 - cell_gap) * 0.5;
    let cell_h = (pod.h - pad * 2.0 - cell_gap) * 0.5;
    let circle_sz = 48.0;

    for (idx, node) in nodes.iter().enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let cx0 = pod.x + pad + col * (cell_w + cell_gap);
        let cy0 = pod.y + pad + row * (cell_h + cell_gap);

        let circle_rect = RectF::new(
            cx0 + (cell_w - circle_sz) * 0.5,
            cy0 + 6.0,
            circle_sz,
            circle_sz,
        );
        let is_stay_awake = matches!(node.icon, TileIcon::KeepAwake);
        let t_on = state.toggle_t(node.circle_action, node.active);
        let t_on = if node.available { t_on } else { 0.0 };
        let node_interactive = interactive && node.available;
        let label_rect = RectF::new(cx0 + 2.0, cy0 + 57.0, cell_w - 4.0, 35.0);
        let title_hit = if is_stay_awake {
            RectF::new(label_rect.x, label_rect.y, label_rect.w, 17.0)
        } else {
            label_rect
        };

        push_hit(state, node_interactive, circle_rect, node.circle_action);
        push_hit(state, node_interactive, title_hit, node.label_action);

        let c_hover = if node_interactive {
            state.hover_t(node.circle_action)
        } else {
            0.0
        };
        let c_press = if node_interactive {
            state.press_t(node.circle_action)
        } else {
            0.0
        };

        let glass_glow = (1.0 - tokens.oled_t).clamp(0.0, 1.0);
        if t_on > 0.005 && glass_glow > 0.01 {
            let mut inner = tokens.accent;
            inner.a = (0.20 + c_hover * 0.14) * t_on * glass_glow;
            let mut outer = tokens.accent;
            outer.a = 0.0;
            renderer.draw_radial_glow(
                circle_rect.x + circle_sz * 0.5,
                circle_rect.y + circle_sz * 0.5,
                34.0,
                34.0,
                inner,
                outer,
            )?;
        }

        let inset = c_press * 1.5;
        let draw_c = RectF::new(
            circle_rect.x + inset,
            circle_rect.y + inset,
            circle_sz - inset * 2.0,
            circle_sz - inset * 2.0,
        );
        let radius = draw_c.w * 0.5;
        let mut inactive_top =
            lerp_color(tokens.nav_pill_active_top, tokens.card_hover_top, c_hover);
        let mut inactive_bot = lerp_color(
            tokens.nav_pill_active_bottom,
            tokens.card_hover_bottom,
            c_hover,
        );
        let mut inactive_rim_top =
            lerp_color(tokens.card_rim_top, tokens.accent_stroke, c_hover * 0.35);
        let mut inactive_rim_bot = tokens.card_rim_bottom;
        if !node.available {
            inactive_top.a *= 0.5;
            inactive_bot.a *= 0.5;
            inactive_rim_top.a *= 0.5;
            inactive_rim_bot.a *= 0.5;
        }
        renderer.draw_accent_glass_disc(
            draw_c,
            radius,
            inactive_top,
            inactive_bot,
            inactive_rim_top,
            inactive_rim_bot,
            tokens.accent,
            t_on,
            c_hover,
            tokens.oled_t,
        )?;

        let title_color = if node.available {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        let icon_color = lerp_color(title_color, tokens.accent_text_on, t_on);
        let icx = circle_rect.x + circle_sz * 0.5;
        let icy = circle_rect.y + circle_sz * 0.5;
        match node.icon {
            TileIcon::Wifi => icons::draw_wifi(renderer, icx, icy, icon_color)?,
            TileIcon::Bluetooth => icons::draw_bluetooth(renderer, icx, icy, icon_color)?,
            TileIcon::Audio(muted) => icons::draw_speaker_level(
                renderer,
                icx,
                icy,
                muted,
                state.volume_anim.clamp(0.0, 1.0),
                icon_color,
            )?,
            TileIcon::KeepAwake => icons::draw_bolt(renderer, icx, icy, icon_color)?,
            _ => {}
        }

        let l_hover = if node_interactive {
            state.hover_t(node.label_action)
        } else {
            0.0
        };
        if l_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= l_hover * 1.3;
            renderer.draw_rounded_card(title_hit, 8.0, bg, None)?;
        }

        renderer.draw_text(
            node.title,
            &renderer.font_small,
            RectF::new(label_rect.x + 2.0, label_rect.y + 2.0, label_rect.w - 4.0, 15.0),
            title_color,
            TextAlign::Center,
        )?;
        let sub_rect = RectF::new(label_rect.x + 2.0, label_rect.y + 17.0, label_rect.w - 4.0, 15.0);
        if is_stay_awake {
            let action = HitAction::ToggleKeepScreenOn;
            let screen_on = state.toggle_t(action, state.live.controls.keep_screen_on);
            if awake_on && t_on > 0.005 {
                let button_hit = RectF::new(sub_rect.x, sub_rect.y, sub_rect.w, 18.0);
                push_hit(state, interactive, button_hit, action);
            }
            let hover = if interactive && awake_on {
                state.hover_t(action)
            } else {
                0.0
            };
            let press = if interactive && awake_on {
                state.press_t(action)
            } else {
                0.0
            };

            // Ease the row into place as the main toggle brightens.
            let button_rect = sub_rect.offset(0.0, 3.0 * (1.0 - t_on));
            let glow = t_on * screen_on;
            if glow > 0.005 {
                let mut inner = tokens.accent;
                inner.a = glow * (0.37 - 0.10 * tokens.oled_t);
                let mut outer = inner;
                outer.a = 0.0;
                renderer.draw_radial_glow(
                    button_rect.x + button_rect.w * 0.5,
                    button_rect.y + button_rect.h * 0.5,
                    (button_rect.w * 0.5).min(44.0),
                    10.0,
                    inner,
                    outer,
                )?;
            }
            if hover > 0.01 || press > 0.01 {
                let mut bg = tokens.nav_pill_hover;
                bg.a *= t_on * (hover + press * 0.3);
                renderer.draw_rounded_card(button_rect, 6.0, bg, None)?;
            }

            for (label, rect, mut color, opacity) in [
                (
                    node.sub.as_str(),
                    sub_rect.offset(0.0, -2.0 * t_on),
                    tokens.text_muted,
                    1.0 - t_on,
                ),
                (
                    "Screen: Auto",
                    button_rect.offset(0.0, -2.0 * screen_on),
                    tokens.text_primary,
                    t_on * (1.0 - screen_on),
                ),
                (
                    "Screen: On",
                    button_rect.offset(0.0, 2.0 * (1.0 - screen_on)),
                    tokens.accent_text,
                    glow,
                ),
            ] {
                if opacity > 0.005 {
                    color.a *= opacity;
                    renderer.draw_text(
                        label,
                        &renderer.font_small,
                        rect,
                        color,
                        TextAlign::Center,
                    )?;
                }
            }
        } else {
            renderer.draw_text(
                &node.sub,
                &renderer.font_small,
                sub_rect,
                lerp_color(tokens.text_muted, tokens.accent_text, t_on),
                TextAlign::Center,
            )?;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_vertical_ios_slider(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    pill: RectF,
    value_text: &str,
    ratio: f32,
    enabled: bool,
    action: HitAction,
    icon_kind: SliderIconKind,
    interactive: bool,
) -> Result<()> {
    if enabled {
        push_hit(state, interactive, pill, action);
    }

    let dragging = match action {
        HitAction::VolumeSlider => state.active_drag == Some(ActiveDrag::Volume),
        HitAction::BrightnessSlider => state.active_drag == Some(ActiveDrag::Brightness),
        _ => false,
    };
    let boost = if dragging {
        1.0
    } else if interactive && enabled {
        state.hover_t(action)
    } else {
        0.0
    };

    let bg = lerp_color(tokens.surface_sunken, tokens.card_hover_bottom, boost * 0.35);
    let rim = lerp_color(tokens.surface_sunken_rim, tokens.accent_stroke, boost * 0.55);
    renderer.draw_rounded_card(pill, 18.0, bg, Some(rim))?;

    let clamped = if enabled { ratio.clamp(0.0, 1.0) } else { 0.0 };
    if enabled && clamped > 0.004 {
        let fluid = match action {
            HitAction::VolumeSlider => state.volume_fluid,
            HitAction::BrightnessSlider => state.brightness_fluid,
            HitAction::MicVolumeSlider => state.mic_volume_fluid,
            _ => crate::state::FluidSliderState::new(clamped),
        };
        renderer.fill_vertical_pill_liquid_fluid(
            pill,
            18.0,
            clamped,
            fluid.wave.value,
            fluid.tilt.value,
            fluid.speed,
            fluid.shimmer_phase,
            tokens.oled_t,
            tokens.accent,
            boost,
        )?;
    }

    // Re-draw crisp outer rim on top of clipped liquid fill
    renderer.draw_rounded_card(
        pill,
        18.0,
        D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        },
        Some(rim),
    )?;

    // Top percentage badge (smooth crossfade when the fluid crest crosses the label)
    let pct_color = if enabled {
        let t = ((clamped - 0.81) / 0.08).clamp(0.0, 1.0);
        let s = t * t * (3.0 - 2.0 * t);
        lerp_color(tokens.text_primary, tokens.accent_text_on, s)
    } else {
        tokens.text_muted
    };
    renderer.draw_text(
        value_text,
        &renderer.font_mono,
        RectF::new(pill.x + 4.0, pill.y + 12.0, pill.w - 8.0, 18.0),
        pct_color,
        TextAlign::Center,
    )?;

    // Bottom icon (smoothly auto-contrasts as liquid covers the bottom of the pill)
    let icon_color = if !enabled {
        tokens.text_muted
    } else {
        let t = ((clamped - 0.12) / 0.08).clamp(0.0, 1.0);
        let s = t * t * (3.0 - 2.0 * t);
        lerp_color(tokens.text_primary, tokens.accent_text_on, s)
    };
    let icx = pill.x + pill.w * 0.5;
    let icy = pill.y + pill.h - 24.0;
    match icon_kind {
        SliderIconKind::Sun => icons::draw_sun_level(renderer, icx, icy, clamped, icon_color)?,
        SliderIconKind::Speaker(muted) => {
            icons::draw_speaker_level(renderer, icx, icy, muted, clamped, icon_color)?
        }
        SliderIconKind::Mic(muted) => icons::draw_mic(renderer, icx, icy, muted, icon_color)?,
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_display_squircle(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    card: RectF,
    title: &str,
    sub: &str,
    active: bool,
    action: HitAction,
    icon: TileIcon,
    interactive: bool,
) -> Result<()> {
    push_hit(state, interactive, card, action);
    if interactive {
        renderer.draw_interactive_card(state, card, 18.0, active, action, tokens)?;
    } else {
        renderer.draw_glass_card(
            card,
            18.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
    }

    let t_on = state.toggle_t(action, active);
    let hover = if interactive {
        state.hover_t(action)
    } else {
        0.0
    };
    let badge = RectF::new(card.x + (card.w - 38.0) * 0.5, card.y + 15.0, 38.0, 38.0);
    renderer.draw_accent_glass_disc(
        badge,
        19.0,
        tokens.nav_pill_hover,
        tokens.nav_pill_hover,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
        tokens.accent,
        t_on,
        hover,
        tokens.oled_t,
    )?;

    let icon_color = lerp_color(tokens.text_primary, tokens.accent_text_on, t_on);
    let icx = badge.x + badge.w * 0.5;
    let icy = badge.y + badge.h * 0.5;
    match icon {
        TileIcon::NightLight => icons::draw_moon(renderer, icx, icy, icon_color)?,
        TileIcon::DarkMode => icons::draw_contrast(renderer, icx, icy, icon_color)?,
        _ => {}
    }

    renderer.draw_text(
        title,
        &renderer.font_label,
        RectF::new(card.x + 6.0, card.y + 59.0, card.w - 12.0, 18.0),
        tokens.text_primary,
        TextAlign::Center,
    )?;
    renderer.draw_text(
        sub,
        &renderer.font_small,
        RectF::new(card.x + 6.0, card.y + 78.0, card.w - 12.0, 16.0),
        lerp_color(tokens.text_muted, tokens.accent_text, t_on),
        TextAlign::Center,
    )?;

    Ok(())
}

fn draw_now_playing_square(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    np_card: RectF,
    interactive: bool,
) -> Result<()> {
    renderer.draw_glass_card(
        np_card,
        20.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let art_rect = RectF::new(np_card.x + 14.0, np_card.y + 14.0, 52.0, 52.0);
    let glass_glow = (1.0 - tokens.oled_t).clamp(0.0, 1.0);
    if state.live.media.active && glass_glow > 0.01 {
        let mut inner = renderer.cached_art_glow.unwrap_or(tokens.accent);
        inner.a = 0.24 * glass_glow;
        let mut outer = inner;
        outer.a = 0.0;
        renderer.draw_rounded_radial_glow(
            RectF::new(
                np_card.x + 1.0,
                np_card.y + 1.0,
                np_card.w - 2.0,
                np_card.h - 2.0,
            ),
            19.0,
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            115.0,
            95.0,
            inner,
            outer,
        )?;
    }

    if !renderer.draw_album_art(art_rect, 12.0)? {
        renderer.draw_glass_card(
            art_rect,
            12.0,
            tokens.nav_pill_active_top,
            tokens.nav_pill_active_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        icons::draw_music_note(
            renderer,
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            tokens.text_secondary,
        )?;
    } else {
        renderer.draw_rounded_card(
            art_rect,
            12.0,
            D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            Some(tokens.card_rim_top),
        )?;
    }

    // Right of album art: App badge, Live Equalizer & Output device
    let info_x = art_rect.x + art_rect.w + 10.0;
    let eq_w = if state.live.media.playing { 28.0 } else { 0.0 };
    let info_w = (np_card.x + np_card.w - 14.0 - info_x - eq_w).max(50.0);

    let source_label = if state.live.media.app_id.is_empty() {
        "Media"
    } else {
        state.live.media.app_id.as_str()
    };
    renderer.draw_text(
        source_label,
        &renderer.font_label,
        RectF::new(info_x, np_card.y + 16.0, info_w, 17.0),
        tokens.accent_text,
        TextAlign::LeftCenter,
    )?;

    if state.live.media.playing {
        let bars_x = np_card.x + np_card.w - 36.0;
        let cy = np_card.y + 24.0;
        for i in 0..5 {
            let level = state.wave_bars[i];
            let bh = (2.5 + level * 10.5).clamp(2.5, 13.0);
            let bar_rect = RectF::new(bars_x + i as f32 * 4.2, cy - bh * 0.5, 2.2, bh);
            let bar_top = lerp_color(
                tokens.accent,
                tokens.text_primary,
                0.22 * (1.0 - tokens.oled_t),
            );
            let bar_bot = tokens.accent;
            renderer.draw_glass_card(
                bar_rect,
                1.1,
                bar_top,
                bar_bot,
                D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                },
                D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                },
            )?;
        }
    }

    renderer.draw_text(
        &state.live.audio.device_name,
        &renderer.font_small,
        RectF::new(info_x, np_card.y + 34.0, np_card.x + np_card.w - 14.0 - info_x, 15.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;
    let has_lyrics = state.has_synced_lyrics();
    let status_w = (np_card.x + np_card.w - 14.0 - info_x).max(40.0);
    let base_status = if state.live.media.playing {
        "Playing"
    } else if state.live.media.active {
        "Paused"
    } else {
        "Idle"
    };
    let status_buf;
    let status_text = if has_lyrics && state.lyrics_mode && state.lyric_offset_secs.abs() > 0.05 {
        status_buf = format!("{base_status} · {:+.1}s", state.lyric_offset_secs);
        status_buf.as_str()
    } else {
        base_status
    };
    renderer.draw_text(
        status_text,
        &renderer.font_small,
        RectF::new(info_x, np_card.y + 50.0, status_w, 15.0),
        if has_lyrics && state.lyrics_mode && state.lyric_offset_secs.abs() > 0.05 {
            tokens.accent_text
        } else {
            tokens.text_secondary
        },
        TextAlign::LeftCenter,
    )?;

    // Track Title & Artist (single-line ellipsis trimmed)
    let title = if state.live.media.active {
        state.live.media.title.as_str()
    } else {
        "Nothing playing"
    };
    let artist = if state.live.media.active {
        if state.live.media.artist.is_empty() {
            "Active media session"
        } else {
            state.live.media.artist.as_str()
        }
    } else {
        "Play music or video"
    };

    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(np_card.x + 14.0, np_card.y + 77.0, np_card.w - 28.0, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        artist,
        &renderer.font_small,
        RectF::new(np_card.x + 14.0, np_card.y + 100.0, np_card.w - 28.0, 17.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Timeline Progress Bar + Timestamps + Centered Compact Lyrics Pill
    let bar_y = np_card.y + 126.0;
    let dur = state.live.media.duration_secs;
    let pos = state.current_playback_pos().min(dur.max(0.0));
    let ratio = if dur > 0.5 {
        (pos / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let tl_x = np_card.x + 14.0;
    let tl_w = (np_card.w - 28.0).max(40.0);
    let tl_track = RectF::new(tl_x, bar_y - 1.75, tl_w, 3.5);
    let max_amp = if state.live.media.playing { 3.2 } else { 0.0 };
    let mut track_col = tokens.text_primary;
    track_col.a *= 0.18;
    renderer.draw_seekable_progress_bar_glass(
        state,
        tokens,
        tl_track,
        ratio,
        pos,
        max_amp,
        tokens.accent,
        track_col,
        tokens.text_primary,
        true,
        7.0,
        18.0,
    )?;

    let pos_str = if dur > 0.5 {
        format_mm_ss(pos)
    } else {
        "--:--".to_string()
    };
    let dur_str = if dur > 0.5 {
        format_mm_ss(dur)
    } else {
        "--:--".to_string()
    };
    let row_y = bar_y + 7.0;
    renderer.draw_text(
        &pos_str,
        &renderer.font_mono,
        RectF::new(tl_x, row_y, 40.0, 16.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &dur_str,
        &renderer.font_mono,
        RectF::new(tl_x + tl_w - 40.0, row_y, 40.0, 16.0),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    let center_x = np_card.x + np_card.w * 0.5;
    if has_lyrics {
        let lyrics_hover = if interactive {
            state.hover_t(HitAction::ToggleLyrics)
        } else {
            0.0
        };
        let label_w = 38.0;
        if state.lyrics_mode {
            let btn_s = 16.0;
            let gap = 5.0;
            let total_w = btn_s + gap + label_w + gap + btn_s;
            let start_x = center_x - total_w * 0.5;
            let minus = RectF::new(start_x, row_y, btn_s, btn_s);
            let label_rect = RectF::new(minus.x + btn_s + gap, row_y, label_w, 16.0);
            let plus = RectF::new(label_rect.x + label_w + gap, row_y, btn_s, btn_s);

            for (rect, is_plus, act) in [
                (minus, false, HitAction::NudgeLyrics(-1)),
                (plus, true, HitAction::NudgeLyrics(1)),
            ] {
                push_hit(state, interactive, rect, act);
                if interactive {
                    renderer.draw_interactive_card(state, rect, btn_s * 0.5, false, act, tokens)?;
                }
                let h = if interactive { state.hover_t(act) } else { 0.0 };
                icons::draw_plus_minus(
                    renderer,
                    rect.x + rect.w * 0.5,
                    rect.y + rect.h * 0.5,
                    is_plus,
                    lerp_color(tokens.text_secondary, tokens.text_primary, h),
                )?;
            }

            push_hit(state, interactive, label_rect, HitAction::ToggleLyrics);
            renderer.draw_text(
                "Lyrics",
                &renderer.font_micro,
                label_rect,
                lerp_color(tokens.accent_text, tokens.text_primary, lyrics_hover * 0.28),
                TextAlign::Center,
            )?;
        } else {
            let label_rect = RectF::new(center_x - label_w * 0.5, row_y, label_w, 16.0);
            push_hit(state, interactive, label_rect, HitAction::ToggleLyrics);
            renderer.draw_text(
                "Lyrics",
                &renderer.font_micro,
                label_rect,
                lerp_color(tokens.text_secondary, tokens.text_primary, lyrics_hover),
                TextAlign::Center,
            )?;
        }
    }

    // Centered Circular Transport Controls
    let btn_cy = np_card.y + np_card.h - 33.0;
    let play_rect = RectF::new(center_x - 23.0, btn_cy - 23.0, 46.0, 46.0);
    let prev_rect = RectF::new(play_rect.x - 48.0, btn_cy - 18.0, 36.0, 36.0);
    let next_rect = RectF::new(play_rect.x + play_rect.w + 12.0, btn_cy - 18.0, 36.0, 36.0);

    push_hit(state, interactive, prev_rect, HitAction::MediaPrev);
    push_hit(state, interactive, play_rect, HitAction::MediaPlayPause);
    push_hit(state, interactive, next_rect, HitAction::MediaNext);

    let prev_hover = if interactive { state.hover_t(HitAction::MediaPrev) } else { 0.0 };
    let prev_press = if interactive { state.press_t(HitAction::MediaPrev) } else { 0.0 };
    let pi = prev_press * 1.2;
    renderer.draw_glass_card(
        RectF::new(
            prev_rect.x + pi,
            prev_rect.y + pi,
            prev_rect.w - pi * 2.0,
            prev_rect.h - pi * 2.0,
        ),
        18.0,
        lerp_color(tokens.card_top, tokens.card_hover_top, prev_hover),
        lerp_color(tokens.card_bottom, tokens.card_hover_bottom, prev_hover),
        lerp_color(tokens.card_rim_top, tokens.accent_stroke, prev_hover * 0.35),
        tokens.card_rim_bottom,
    )?;
    icons::draw_skip(
        renderer,
        prev_rect.x + prev_rect.w * 0.5,
        prev_rect.y + prev_rect.h * 0.5,
        false,
        tokens.text_primary,
    )?;

    let play_hover = if interactive {
        state.hover_t(HitAction::MediaPlayPause)
    } else {
        0.0
    };
    let play_press = if interactive {
        state.press_t(HitAction::MediaPlayPause)
    } else {
        0.0
    };
    let play_glow = (1.0 - tokens.oled_t).clamp(0.0, 1.0);
    if play_glow > 0.01 {
        let mut g_in = tokens.accent;
        g_in.a = (0.24 + play_hover * 0.30) * play_glow;
        let mut g_out = tokens.accent;
        g_out.a = 0.0;
        let glow_r = 34.0 + play_hover * 8.0;
        renderer.draw_radial_glow(
            play_rect.x + play_rect.w * 0.5,
            play_rect.y + play_rect.h * 0.5,
            glow_r,
            glow_r,
            g_in,
            g_out,
        )?;
    }

    let p_inset = play_press * 1.6;
    let play_draw = RectF::new(
        play_rect.x + p_inset,
        play_rect.y + p_inset,
        play_rect.w - p_inset * 2.0,
        play_rect.h - p_inset * 2.0,
    );
    renderer.draw_accent_glass_disc(
        play_draw,
        play_draw.w * 0.5,
        tokens.accent,
        tokens.accent,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
        tokens.accent,
        1.0,
        play_hover,
        tokens.oled_t,
    )?;
    if state.live.media.playing {
        icons::draw_pause(
            renderer,
            play_rect.x + play_rect.w * 0.5,
            play_rect.y + play_rect.h * 0.5,
            6.0,
            tokens.accent_text_on,
        )?;
    } else {
        icons::draw_play(
            renderer,
            play_rect.x + play_rect.w * 0.5 + 1.2,
            play_rect.y + play_rect.h * 0.5,
            6.0,
            tokens.accent_text_on,
        )?;
    }

    let next_hover = if interactive { state.hover_t(HitAction::MediaNext) } else { 0.0 };
    let next_press = if interactive { state.press_t(HitAction::MediaNext) } else { 0.0 };
    let ni = next_press * 1.2;
    renderer.draw_glass_card(
        RectF::new(
            next_rect.x + ni,
            next_rect.y + ni,
            next_rect.w - ni * 2.0,
            next_rect.h - ni * 2.0,
        ),
        18.0,
        lerp_color(tokens.card_top, tokens.card_hover_top, next_hover),
        lerp_color(tokens.card_bottom, tokens.card_hover_bottom, next_hover),
        lerp_color(tokens.card_rim_top, tokens.accent_stroke, next_hover * 0.35),
        tokens.card_rim_bottom,
    )?;
    icons::draw_skip(
        renderer,
        next_rect.x + next_rect.w * 0.5,
        next_rect.y + next_rect.h * 0.5,
        true,
        tokens.text_primary,
    )?;

    Ok(())
}

fn picker_columns(content: RectF) -> (RectF, RectF) {
    let gap = 12.0;
    let list_y = content.y + 42.0;
    let list_h = (content.y + content.h - list_y).max(48.0);
    let available_w = (content.w - gap).max(0.0);
    let list_w = available_w * 0.43;
    (
        RectF::new(content.x, list_y, list_w, list_h),
        RectF::new(
            content.x + list_w + gap,
            list_y,
            available_w - list_w,
            list_h,
        ),
    )
}

fn draw_picker_feedback(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    target: &str,
    rect: RectF,
) -> Result<Option<bool>> {
    let Some(feedback) = state
        .live
        .picker_feedback
        .as_ref()
        .filter(|feedback| feedback.target == target)
    else {
        return Ok(None);
    };
    let color = match feedback.status {
        PickerFeedbackStatus::Working => tokens.text_secondary,
        PickerFeedbackStatus::Success => tokens.accent,
        PickerFeedbackStatus::Error => tokens.danger,
    };
    renderer.draw_text_wrapped(&feedback.message, &renderer.font_micro, rect, color)?;
    Ok(Some(feedback.allow_settings_fallback))
}

fn draw_wifi_picker(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    let wifi_on = state.live.controls.wifi_on == Some(true);
    draw_picker_header(
        renderer,
        state,
        tokens,
        content,
        "Wi-Fi Networks",
        Some((wifi_on, HitAction::ToggleWifi)),
        HitAction::RefreshWifi,
        None,
        interactive,
    )?;

    let (list_rect, detail_rect) = picker_columns(content);
    let list_y = list_rect.y;

    if !wifi_on {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        draw_picker_empty(renderer, tokens, list_rect, "Wi-Fi is turned off")?;
        return draw_picker_empty(
            renderer,
            tokens,
            detail_rect,
            "Turn on Wi-Fi to browse networks",
        );
    }
    if state.live.wifi_networks.is_empty() {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        draw_picker_empty(
            renderer,
            tokens,
            list_rect,
            if state.live.picker_scanning {
                "Scanning nearby networks..."
            } else {
                "No networks found"
            },
        )?;
        return draw_picker_empty(
            renderer,
            tokens,
            detail_rect,
            "Select a network to see connection details",
        );
    }

    if interactive
        && !state
            .selected_wifi_ssid
            .as_ref()
            .is_some_and(|ssid| state.live.wifi_networks.iter().any(|net| &net.ssid == ssid))
    {
        let next_selected = state
            .live
            .wifi_networks
            .iter()
            .find(|network| network.connected)
            .or_else(|| state.live.wifi_networks.first())
            .map(|network| network.ssid.clone());
        if state.selected_wifi_ssid != next_selected {
            state.selected_wifi_ssid = next_selected;
            state.wifi_password.clear();
            state.spring_picker_detail.set(0.0);
        }
    }
    let selected_ssid = state.selected_wifi_ssid.clone();

    let row_h = 48.0;
    let gap = 6.0;
    let total = state.live.wifi_networks.len();
    let total_h = total as f32 * row_h + (total.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - list_rect.h).max(0.0);

    if interactive {
        state.picker_max_scroll = max_scroll;
        state.picker_scroll_target = state.picker_scroll_target.clamp(0.0, max_scroll);
        state.picker_scroll_anim = state.picker_scroll_anim.clamp(0.0, max_scroll);
    }

    let scroll = state.picker_scroll_anim.clamp(0.0, max_scroll);
    let row_w = list_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };

    renderer.scroll_fade_v(list_rect, scroll, max_scroll, || {
        for (idx, net) in state.live.wifi_networks.iter().enumerate() {
            let ry = list_y + idx as f32 * (row_h + gap) - scroll;
            if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
                continue;
            }

            let row = RectF::new(list_rect.x, ry, row_w, row_h);
            let action = HitAction::SelectWifiIdx(idx);
            let selected = selected_ssid.as_deref() == Some(net.ssid.as_str());
            let hovered = if interactive { state.hover_t(action) } else { 0.0 };
            push_clipped_hit(&mut state.hit_regions, interactive, row, list_rect, action);

            let (ft, fb, rt, rb) = if selected {
                (
                    tokens.accent_soft_top,
                    tokens.accent_soft_bottom,
                    tokens.accent_stroke,
                    tokens.card_rim_bottom,
                )
            } else {
                (
                    lerp_color(tokens.card_top, tokens.card_hover_top, hovered),
                    lerp_color(tokens.card_bottom, tokens.card_hover_bottom, hovered),
                    lerp_color(tokens.card_rim_top, tokens.accent_stroke, hovered * 0.25),
                    tokens.card_rim_bottom,
                )
            };
            renderer.draw_glass_card(row, 11.0, ft, fb, rt, rb)?;

            icons::draw_wifi(
                renderer,
                row.x + 22.0,
                row.y + row.h * 0.5,
                if net.connected {
                    tokens.accent
                } else {
                    tokens.text_secondary
                },
            )?;
            if net.secured {
                icons::draw_lock(
                    renderer,
                    row.x + 30.0,
                    row.y + row.h * 0.5 + 5.0,
                    tokens.text_secondary,
                )?;
            }

            renderer.draw_text(
                &net.ssid,
                &renderer.font_label,
                RectF::new(row.x + 42.0, row.y + 4.0, row.w - 116.0, 18.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;

            let status = if net.connected {
                "Connected"
            } else if net.has_profile {
                "Saved"
            } else {
                net.security_label()
            };
            renderer.draw_text(
                status,
                &renderer.font_micro,
                RectF::new(row.x + 42.0, row.y + 23.0, row.w - 116.0, 16.0),
                if selected || net.connected {
                    tokens.accent_text
                } else {
                    tokens.text_muted
                },
                TextAlign::LeftCenter,
            )?;

            renderer.draw_text(
                &format!("{}%", net.signal),
                &renderer.font_mono,
                RectF::new(row.x + row.w - 72.0, row.y, 58.0, row.h),
                if net.connected {
                    tokens.accent_text
                } else {
                    tokens.text_secondary
                },
                TextAlign::RightCenter,
            )?;
        }

        draw_scrollbar(renderer, tokens, list_rect, total_h, scroll)
    })?;
    draw_wifi_details(renderer, state, tokens, detail_rect, interactive)
}

fn draw_wifi_details(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    detail_rect: RectF,
    interactive: bool,
) -> Result<()> {
    let alpha = state.spring_picker_detail.value.clamp(0.0, 1.0);
    let panel = detail_rect.offset((1.0 - alpha) * 10.0, 0.0);
    let visual = tokens.with_alpha(alpha);
    renderer.draw_glass_card(
        panel,
        14.0,
        visual.card_top,
        visual.card_bottom,
        visual.card_rim_top,
        visual.card_rim_bottom,
    )?;

    let Some(network) = state
        .selected_wifi_ssid
        .as_ref()
        .and_then(|ssid| {
            state
                .live
                .wifi_networks
                .iter()
                .find(|net| &net.ssid == ssid)
        })
        .cloned()
    else {
        renderer.draw_text(
            "Network details",
            &renderer.font_label,
            RectF::new(panel.x + 14.0, panel.y + 16.0, panel.w - 28.0, 22.0),
            visual.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text_wrapped(
            "Select a network from the list to see its security and connection options.",
            &renderer.font_small,
            RectF::new(panel.x + 14.0, panel.y + 50.0, panel.w - 28.0, 54.0),
            visual.text_secondary,
        )?;
        return Ok(());
    };

    renderer.draw_text(
        &network.ssid,
        &renderer.font_label,
        RectF::new(panel.x + 14.0, panel.y + 14.0, panel.w - 28.0, 24.0),
        visual.text_primary,
        TextAlign::LeftCenter,
    )?;
    let status = if network.connected {
        "Connected"
    } else if network.has_profile {
        "Saved network"
    } else {
        "Available network"
    };
    renderer.draw_text(
        status,
        &renderer.font_small,
        RectF::new(panel.x + 14.0, panel.y + 42.0, panel.w - 28.0, 18.0),
        if network.connected {
            visual.accent
        } else {
            visual.text_secondary
        },
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &format!(
            "{}  ·  Signal {}%",
            network.security_label(),
            network.signal
        ),
        &renderer.font_micro,
        RectF::new(panel.x + 14.0, panel.y + 66.0, panel.w - 28.0, 18.0),
        visual.text_muted,
        TextAlign::LeftCenter,
    )?;

    let needs_password = !network.has_profile && network.security_requires_password();
    let unsupported = !network.has_profile && !network.security_supported_by_kaze();
    let password_rect = RectF::new(panel.x + 14.0, panel.y + 98.0, panel.w - 28.0, 34.0);
    let mut feedback_y = panel.y + 142.0;
    if needs_password && !unsupported {
        let focused = state.wifi_password_active;
        let pw_hover = if interactive {
            state.hover_t(HitAction::FocusWifiPassword)
        } else {
            0.0
        };
        if interactive {
            state.hit_regions.push(HitRegion {
                rect: password_rect,
                action: HitAction::FocusWifiPassword,
            });
        }
        if focused {
            renderer.draw_glass_card(
                password_rect,
                9.0,
                visual.nav_pill_active_top,
                visual.nav_pill_active_bottom,
                visual.accent_stroke,
                visual.card_rim_bottom,
            )?;
        } else if pw_hover > 0.01 {
            renderer.draw_rounded_card(
                password_rect,
                9.0,
                lerp_color(visual.surface_sunken, visual.card_hover_top, pw_hover * 0.45),
                Some(lerp_color(visual.surface_sunken_rim, visual.card_rim_top, pw_hover)),
            )?;
        } else {
            renderer.draw_sunken_field(password_rect, 9.0, &visual)?;
        }
        let masked = "•".repeat(state.wifi_password.chars().count());
        let display_pw = if state.wifi_password_visible {
            state.wifi_password.as_str()
        } else {
            masked.as_str()
        };
        let placeholder = if focused {
            "Type network password"
        } else {
            "Network password"
        };
        let pw_len = state.wifi_password.chars().count();
        let (cursor, sel) = if focused && state.text_edit_field == 3 {
            (state.text_edit.cursor.min(pw_len), state.text_edit.selection())
        } else {
            (pw_len, None)
        };
        renderer.draw_text_input_edited(
            display_pw,
            placeholder,
            focused,
            state.caret_visible(),
            cursor,
            sel,
            RectF::new(
                password_rect.x + 12.0,
                password_rect.y,
                password_rect.w - 54.0,
                password_rect.h,
            ),
            &visual,
        )?;
        let eye_rect = RectF::new(
            password_rect.x + password_rect.w - 36.0,
            password_rect.y + 3.0,
            30.0,
            password_rect.h - 6.0,
        );
        if interactive {
            state.hit_regions.push(HitRegion {
                rect: eye_rect,
                action: HitAction::ToggleWifiPasswordVisibility,
            });
        }
        renderer.draw_interactive_card(
            state,
            eye_rect,
            6.0,
            false,
            HitAction::ToggleWifiPasswordVisibility,
            &visual,
        )?;
        let eye_hover = if interactive {
            state.hover_t(HitAction::ToggleWifiPasswordVisibility)
        } else {
            0.0
        };
        let eye_color = if state.wifi_password_visible {
            visual.accent
        } else {
            lerp_color(visual.text_muted, visual.accent, eye_hover)
        };
        icons::draw_eye(
            renderer,
            eye_rect.x + eye_rect.w * 0.5,
            eye_rect.y + eye_rect.h * 0.5,
            eye_color,
            state.wifi_password_visible,
        )?;
        feedback_y = panel.y + 140.0;
    } else if unsupported {
        renderer.draw_text_wrapped(
            "This security type needs Windows network settings to connect.",
            &renderer.font_micro,
            RectF::new(panel.x + 14.0, panel.y + 102.0, panel.w - 28.0, 34.0),
            visual.text_secondary,
        )?;
        feedback_y = panel.y + 142.0;
    }

    let target = format!("wifi:{}", network.ssid);
    let feedback_rect = RectF::new(
        panel.x + 14.0,
        feedback_y,
        panel.w - 28.0,
        (panel.h - feedback_y + panel.y - 54.0).max(28.0),
    );
    let settings_fallback = draw_picker_feedback(renderer, state, &visual, &target, feedback_rect)?
        .unwrap_or(false)
        || unsupported;
    let working = state.live.picker_feedback.as_ref().is_some_and(|feedback| {
        feedback.target == target && feedback.status == PickerFeedbackStatus::Working
    });

    let button_y = panel.y + panel.h - 46.0;
    if settings_fallback {
        let settings_rect = RectF::new(panel.x + 14.0, button_y, 142.0, 32.0);
        if interactive {
            state.hit_regions.push(HitRegion {
                rect: settings_rect,
                action: HitAction::OpenWifiSettings,
            });
        }
        renderer.draw_interactive_card(
            state,
            settings_rect,
            9.0,
            false,
            HitAction::OpenWifiSettings,
            &visual,
        )?;
        renderer.draw_text(
            "Windows Wi-Fi",
            &renderer.font_small,
            settings_rect,
            visual.text_secondary,
            TextAlign::Center,
        )?;
    }

    let connect_rect = RectF::new(panel.x + panel.w - 112.0, button_y, 98.0, 32.0);
    let connect_label = if network.connected {
        "Connected"
    } else if working {
        "Connecting..."
    } else {
        "Connect"
    };
    if interactive && !network.connected && !working && !unsupported {
        state.hit_regions.push(HitRegion {
            rect: connect_rect,
            action: HitAction::ConnectSelectedWifi,
        });
    }
    renderer.draw_interactive_card(
        state,
        connect_rect,
        9.0,
        network.connected || working,
        HitAction::ConnectSelectedWifi,
        &visual,
    )?;
    renderer.draw_text(
        connect_label,
        &renderer.font_small,
        connect_rect,
        if network.connected || working {
            visual.accent
        } else {
            visual.text_primary
        },
        TextAlign::Center,
    )?;
    Ok(())
}

fn draw_bt_picker(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    let bt_on = state.live.controls.bluetooth_on == Some(true);
    draw_picker_header(
        renderer,
        state,
        tokens,
        content,
        "Bluetooth Devices",
        Some((bt_on, HitAction::ToggleBluetooth)),
        HitAction::RefreshBluetooth,
        None,
        interactive,
    )?;

    let (list_rect, detail_rect) = picker_columns(content);
    let list_y = list_rect.y;

    if !bt_on {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        draw_picker_empty(renderer, tokens, list_rect, "Bluetooth is turned off")?;
        return draw_picker_empty(
            renderer,
            tokens,
            detail_rect,
            "Turn on Bluetooth to browse devices",
        );
    }
    if state.live.bt_devices.is_empty() {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        draw_picker_empty(
            renderer,
            tokens,
            list_rect,
            if state.live.picker_scanning {
                "Scanning nearby devices..."
            } else {
                "No Bluetooth devices found"
            },
        )?;
        return draw_picker_empty(
            renderer,
            tokens,
            detail_rect,
            "Select a device to see pairing and connection options",
        );
    }

    if interactive
        && !state.selected_bluetooth_address.is_some_and(|address| {
            state
                .live
                .bt_devices
                .iter()
                .any(|dev| dev.address == address)
        })
    {
        let next_selected = state
            .live
            .bt_devices
            .iter()
            .find(|device| device.connected)
            .or_else(|| state.live.bt_devices.iter().find(|device| device.paired))
            .or_else(|| state.live.bt_devices.first())
            .map(|device| device.address);
        if state.selected_bluetooth_address != next_selected {
            state.selected_bluetooth_address = next_selected;
            state.spring_picker_detail.set(0.0);
        }
    }
    let selected_address = state.selected_bluetooth_address;

    let row_h = 48.0;
    let gap = 6.0;
    let total = state.live.bt_devices.len();
    let total_h = total as f32 * row_h + (total.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - list_rect.h).max(0.0);

    if interactive {
        state.picker_max_scroll = max_scroll;
        state.picker_scroll_target = state.picker_scroll_target.clamp(0.0, max_scroll);
        state.picker_scroll_anim = state.picker_scroll_anim.clamp(0.0, max_scroll);
    }

    let scroll = state.picker_scroll_anim.clamp(0.0, max_scroll);
    let row_w = list_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };

    renderer.scroll_fade_v(list_rect, scroll, max_scroll, || {
        for (idx, dev) in state.live.bt_devices.iter().enumerate() {
            let ry = list_y + idx as f32 * (row_h + gap) - scroll;
            if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
                continue;
            }

            let row = RectF::new(list_rect.x, ry, row_w, row_h);
            let action = HitAction::SelectBluetoothIdx(idx);
            let selected = selected_address == Some(dev.address);
            let hovered = if interactive { state.hover_t(action) } else { 0.0 };
            push_clipped_hit(&mut state.hit_regions, interactive, row, list_rect, action);

            let (ft, fb, rt, rb) = if selected {
                (
                    tokens.accent_soft_top,
                    tokens.accent_soft_bottom,
                    tokens.accent_stroke,
                    tokens.card_rim_bottom,
                )
            } else {
                (
                    lerp_color(tokens.card_top, tokens.card_hover_top, hovered),
                    lerp_color(tokens.card_bottom, tokens.card_hover_bottom, hovered),
                    lerp_color(tokens.card_rim_top, tokens.accent_stroke, hovered * 0.25),
                    tokens.card_rim_bottom,
                )
            };
            renderer.draw_glass_card(row, 11.0, ft, fb, rt, rb)?;

            icons::draw_bluetooth(
                renderer,
                row.x + 22.0,
                row.y + row.h * 0.5,
                if dev.connected {
                    tokens.accent
                } else {
                    tokens.text_secondary
                },
            )?;

            renderer.draw_text(
                &dev.name,
                &renderer.font_label,
                RectF::new(row.x + 42.0, row.y + 4.0, row.w - 56.0, 18.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;

            let status = if dev.connected {
                "Connected"
            } else if dev.paired {
                "Paired"
            } else {
                "Nearby · Not paired"
            };
            renderer.draw_text(
                status,
                &renderer.font_micro,
                RectF::new(row.x + 42.0, row.y + 23.0, row.w - 56.0, 16.0),
                if selected || dev.connected {
                    tokens.accent_text
                } else {
                    tokens.text_muted
                },
                TextAlign::LeftCenter,
            )?;
        }

        draw_scrollbar(renderer, tokens, list_rect, total_h, scroll)
    })?;
    draw_bluetooth_details(renderer, state, tokens, detail_rect, interactive)
}

fn draw_bluetooth_details(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    detail_rect: RectF,
    interactive: bool,
) -> Result<()> {
    let alpha = state.spring_picker_detail.value.clamp(0.0, 1.0);
    let panel = detail_rect.offset((1.0 - alpha) * 10.0, 0.0);
    let visual = tokens.with_alpha(alpha);
    renderer.draw_glass_card(
        panel,
        14.0,
        visual.card_top,
        visual.card_bottom,
        visual.card_rim_top,
        visual.card_rim_bottom,
    )?;

    let Some(device) = state
        .selected_bluetooth_address
        .and_then(|address| {
            state
                .live
                .bt_devices
                .iter()
                .find(|dev| dev.address == address)
        })
        .cloned()
    else {
        renderer.draw_text(
            "Device details",
            &renderer.font_label,
            RectF::new(panel.x + 14.0, panel.y + 16.0, panel.w - 28.0, 22.0),
            visual.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text_wrapped(
            "Select a device from the list to pair or manage its connection.",
            &renderer.font_small,
            RectF::new(panel.x + 14.0, panel.y + 50.0, panel.w - 28.0, 54.0),
            visual.text_secondary,
        )?;
        return Ok(());
    };

    renderer.draw_text(
        &device.name,
        &renderer.font_label,
        RectF::new(panel.x + 14.0, panel.y + 14.0, panel.w - 28.0, 24.0),
        visual.text_primary,
        TextAlign::LeftCenter,
    )?;
    let status = if device.connected {
        "Connected"
    } else if device.paired {
        "Paired · Ready to connect"
    } else {
        "Not paired"
    };
    renderer.draw_text(
        status,
        &renderer.font_small,
        RectF::new(panel.x + 14.0, panel.y + 42.0, panel.w - 28.0, 18.0),
        if device.connected {
            visual.accent
        } else {
            visual.text_secondary
        },
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &format!("Device address  {:012X}", device.address),
        &renderer.font_micro,
        RectF::new(panel.x + 14.0, panel.y + 68.0, panel.w - 28.0, 18.0),
        visual.text_muted,
        TextAlign::LeftCenter,
    )?;

    let target = format!("bluetooth:{:016X}", device.address);
    let feedback_rect = RectF::new(
        panel.x + 14.0,
        panel.y + 100.0,
        panel.w - 28.0,
        (panel.h - 200.0).max(28.0),
    );
    let settings_fallback =
        draw_picker_feedback(renderer, state, &visual, &target, feedback_rect)?.unwrap_or(false);
    let working = state.live.picker_feedback.as_ref().is_some_and(|feedback| {
        feedback.target == target && feedback.status == PickerFeedbackStatus::Working
    });

    let button_y = panel.y + panel.h - 46.0;
    if settings_fallback {
        let settings_rect = RectF::new(panel.x + 14.0, button_y, 142.0, 32.0);
        if interactive {
            state.hit_regions.push(HitRegion {
                rect: settings_rect,
                action: HitAction::OpenBluetoothSettings,
            });
        }
        renderer.draw_interactive_card(
            state,
            settings_rect,
            9.0,
            false,
            HitAction::OpenBluetoothSettings,
            &visual,
        )?;
        renderer.draw_text(
            "Windows Bluetooth",
            &renderer.font_small,
            settings_rect,
            visual.text_secondary,
            TextAlign::Center,
        )?;
    }

    let action_rect = RectF::new(panel.x + panel.w - 112.0, button_y, 98.0, 32.0);
    let action_label = if working {
        if device.paired {
            "Working..."
        } else {
            "Pairing..."
        }
    } else if device.connected {
        "Disconnect"
    } else if device.paired {
        "Connect"
    } else {
        "Pair device"
    };
    if interactive && !working {
        state.hit_regions.push(HitRegion {
            rect: action_rect,
            action: HitAction::ActOnSelectedBluetooth,
        });
    }
    renderer.draw_interactive_card(
        state,
        action_rect,
        9.0,
        working,
        HitAction::ActOnSelectedBluetooth,
        &visual,
    )?;
    renderer.draw_text(
        action_label,
        &renderer.font_small,
        action_rect,
        if working {
            visual.text_muted
        } else {
            visual.text_primary
        },
        TextAlign::Center,
    )?;
    Ok(())
}

fn draw_audio_picker(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    draw_picker_header(
        renderer,
        state,
        tokens,
        content,
        "Audio & Devices",
        None,
        HitAction::RefreshAudioDevices,
        Some(("Sound", HitAction::OpenSoundSettings)),
        interactive,
    )?;

    let cols_y = content.y + 42.0;
    let col_gap = 12.0;
    let col_w = ((content.w - col_gap) * 0.5).max(180.0);
    let slider_h = 48.0;
    let sec_y = cols_y + slider_h + 10.0;
    let sec_h = 20.0;
    let list_y = sec_y + sec_h + 4.0;
    let list_h = (content.y + content.h - list_y).max(60.0);

    let out_col_x = content.x;
    let in_col_x = content.x + col_w + col_gap;

    // ── Left Column: Output Volume + Output Devices ──────────────────────────
    let vol_card = RectF::new(out_col_x, cols_y, col_w, slider_h);
    let vol_val = state.volume_anim.clamp(0.0, 1.0);
    let vol_label = if state.live.audio.muted {
        "Muted".to_string()
    } else {
        format!("{}%", (vol_val * 100.0).round() as i32)
    };
    let vol_track = draw_slider_card(
        renderer,
        state,
        tokens,
        vol_card,
        "Output Volume",
        &vol_label,
        vol_val,
        true,
        HitAction::VolumeSlider,
        SliderIconKind::Speaker(state.live.audio.muted),
        Some(HitAction::ToggleMute),
        interactive,
    )?;
    if interactive {
        state.volume_slider_rect = Some(vol_track);
    }

    let out_list_rect = RectF::new(out_col_x, list_y, col_w, list_h);
    if interactive {
        state.audio_out_list_rect = Some(out_list_rect);
    }
    let out_count = state.live.audio.outputs.len();
    draw_audio_section_header(renderer, tokens, out_col_x, sec_y, col_w, sec_h, "Output Devices", out_count)?;

    // ── Right Column: Mic Volume + Microphones ───────────────────────────────
    let mic_card = RectF::new(in_col_x, cols_y, col_w, slider_h);
    let mic_enabled = state.live.audio.mic_available;
    let mic_val = state.mic_volume_anim.clamp(0.0, 1.0);
    let mic_label = if !mic_enabled {
        "N/A".to_string()
    } else if state.live.audio.mic_muted {
        "Muted".to_string()
    } else {
        format!("{}%", (mic_val * 100.0).round() as i32)
    };
    let mic_track = draw_slider_card(
        renderer,
        state,
        tokens,
        mic_card,
        "Mic Volume",
        &mic_label,
        mic_val,
        mic_enabled,
        HitAction::MicVolumeSlider,
        SliderIconKind::Mic(state.live.audio.mic_muted),
        if mic_enabled {
            Some(HitAction::ToggleMicMute)
        } else {
            None
        },
        interactive,
    )?;
    if interactive {
        state.mic_volume_slider_rect = if mic_enabled { Some(mic_track) } else { None };
    }

    // Subtle live mic peak meter anchored cleanly inside the mic card header
    if mic_enabled && !state.live.audio.mic_muted && state.live.audio.mic_peak > 0.02 {
        let level = state.live.audio.mic_peak.clamp(0.0, 1.0);
        let max_meter_w = (mic_card.w - 170.0).clamp(16.0, 38.0);
        let meter_x = mic_card.x + mic_card.w - 64.0 - max_meter_w;
        let meter_y = mic_card.y + 11.0;
        let mut meter_bg = tokens.text_muted;
        meter_bg.a *= 0.22;
        renderer.draw_rounded_card(RectF::new(meter_x, meter_y, max_meter_w, 4.0), 2.0, meter_bg, None)?;
        renderer.draw_rounded_card(
            RectF::new(meter_x, meter_y, (max_meter_w * level).max(3.0), 4.0),
            2.0,
            tokens.accent,
            None,
        )?;
    }

    let in_list_rect = RectF::new(in_col_x, list_y, col_w, list_h);
    if interactive {
        state.audio_in_list_rect = Some(in_list_rect);
    }
    let in_count = state.live.audio.inputs.len();
    draw_audio_section_header(renderer, tokens, in_col_x, sec_y, col_w, sec_h, "Microphones", in_count)?;

    // Snapshot device data to satisfy borrow checker while pushing hit regions
    let outputs: Vec<(String, String, bool)> = state
        .live
        .audio
        .outputs
        .iter()
        .map(|d| (d.id.clone(), d.name.clone(), d.is_default))
        .collect();
    let inputs: Vec<(String, String, bool)> = state
        .live
        .audio
        .inputs
        .iter()
        .map(|d| (d.id.clone(), d.name.clone(), d.is_default))
        .collect();

    // Ensure sliding pills are initialized cleanly on first draw
    let out_active_idx = outputs.iter().position(|(_, _, d)| *d);
    if let Some(idx) = out_active_idx {
        if !state.audio_out_pill_init {
            state.audio_out_pill.set(idx as f32, idx as f32 + 1.0);
            state.audio_out_pill_init = true;
        }
    }
    let in_active_idx = inputs.iter().position(|(_, _, d)| *d);
    if let Some(idx) = in_active_idx {
        if !state.audio_in_pill_init {
            state.audio_in_pill.set(idx as f32, idx as f32 + 1.0);
            state.audio_in_pill_init = true;
        }
    }

    let out_pill_span = state.audio_out_pill.span();
    let in_pill_span = state.audio_in_pill.span();

    let (out_max, out_scroll) = draw_audio_device_column(
        renderer,
        state,
        tokens,
        out_list_rect,
        &outputs,
        out_active_idx.is_some(),
        out_pill_span,
        false,
        state.audio_out_scroll_anim,
        "No active output devices",
        interactive,
    )?;
    if interactive {
        state.audio_out_max_scroll = out_max;
        state.audio_out_scroll_target = state.audio_out_scroll_target.clamp(0.0, out_max);
        state.audio_out_scroll_anim = out_scroll;
    }

    let (in_max, in_scroll) = draw_audio_device_column(
        renderer,
        state,
        tokens,
        in_list_rect,
        &inputs,
        in_active_idx.is_some(),
        in_pill_span,
        true,
        state.audio_in_scroll_anim,
        "No active microphones",
        interactive,
    )?;
    if interactive {
        state.audio_in_max_scroll = in_max;
        state.audio_in_scroll_target = state.audio_in_scroll_target.clamp(0.0, in_max);
        state.audio_in_scroll_anim = in_scroll;
    }

    Ok(())
}

fn draw_audio_section_header(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    count: usize,
) -> Result<()> {
    renderer.draw_text(
        title,
        &renderer.font_small,
        RectF::new(x + 4.0, y, w - 40.0, h),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;
    if count > 0 {
        renderer.draw_text(
            &count.to_string(),
            &renderer.font_small,
            RectF::new(x + w - 34.0, y, 30.0, h),
            tokens.text_muted,
            TextAlign::RightCenter,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_audio_device_column(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    list_rect: RectF,
    devices: &[(String, String, bool)],
    has_active: bool,
    pill_span: (f32, f32),
    is_mic: bool,
    scroll_anim: f32,
    empty_label: &str,
    interactive: bool,
) -> Result<(f32, f32)> {
    renderer.draw_sunken_field(list_rect, 14.0, tokens)?;

    if devices.is_empty() {
        renderer.draw_text(
            empty_label,
            &renderer.font_small,
            list_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return Ok((0.0, 0.0));
    }

    let pad = 6.0;
    let row_h = 46.0;
    let row_gap = 5.0;
    let stride = row_h + row_gap;
    let total_h = pad * 2.0 + devices.len() as f32 * stride - row_gap;
    let max_scroll = (total_h - list_rect.h).max(0.0);
    let scroll = scroll_anim.clamp(0.0, max_scroll);
    let inner_x = list_rect.x + pad;
    let inner_w = (list_rect.w - pad * 2.0 - if max_scroll > 0.5 { 8.0 } else { 0.0 }).max(80.0);
    let clip_rect = RectF::new(list_rect.x + 1.0, list_rect.y + 1.0, list_rect.w - 2.0, list_rect.h - 2.0);

    renderer.scroll_fade_v(clip_rect, scroll, max_scroll, || {
        // 1. Sliding StretchyPill active highlight behind rows
        if has_active {
            let (p_start, p_end) = pill_span;
            let pill_top = list_rect.y + pad - scroll + p_start * stride;
            let pill_bot = list_rect.y + pad - scroll + (p_end - 1.0) * stride + row_h;
            let pill_rect = RectF::new(inner_x, pill_top, inner_w, (pill_bot - pill_top).max(row_h));
            if pill_rect.y + pill_rect.h >= clip_rect.y - 4.0 && pill_rect.y <= clip_rect.y + clip_rect.h + 4.0 {
                renderer.draw_glass_card(
                    pill_rect,
                    10.5,
                    tokens.accent_soft_top,
                    tokens.accent_soft_bottom,
                    tokens.accent_stroke,
                    tokens.card_rim_bottom,
                )?;
                let bar_h = (pill_rect.h - 18.0).clamp(12.0, pill_rect.h - 8.0);
                let bar_y = pill_rect.y + (pill_rect.h - bar_h) * 0.5;
                renderer.draw_rounded_card(
                    RectF::new(pill_rect.x + 3.5, bar_y, 2.5, bar_h),
                    1.25,
                    tokens.accent,
                    None,
                )?;
            }
        }

        // 2. Device rows in stable natural order
        for (idx, (id, name, is_default)) in devices.iter().enumerate() {
            let row = RectF::new(inner_x, list_rect.y + pad - scroll + idx as f32 * stride, inner_w, row_h);
            if row.y + row.h < clip_rect.y - 2.0 || row.y > clip_rect.y + clip_rect.h + 2.0 {
                continue;
            }
            let action = if is_mic {
                HitAction::SelectAudioInput(idx)
            } else {
                HitAction::SelectAudioOutput(idx)
            };
            let active_t = state
                .audio_device_active_t
                .get(id)
                .copied()
                .unwrap_or(if *is_default { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0);
            let hover_t = if interactive { state.hover_t(action) } else { 0.0 };
            let press_t = if interactive { state.press_t(action) } else { 0.0 };

            push_clipped_hit(&mut state.hit_regions, interactive, row, clip_rect, action);

            // Subtle hover tint (fades out as active highlight takes over)
            let hover_alpha = hover_t * (1.0 - active_t * 0.65);
            if hover_alpha > 0.01 {
                let mut bg = tokens.nav_pill_hover;
                bg.a *= hover_alpha * 1.25;
                let inset = press_t * 1.0;
                renderer.draw_rounded_card(
                    RectF::new(
                        row.x + inset,
                        row.y + inset,
                        row.w - inset * 2.0,
                        row.h - inset * 2.0,
                    ),
                    10.5,
                    bg,
                    None,
                )?;
            }

            // Left circular icon disc (smoothly fills with accent when active)
            let disc_sz = 28.0;
            let disc_rect = RectF::new(
                row.x + 11.0,
                row.y + (row.h - disc_sz) * 0.5,
                disc_sz,
                disc_sz,
            );
            renderer.draw_accent_glass_disc(
                disc_rect,
                disc_sz * 0.5,
                tokens.nav_pill_active_top,
                tokens.nav_pill_active_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
                tokens.accent,
                active_t,
                hover_t,
                tokens.oled_t,
            )?;

            let icon_color = lerp_color(tokens.text_secondary, tokens.accent_text_on, active_t);
            let icx = disc_rect.x + disc_sz * 0.5;
            let icy = disc_rect.y + disc_sz * 0.5;
            if is_mic {
                icons::draw_mic(renderer, icx, icy, false, icon_color)?;
            } else {
                icons::draw_speaker(renderer, icx, icy, false, icon_color)?;
            }

            // Name smoothly lifts up as "Active" fades in underneath
            let text_x = disc_rect.x + disc_sz + 10.0;
            let right_reserve = 30.0;
            let text_w = (row.x + row.w - right_reserve - text_x).max(40.0);
            let name_shift = -5.5 * active_t;
            renderer.draw_text(
                name,
                &renderer.font_label,
                RectF::new(text_x, row.y + name_shift, text_w, row.h),
                lerp_color(tokens.text_secondary, tokens.text_primary, active_t.max(hover_t * 0.7)),
                TextAlign::LeftCenter,
            )?;
            if active_t > 0.04 {
                let mut sub_col = tokens.accent_text;
                sub_col.a *= active_t;
                renderer.draw_text(
                    "Active",
                    &renderer.font_small,
                    RectF::new(text_x, row.y + 22.0 + (1.0 - active_t) * 3.0, text_w, 16.0),
                    sub_col,
                    TextAlign::LeftCenter,
                )?;
            }

            // Trailing animated checkmark circle (active)
            if active_t > 0.04 {
                let s = 0.65 + 0.35 * active_t;
                let cx = row.x + row.w - 17.0;
                let cy = row.y + row.h * 0.5;
                let r = 8.0 * s;
                let mut badge_bg = tokens.accent;
                badge_bg.a *= active_t;
                renderer.draw_rounded_card(
                    RectF::new(cx - r, cy - r, r * 2.0, r * 2.0),
                    r,
                    badge_bg,
                    None,
                )?;
                let mut ck_col = tokens.accent_text_on;
                ck_col.a *= active_t;
                unsafe {
                    if let Ok(pen) = renderer.solid_brush(ck_col) {
                        renderer.rt.DrawLine(
                            D2D_POINT_2F {
                                x: cx - 3.2 * s,
                                y: cy + 0.1 * s,
                            },
                            D2D_POINT_2F {
                                x: cx - 0.9 * s,
                                y: cy + 2.5 * s,
                            },
                            &pen,
                            1.6,
                            None,
                        );
                        renderer.rt.DrawLine(
                            D2D_POINT_2F {
                                x: cx - 0.9 * s,
                                y: cy + 2.5 * s,
                            },
                            D2D_POINT_2F {
                                x: cx + 3.4 * s,
                                y: cy - 2.3 * s,
                            },
                            &pen,
                            1.6,
                            None,
                        );
                    }
                }
            }
        }

        draw_scrollbar(renderer, tokens, RectF::new(list_rect.x, list_rect.y + 4.0, list_rect.w - 1.0, list_rect.h - 8.0), total_h, scroll)
    })?;

    Ok((max_scroll, scroll))
}

fn draw_scrollbar(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    list_rect: RectF,
    total_h: f32,
    scroll: f32,
) -> Result<()> {
    let max_scroll = (total_h - list_rect.h).max(0.0);
    if max_scroll <= 0.5 {
        return Ok(());
    }
    let track_x = list_rect.x + list_rect.w - 4.0;
    let track_h = list_rect.h;
    let thumb_h = ((list_rect.h / total_h) * track_h).clamp(24.0, track_h * 0.8);
    let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
    let thumb_y = list_rect.y + ratio * (track_h - thumb_h);

    renderer.draw_rounded_card(
        RectF::new(track_x, thumb_y, 3.5, thumb_h),
        1.75,
        tokens.text_muted,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_picker_header(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    title: &str,
    radio_toggle: Option<(bool, HitAction)>,
    refresh_action: HitAction,
    extra_btn: Option<(&str, HitAction)>,
    interactive: bool,
) -> Result<()> {
    let back_rect = RectF::new(content.x, content.y, 74.0, 32.0);
    push_hit(state, interactive, back_rect, HitAction::CloseControlsSubView);
    if interactive {
        renderer.draw_interactive_card(
            state,
            back_rect,
            10.0,
            false,
            HitAction::CloseControlsSubView,
            tokens,
        )?;
    } else {
        renderer.draw_glass_card(
            back_rect,
            10.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
    }
    icons::draw_chevron_h(
        renderer,
        back_rect.x + 16.0,
        back_rect.y + back_rect.h * 0.5,
        false,
        4.0,
        tokens.text_primary,
    )?;
    renderer.draw_text(
        "Back",
        &renderer.font_small,
        RectF::new(back_rect.x + 24.0, back_rect.y, 42.0, back_rect.h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(content.x + 86.0, content.y, 240.0, 32.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let mut right_edge = content.x + content.w;

    if let Some((radio_on, toggle_action)) = radio_toggle {
        let toggle_rect = RectF::new(right_edge - 64.0, content.y, 64.0, 32.0);
        right_edge = toggle_rect.x - 8.0;
        let toggle_hover = if interactive {
            state.hover_t(toggle_action)
        } else {
            0.0
        };
        push_hit(state, interactive, toggle_rect, toggle_action);
        renderer.draw_glass_card(
            toggle_rect,
            10.0,
            if radio_on {
                tokens.accent_soft_top
            } else {
                lerp_color(tokens.card_top, tokens.card_hover_top, toggle_hover)
            },
            if radio_on {
                tokens.accent_soft_bottom
            } else {
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, toggle_hover)
            },
            if radio_on {
                tokens.accent_stroke
            } else {
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, toggle_hover * 0.25)
            },
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            if radio_on { "On" } else { "Off" },
            &renderer.font_small,
            toggle_rect,
            if radio_on {
                tokens.accent
            } else {
                tokens.text_secondary
            },
            TextAlign::Center,
        )?;
    }

    if let Some((label, extra_action)) = extra_btn {
        let extra_rect = RectF::new(right_edge - 68.0, content.y, 68.0, 32.0);
        right_edge = extra_rect.x - 8.0;
        let extra_hover = if interactive {
            state.hover_t(extra_action)
        } else {
            0.0
        };
        push_hit(state, interactive, extra_rect, extra_action);
        renderer.draw_glass_card(
            extra_rect,
            10.0,
            lerp_color(tokens.card_top, tokens.card_hover_top, extra_hover),
            lerp_color(tokens.card_bottom, tokens.card_hover_bottom, extra_hover),
            lerp_color(tokens.card_rim_top, tokens.accent_stroke, extra_hover * 0.25),
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            label,
            &renderer.font_small,
            extra_rect,
            tokens.text_secondary,
            TextAlign::Center,
        )?;
    }

    let scan_rect = RectF::new(right_edge - 70.0, content.y, 70.0, 32.0);
    let scanning = state.live.picker_scanning;
    let scan_hover = if interactive {
        state.hover_t(refresh_action)
    } else {
        0.0
    };
    push_hit(state, interactive, scan_rect, refresh_action);
    let base_top = lerp_color(tokens.card_top, tokens.card_hover_top, scan_hover);
    let base_bottom = lerp_color(tokens.card_bottom, tokens.card_hover_bottom, scan_hover);
    let base_rim = lerp_color(tokens.card_rim_top, tokens.accent_stroke, scan_hover * 0.25);
    renderer.draw_glass_card(
        scan_rect,
        10.0,
        if scanning {
            lerp_color(base_top, tokens.accent_soft_top, 0.45)
        } else {
            base_top
        },
        if scanning {
            lerp_color(base_bottom, tokens.accent_soft_bottom, 0.45)
        } else {
            base_bottom
        },
        if scanning {
            lerp_color(base_rim, tokens.accent_stroke, 0.35)
        } else {
            base_rim
        },
        tokens.card_rim_bottom,
    )?;
    if scanning {
        let track_color = D2D1_COLOR_F {
            a: (tokens.text_primary.a * 0.16).clamp(0.0, 1.0),
            ..tokens.text_primary
        };
        draw_scan_spinner(
            renderer,
            scan_rect.x + scan_rect.w * 0.5,
            scan_rect.y + scan_rect.h * 0.5,
            state.pulse_phase,
            track_color,
            tokens.accent,
        )?;
    } else {
        renderer.draw_text(
            "Scan",
            &renderer.font_small,
            scan_rect,
            tokens.text_primary,
            TextAlign::Center,
        )?;
    }

    Ok(())
}

/// Draws a clean indeterminate circular arc spinner inside the picker Scan button.
fn draw_scan_spinner(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    phase: f32,
    track_color: D2D1_COLOR_F,
    arc_color: D2D1_COLOR_F,
) -> Result<()> {
    let radius = 6.5;
    let stroke_w = 1.9;
    // Use integer multiples of `phase` so the animation wraps seamlessly modulo TAU.
    let sweep = 1.32 + 3.04 * (0.5 + 0.5 * phase.sin());
    let start_angle = phase + 0.35 * phase.cos();
    let end_angle = start_angle + sweep;

    let start_pt = D2D_POINT_2F {
        x: cx + radius * start_angle.cos(),
        y: cy + radius * start_angle.sin(),
    };
    let end_pt = D2D_POINT_2F {
        x: cx + radius * end_angle.cos(),
        y: cy + radius * end_angle.sin(),
    };
    let arc_size = if sweep > std::f32::consts::PI {
        D2D1_ARC_SIZE_LARGE
    } else {
        D2D1_ARC_SIZE_SMALL
    };

    unsafe {
        let track_brush = renderer.solid_brush(track_color)?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: radius,
                radiusY: radius,
            },
            &track_brush,
            stroke_w,
            None,
        );

        let arc_brush = renderer.solid_brush(arc_color)?;
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: end_pt,
            size: D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: arc_size,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        renderer
            .rt
            .DrawGeometry(&geom, &arc_brush, stroke_w, Some(&renderer.round_stroke));
    }
    Ok(())
}

fn draw_picker_empty(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    box_rect: RectF,
    msg: &str,
) -> Result<()> {
    renderer.draw_glass_card(
        box_rect,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        msg,
        &renderer.font_body,
        box_rect,
        tokens.text_secondary,
        TextAlign::Center,
    )?;
    Ok(())
}

pub(crate) fn format_mm_ss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{}:{:02}", m, s)
}

#[derive(Clone, Copy)]
enum SliderIconKind {
    Speaker(bool),
    Mic(bool),
    Sun,
}

#[allow(clippy::too_many_arguments)]
fn draw_slider_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    card: RectF,
    label: &str,
    value_text: &str,
    ratio: f32,
    enabled: bool,
    action: HitAction,
    icon_kind: SliderIconKind,
    icon_action: Option<HitAction>,
    interactive: bool,
) -> Result<RectF> {
    renderer.draw_glass_card(
        card,
        12.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let icon_hit = RectF::new(card.x + 4.0, card.y + 4.0, 28.0, card.h - 8.0);
    let icon_hover = if interactive {
        icon_action.map(|a| state.hover_t(a)).unwrap_or(0.0)
    } else {
        0.0
    };
    if let Some(ia) = icon_action {
        push_hit(state, interactive, icon_hit, ia);
        if icon_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= icon_hover;
            renderer.draw_rounded_card(icon_hit, 8.0, bg, None)?;
        }
    }

    let base_icon_col = if enabled {
        tokens.text_secondary
    } else {
        tokens.text_muted
    };
    let icon_color = lerp_color(base_icon_col, tokens.text_primary, icon_hover);
    match icon_kind {
        SliderIconKind::Sun => {
            icons::draw_sun(renderer, card.x + 19.0, card.y + card.h * 0.5, icon_color)?
        }
        SliderIconKind::Speaker(muted) => {
            icons::draw_speaker(renderer, card.x + 19.0, card.y + card.h * 0.5, muted, icon_color)?
        }
        SliderIconKind::Mic(muted) => {
            icons::draw_mic(renderer, card.x + 19.0, card.y + card.h * 0.5, muted, icon_color)?
        }
    }

    renderer.draw_text(
        label,
        &renderer.font_small,
        RectF::new(card.x + 36.0, card.y + 5.0, 100.0, 16.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        value_text,
        &renderer.font_mono,
        RectF::new(card.x + card.w - 60.0, card.y + 5.0, 48.0, 16.0),
        if enabled {
            tokens.accent
        } else {
            tokens.text_muted
        },
        TextAlign::RightCenter,
    )?;

    let track = RectF::new(card.x + 36.0, card.y + card.h - 19.0, card.w - 50.0, 8.0);
    if enabled {
        push_hit(
            state,
            interactive,
            RectF::new(track.x - 4.0, track.y - 8.0, track.w + 8.0, 24.0),
            action,
        );
    }
    renderer.draw_sunken_field(track, 4.0, tokens)?;

    if enabled {
        let clamped = ratio.clamp(0.0, 1.0);
        let fill_w = (track.w * clamped).max(8.0);
        renderer.draw_rounded_card(
            RectF::new(track.x, track.y, fill_w, track.h),
            4.0,
            tokens.accent,
            None,
        )?;
        let dragging = match action {
            HitAction::VolumeSlider => state.active_drag == Some(ActiveDrag::Volume),
            HitAction::MicVolumeSlider => state.active_drag == Some(ActiveDrag::MicVolume),
            HitAction::BrightnessSlider => state.active_drag == Some(ActiveDrag::Brightness),
            _ => false,
        };
        let thumb_boost = if dragging {
            1.0
        } else if interactive {
            state.hover_t(action)
        } else {
            0.0
        };
        let tx = (track.x + track.w * clamped).clamp(track.x + 4.0, track.x + track.w - 4.0);
        let ty = track.y + track.h * 0.5;
        if thumb_boost > 0.01 {
            let mut inner = tokens.accent;
            inner.a = 0.35 * thumb_boost;
            let mut outer = tokens.accent;
            outer.a = 0.0;
            renderer.draw_radial_glow(tx, ty, 13.0, 13.0, inner, outer)?;
        }
        let tr = 5.5 + thumb_boost * 2.0;
        unsafe {
            let b = renderer.solid_brush(tokens.text_primary)?;
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: tx, y: ty },
                    radiusX: tr,
                    radiusY: tr,
                },
                &b,
            );
        }
    }

    Ok(track)
}
