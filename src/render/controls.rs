use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{ActiveDrag, AppState, ControlsSubView, HitAction, HitRegion, RectF};
use crate::theme::ThemeTokens;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;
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

/// Renders Section 2's Controls tab with smooth slide+crossfade transitions between Main and Pickers.
pub fn draw_controls_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let t = state.subview_anim.clamp(0.0, 1.0);
    renderer.push_clip(content);

    if t <= 0.005 {
        draw_main_controls(renderer, state, tokens, content, true)?;
    } else if t >= 0.995 {
        draw_picker_view(renderer, state, tokens, content, state.active_picker, true)?;
    } else {
        let ease = t * t * (3.0 - 2.0 * t);
        let main_interactive = state.subview_target < 0.5;

        let main_rect = content.offset(-ease * 34.0, 0.0);
        let main_tokens = tokens.with_alpha(1.0 - ease);
        draw_main_controls(renderer, state, &main_tokens, main_rect, main_interactive)?;

        let picker_rect = content.offset((1.0 - ease) * 44.0, 0.0);
        let picker_tokens = tokens.with_alpha(ease);
        draw_picker_view(
            renderer,
            state,
            &picker_tokens,
            picker_rect,
            state.active_picker,
            !main_interactive,
        )?;
    }

    renderer.pop_clip();
    Ok(())
}

fn draw_picker_view(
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
    let cols = 3;
    let gap = 10.0;
    let tile_w = (content.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let tile_h = 54.0;

    let wifi_on = state.live.controls.wifi_on;
    let bt_on = state.live.controls.bluetooth_on;
    let audio_on = !state.live.audio.muted;
    let nl_on = state.live.controls.night_light_on;
    let dm_on = state.live.controls.dark_mode_on;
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

    struct TileSpec<'a> {
        title: &'a str,
        sub: String,
        active: bool,
        icon_action: HitAction,
        body_action: HitAction,
        expandable: bool,
        icon: TileIcon,
    }

    let tiles = [
        TileSpec {
            title: "Wi-Fi",
            sub: match wifi_on {
                Some(true) => connected_ssid.unwrap_or("On").to_string(),
                Some(false) => "Off".to_string(),
                None => "Unavailable".to_string(),
            },
            active: wifi_on == Some(true),
            icon_action: HitAction::ToggleWifi,
            body_action: HitAction::OpenWifiPicker,
            expandable: true,
            icon: TileIcon::Wifi,
        },
        TileSpec {
            title: "Bluetooth",
            sub: match bt_on {
                Some(true) => connected_bt.unwrap_or("On").to_string(),
                Some(false) => "Off".to_string(),
                None => "Unavailable".to_string(),
            },
            active: bt_on == Some(true),
            icon_action: HitAction::ToggleBluetooth,
            body_action: HitAction::OpenBluetoothPicker,
            expandable: true,
            icon: TileIcon::Bluetooth,
        },
        TileSpec {
            title: "Audio",
            sub: if !audio_on {
                "Muted".to_string()
            } else {
                state.live.audio.device_name.clone()
            },
            active: audio_on,
            icon_action: HitAction::ToggleMute,
            body_action: HitAction::OpenAudioPicker,
            expandable: true,
            icon: TileIcon::Audio(!audio_on),
        },
        TileSpec {
            title: "Night Light",
            sub: if nl_on { "On" } else { "Off" }.to_string(),
            active: nl_on,
            icon_action: HitAction::ToggleNightLight,
            body_action: HitAction::ToggleNightLight,
            expandable: false,
            icon: TileIcon::NightLight,
        },
        TileSpec {
            title: "Dark Mode",
            sub: if dm_on { "On" } else { "Light" }.to_string(),
            active: dm_on,
            icon_action: HitAction::ToggleDarkMode,
            body_action: HitAction::ToggleDarkMode,
            expandable: false,
            icon: TileIcon::DarkMode,
        },
        TileSpec {
            title: "Stay Awake",
            sub: if awake_on { "Active" } else { "Off" }.to_string(),
            active: awake_on,
            icon_action: HitAction::ToggleKeepAwake,
            body_action: HitAction::ToggleKeepAwake,
            expandable: false,
            icon: TileIcon::KeepAwake,
        },
    ];

    for (idx, tile) in tiles.iter().enumerate() {
        let row = (idx / cols) as f32;
        let col = (idx % cols) as f32;
        let rect = RectF::new(
            content.x + col * (tile_w + gap),
            content.y + row * (tile_h + 8.0),
            tile_w,
            tile_h,
        );

        let badge_hit = RectF::new(rect.x, rect.y, 48.0, rect.h);
        if tile.expandable {
            let body_hit = RectF::new(rect.x + 48.0, rect.y, rect.w - 48.0, rect.h);
            push_hit(state, interactive, body_hit, tile.body_action);
            push_hit(state, interactive, badge_hit, tile.icon_action);
        } else {
            push_hit(state, interactive, rect, tile.body_action);
        }

        let hover_t = if interactive {
            state
                .hover_t(tile.body_action)
                .max(state.hover_t(tile.icon_action))
        } else {
            0.0
        };
        let press_t = if interactive {
            state
                .press_t(tile.body_action)
                .max(state.press_t(tile.icon_action))
        } else {
            0.0
        };
        let inset = press_t * 1.1;
        let draw_rect = RectF::new(
            rect.x + inset,
            rect.y + inset,
            rect.w - inset * 2.0,
            rect.h - inset * 2.0,
        );

        let (ft, fb, rt, rb) = if tile.active {
            (
                lerp_color(tokens.accent_soft_top, tokens.accent_stroke, hover_t * 0.25),
                tokens.accent_soft_bottom,
                lerp_color(tokens.accent_stroke, tokens.accent, hover_t * 0.35),
                tokens.card_rim_bottom,
            )
        } else {
            (
                lerp_color(tokens.card_top, tokens.card_hover_top, hover_t),
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, hover_t),
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, hover_t * 0.28),
                tokens.card_rim_bottom,
            )
        };
        renderer.draw_glass_card(draw_rect, (13.0 - inset * 0.5).max(4.0), ft, fb, rt, rb)?;

        let badge = RectF::new(rect.x + 10.0, rect.y + 11.0, 32.0, 32.0);
        let badge_hovered =
            interactive && tile.expandable && state.hover_action == Some(tile.icon_action);
        renderer.draw_rounded_card(
            badge,
            10.0,
            if tile.active {
                tokens.accent
            } else if badge_hovered {
                tokens.nav_pill_active_top
            } else {
                tokens.nav_pill_hover
            },
            None,
        )?;
        let icon_color = if tile.active {
            tokens.accent_text_on
        } else {
            tokens.text_primary
        };
        let icx = badge.x + badge.w * 0.5;
        let icy = badge.y + badge.h * 0.5;
        match tile.icon {
            TileIcon::Wifi => icons::draw_wifi(renderer, icx, icy, icon_color)?,
            TileIcon::Bluetooth => icons::draw_bluetooth(renderer, icx, icy, icon_color)?,
            TileIcon::Audio(muted) => icons::draw_speaker(renderer, icx, icy, muted, icon_color)?,
            TileIcon::NightLight => icons::draw_moon(renderer, icx, icy, icon_color)?,
            TileIcon::DarkMode => icons::draw_contrast(renderer, icx, icy, icon_color)?,
            TileIcon::KeepAwake => icons::draw_bolt(renderer, icx, icy, icon_color)?,
        }

        let text_w = rect.w - if tile.expandable { 74.0 } else { 58.0 };
        renderer.draw_text(
            tile.title,
            &renderer.font_label,
            RectF::new(rect.x + 50.0, rect.y + 9.0, text_w, 18.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            &tile.sub,
            &renderer.font_small,
            RectF::new(rect.x + 50.0, rect.y + 27.0, text_w, 16.0),
            if tile.active {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::LeftCenter,
        )?;

        if tile.expandable {
            icons::draw_chevron_h(
                renderer,
                rect.x + rect.w - 15.0,
                rect.y + rect.h * 0.5,
                true,
                4.2,
                if interactive && state.hover_action == Some(tile.body_action) {
                    tokens.text_primary
                } else {
                    tokens.text_muted
                },
            )?;
        }
    }

    // Side-by-side Glass Sliders: Master Volume & Display Brightness
    let sliders_y = content.y + tile_h * 2.0 + 18.0;
    let slider_w = (content.w - gap) * 0.5;
    let slider_h = 46.0;

    let vol_card = RectF::new(content.x, sliders_y, slider_w, slider_h);
    let vol_val = if state.live.audio.muted {
        0.0
    } else {
        state.live.audio.volume
    };
    let vol_track = draw_slider_card(
        renderer,
        state,
        tokens,
        vol_card,
        "Volume",
        &format!("{}%", (vol_val * 100.0).round() as i32),
        vol_val,
        true,
        HitAction::VolumeSlider,
        SliderIconKind::Speaker(state.live.audio.muted),
        None,
        interactive,
    )?;
    if interactive {
        state.volume_slider_rect = Some(vol_track);
    }

    let bri_card = RectF::new(content.x + slider_w + gap, sliders_y, slider_w, slider_h);
    let (bri_val, bri_label, bri_enabled) = match state.live.controls.brightness {
        Some(b) => (b as f32 / 100.0, format!("{}%", b), true),
        None => (0.0, "N/A".to_string(), false),
    };
    let bri_track = draw_slider_card(
        renderer,
        state,
        tokens,
        bri_card,
        "Brightness",
        &bri_label,
        bri_val,
        bri_enabled,
        HitAction::BrightnessSlider,
        SliderIconKind::Sun,
        None,
        interactive,
    )?;
    if interactive {
        state.brightness_slider_rect = if bri_enabled { Some(bri_track) } else { None };
    }

    // Clean Now Playing Music Player Glass Card
    let np_y = sliders_y + slider_h + 10.0;
    let np_h = (content.y + content.h - np_y).max(96.0);
    let np_card = RectF::new(content.x, np_y, content.w, np_h);

    renderer.draw_glass_card(
        np_card,
        14.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let art_rect = RectF::new(np_card.x + 14.0, np_card.y + 30.0, 50.0, 50.0);

    if state.live.media.active {
        renderer.push_clip(np_card);
        let mut inner = renderer.cached_art_glow.unwrap_or(tokens.accent);
        inner.a = 0.22;
        let mut outer = inner;
        outer.a = 0.0;
        renderer.draw_radial_glow(
            art_rect.x + art_rect.w * 0.5,
            art_rect.y + art_rect.h * 0.5,
            135.0,
            68.0,
            inner,
            outer,
        )?;
        renderer.pop_clip();
    }

    let dev_text = if state.live.media.app_id.is_empty() {
        state.live.audio.device_name.clone()
    } else {
        format!(
            "{}  ·  {}",
            state.live.audio.device_name, state.live.media.app_id
        )
    };
    let eq_reserve = if state.live.media.playing { 34.0 } else { 0.0 };
    renderer.draw_text(
        &dev_text,
        &renderer.font_small,
        RectF::new(np_card.x + 14.0, np_card.y + 8.0, np_card.w - 28.0 - eq_reserve, 16.0),
        tokens.accent,
        TextAlign::LeftCenter,
    )?;

    if state.live.media.playing {
        let bars_x = np_card.x + np_card.w - 36.0;
        let cy = np_card.y + 16.0;
        for i in 0..5 {
            let level = state.wave_bars[i];
            let bh = (2.5 + level * 9.5).clamp(2.5, 12.0);
            renderer.draw_rounded_card(
                RectF::new(bars_x + i as f32 * 4.2, cy - bh * 0.5, 2.2, bh),
                1.1,
                tokens.accent,
                None,
            )?;
        }
    }

    if !renderer.draw_album_art(art_rect, 10.0)? {
        renderer.draw_glass_card(
            art_rect,
            10.0,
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
            10.0,
            D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            Some(tokens.card_rim_top),
        )?;
    }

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
        "Play music or video to control it here"
    };

    let meta_x = art_rect.x + art_rect.w + 12.0;
    let controls_w = 114.0;
    let meta_w = (np_card.x + np_card.w - controls_w - 16.0 - meta_x).max(80.0);
    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(meta_x, np_card.y + 31.0, meta_w, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        artist,
        &renderer.font_small,
        RectF::new(meta_x, np_card.y + 53.0, meta_w, 18.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Playback transport buttons
    let btn_cy = np_card.y + 53.0;
    let next_rect = RectF::new(np_card.x + np_card.w - 42.0, btn_cy - 15.0, 30.0, 30.0);
    let play_rect = RectF::new(np_card.x + np_card.w - 80.0, btn_cy - 17.0, 34.0, 34.0);
    let prev_rect = RectF::new(np_card.x + np_card.w - 114.0, btn_cy - 15.0, 30.0, 30.0);

    push_hit(state, interactive, prev_rect, HitAction::MediaPrev);
    push_hit(state, interactive, play_rect, HitAction::MediaPlayPause);
    push_hit(state, interactive, next_rect, HitAction::MediaNext);

    let prev_hover = if interactive {
        state.hover_t(HitAction::MediaPrev)
    } else {
        0.0
    };
    if prev_hover > 0.01 {
        let mut bg = tokens.nav_pill_hover;
        bg.a *= prev_hover;
        renderer.draw_rounded_card(prev_rect, 15.0, bg, None)?;
    }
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
    let p_inset = play_press * 1.4;
    let play_draw = RectF::new(
        play_rect.x + p_inset,
        play_rect.y + p_inset,
        play_rect.w - p_inset * 2.0,
        play_rect.h - p_inset * 2.0,
    );
    renderer.draw_rounded_card(
        play_draw,
        17.0,
        lerp_color(tokens.accent, tokens.text_primary, play_hover),
        None,
    )?;
    if state.live.media.playing {
        icons::draw_pause(
            renderer,
            play_rect.x + play_rect.w * 0.5,
            play_rect.y + play_rect.h * 0.5,
            5.5,
            tokens.accent_text_on,
        )?;
    } else {
        icons::draw_play(
            renderer,
            play_rect.x + play_rect.w * 0.5 + 1.0,
            play_rect.y + play_rect.h * 0.5,
            5.5,
            tokens.accent_text_on,
        )?;
    }

    let next_hover = if interactive {
        state.hover_t(HitAction::MediaNext)
    } else {
        0.0
    };
    if next_hover > 0.01 {
        let mut bg = tokens.nav_pill_hover;
        bg.a *= next_hover;
        renderer.draw_rounded_card(next_rect, 15.0, bg, None)?;
    }
    icons::draw_skip(
        renderer,
        next_rect.x + next_rect.w * 0.5,
        next_rect.y + next_rect.h * 0.5,
        true,
        tokens.text_primary,
    )?;

    // Track Timeline Progress Bar
    let bar_y = np_card.y + np_card.h - 15.0;
    let dur = state.live.media.duration_secs;
    let pos = state.live.media.position_secs.min(dur.max(0.0));
    let ratio = if dur > 0.5 {
        (pos / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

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

    renderer.draw_text(
        &pos_str,
        &renderer.font_mono,
        RectF::new(np_card.x + 14.0, bar_y - 7.0, 42.0, 14.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &dur_str,
        &renderer.font_mono,
        RectF::new(np_card.x + np_card.w - 56.0, bar_y - 7.0, 42.0, 14.0),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    let tl_x = np_card.x + 60.0;
    let tl_w = (np_card.w - 120.0).max(40.0);
    let tl_track = RectF::new(tl_x, bar_y - 2.0, tl_w, 4.0);
    renderer.draw_rounded_card(tl_track, 2.0, tokens.nav_pill_hover, None)?;
    if ratio > 0.0 {
        let fill_w = (tl_w * ratio).max(4.0);
        renderer.draw_rounded_card(
            RectF::new(tl_x, bar_y - 2.0, fill_w, 4.0),
            2.0,
            tokens.accent,
            None,
        )?;
        unsafe {
            let dot = renderer.solid_brush(tokens.text_primary)?;
            renderer.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: (tl_x + fill_w).clamp(tl_x, tl_x + tl_w),
                        y: bar_y,
                    },
                    radiusX: 4.0,
                    radiusY: 4.0,
                },
                &dot,
            );
        }
    }

    Ok(())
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

    let list_y = content.y + 42.0;
    let list_rect = RectF::new(
        content.x,
        list_y,
        content.w,
        (content.y + content.h - list_y).max(48.0),
    );

    if !wifi_on {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        return draw_picker_empty(renderer, tokens, list_rect, "Wi-Fi is turned off");
    }
    if state.live.wifi_networks.is_empty() {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        return draw_picker_empty(
            renderer,
            tokens,
            list_rect,
            "Scanning for nearby Wi-Fi networks...",
        );
    }

    let row_h = 44.0;
    let gap = 7.0;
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

    renderer.push_clip(list_rect);

    for (idx, net) in state.live.wifi_networks.iter().enumerate() {
        let ry = list_y + idx as f32 * (row_h + gap) - scroll;
        if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
            continue;
        }

        let row = RectF::new(list_rect.x, ry, row_w, row_h);
        let action = HitAction::ConnectWifiIdx(idx);
        let hovered = interactive && state.hover_action == Some(action);
        push_clipped_hit(&mut state.hit_regions, interactive, row, list_rect, action);

        let (ft, fb, rt, rb) = if net.connected {
            (
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )
        } else if hovered {
            (
                tokens.card_hover_top,
                tokens.card_hover_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )
        } else {
            (
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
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

        renderer.draw_text(
            &net.ssid,
            &renderer.font_label,
            RectF::new(row.x + 42.0, row.y + 5.0, row.w - 180.0, 18.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let status = if net.connected {
            "Connected"
        } else if net.has_profile {
            "Saved · Click to connect"
        } else if net.secured {
            "Secured · Click to connect"
        } else {
            "Open · Click to connect"
        };
        renderer.draw_text(
            status,
            &renderer.font_small,
            RectF::new(row.x + 42.0, row.y + 22.0, row.w - 180.0, 16.0),
            if net.connected {
                tokens.accent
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
                tokens.accent
            } else {
                tokens.text_secondary
            },
            TextAlign::RightCenter,
        )?;
    }

    draw_scrollbar(renderer, tokens, list_rect, total_h, scroll)?;
    renderer.pop_clip();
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

    let list_y = content.y + 42.0;
    let list_rect = RectF::new(
        content.x,
        list_y,
        content.w,
        (content.y + content.h - list_y).max(48.0),
    );

    if !bt_on {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        return draw_picker_empty(renderer, tokens, list_rect, "Bluetooth is turned off");
    }
    if state.live.bt_devices.is_empty() {
        if interactive {
            state.picker_max_scroll = 0.0;
        }
        return draw_picker_empty(
            renderer,
            tokens,
            list_rect,
            "No Bluetooth devices found — click Scan",
        );
    }

    let row_h = 44.0;
    let gap = 7.0;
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

    renderer.push_clip(list_rect);

    for (idx, dev) in state.live.bt_devices.iter().enumerate() {
        let ry = list_y + idx as f32 * (row_h + gap) - scroll;
        if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
            continue;
        }

        let row = RectF::new(list_rect.x, ry, row_w, row_h);
        let action = HitAction::ToggleBluetoothIdx(idx);
        let hovered = interactive && state.hover_action == Some(action);
        push_clipped_hit(&mut state.hit_regions, interactive, row, list_rect, action);

        let (ft, fb, rt, rb) = if dev.connected {
            (
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )
        } else if hovered {
            (
                tokens.card_hover_top,
                tokens.card_hover_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )
        } else {
            (
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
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
            RectF::new(row.x + 42.0, row.y + 5.0, row.w - 170.0, 18.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let status = if dev.connected {
            "Connected · Click to disconnect"
        } else if dev.paired {
            "Paired · Click to connect"
        } else {
            "Nearby · Click to pair"
        };
        renderer.draw_text(
            status,
            &renderer.font_small,
            RectF::new(row.x + 42.0, row.y + 22.0, row.w - 170.0, 16.0),
            if dev.connected {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::LeftCenter,
        )?;

        renderer.draw_text(
            if dev.connected { "Disconnect" } else { "Connect" },
            &renderer.font_small,
            RectF::new(row.x + row.w - 94.0, row.y, 80.0, row.h),
            if dev.connected || hovered {
                tokens.accent
            } else {
                tokens.text_secondary
            },
            TextAlign::RightCenter,
        )?;
    }

    draw_scrollbar(renderer, tokens, list_rect, total_h, scroll)?;
    renderer.pop_clip();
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

    // Pinned top controls: Output Volume & Mic Volume sliders (with click-icon-to-mute)
    let sliders_y = content.y + 42.0;
    let gap = 10.0;
    let slider_w = (content.w - gap) * 0.5;
    let slider_h = 50.0;

    let vol_card = RectF::new(content.x, sliders_y, slider_w, slider_h);
    let vol_val = if state.live.audio.muted {
        0.0
    } else {
        state.live.audio.volume
    };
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

    let mic_card = RectF::new(content.x + slider_w + gap, sliders_y, slider_w, slider_h);
    let mic_enabled = state.live.audio.mic_available;
    let mic_val = if !mic_enabled || state.live.audio.mic_muted {
        0.0
    } else {
        state.live.audio.mic_volume
    };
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

    // Subtle live mic input meter dot in top-right corner of mic card when active
    if mic_enabled && !state.live.audio.mic_muted && state.live.audio.mic_peak > 0.02 {
        let level = state.live.audio.mic_peak.clamp(0.0, 1.0);
        let meter_w = 24.0 * level;
        renderer.draw_rounded_card(
            RectF::new(mic_card.x + 114.0, mic_card.y + 11.0, meter_w.max(3.0), 4.0),
            2.0,
            tokens.accent,
            None,
        )?;
    }

    // Scrollable Outputs + Microphones list
    let list_y = sliders_y + slider_h + 10.0;
    let list_rect = RectF::new(
        content.x,
        list_y,
        content.w,
        (content.y + content.h - list_y).max(60.0),
    );

    let out_count = state.live.audio.outputs.len();
    let in_count = state.live.audio.inputs.len();
    let row_h = 40.0;
    let row_gap = 6.0;
    let sec_h = 20.0;

    let mut total_h = sec_h + 4.0;
    if out_count == 0 {
        total_h += row_h + 6.0;
    } else {
        total_h += out_count as f32 * (row_h + row_gap);
    }
    total_h += 8.0 + sec_h + 4.0;
    if in_count == 0 {
        total_h += row_h;
    } else {
        total_h += in_count as f32 * (row_h + row_gap) - row_gap;
    }

    let max_scroll = (total_h - list_rect.h).max(0.0);
    if interactive {
        state.picker_max_scroll = max_scroll;
        state.picker_scroll_target = state.picker_scroll_target.clamp(0.0, max_scroll);
        state.picker_scroll_anim = state.picker_scroll_anim.clamp(0.0, max_scroll);
    }

    let scroll = state.picker_scroll_anim.clamp(0.0, max_scroll);
    let row_w = list_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };

    renderer.push_clip(list_rect);

    let mut cur_y = list_y - scroll;

    // Output Devices section
    if cur_y + sec_h >= list_rect.y - 2.0 && cur_y <= list_rect.y + list_rect.h + 2.0 {
        renderer.draw_text(
            "Output Devices",
            &renderer.font_small,
            RectF::new(list_rect.x + 2.0, cur_y, row_w, sec_h),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;
    }
    cur_y += sec_h + 4.0;

    if out_count == 0 {
        let empty = RectF::new(list_rect.x, cur_y, row_w, row_h);
        if empty.y + empty.h >= list_rect.y && empty.y <= list_rect.y + list_rect.h {
            renderer.draw_glass_card(
                empty,
                11.0,
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
            renderer.draw_text(
                "No active output devices detected",
                &renderer.font_small,
                empty,
                tokens.text_muted,
                TextAlign::Center,
            )?;
        }
        cur_y += row_h + 6.0;
    } else {
        for (idx, dev) in state.live.audio.outputs.iter().enumerate() {
            let row = RectF::new(list_rect.x, cur_y, row_w, row_h);
            cur_y += row_h + row_gap;
            if row.y + row.h < list_rect.y - 2.0 || row.y > list_rect.y + list_rect.h + 2.0 {
                continue;
            }
            draw_audio_device_row(
                renderer,
                &mut state.hit_regions,
                state.hover_action,
                tokens,
                row,
                list_rect,
                &dev.name,
                dev.is_default,
                false,
                HitAction::SelectAudioOutput(idx),
                interactive,
            )?;
        }
    }

    cur_y += 8.0;

    // Microphones (Input) section
    if cur_y + sec_h >= list_rect.y - 2.0 && cur_y <= list_rect.y + list_rect.h + 2.0 {
        renderer.draw_text(
            "Microphones (Input)",
            &renderer.font_small,
            RectF::new(list_rect.x + 2.0, cur_y, row_w, sec_h),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;
    }
    cur_y += sec_h + 4.0;

    if in_count == 0 {
        let empty = RectF::new(list_rect.x, cur_y, row_w, row_h);
        if empty.y + empty.h >= list_rect.y && empty.y <= list_rect.y + list_rect.h {
            renderer.draw_glass_card(
                empty,
                11.0,
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
            renderer.draw_text(
                "No active microphones detected",
                &renderer.font_small,
                empty,
                tokens.text_muted,
                TextAlign::Center,
            )?;
        }
    } else {
        for (idx, dev) in state.live.audio.inputs.iter().enumerate() {
            let row = RectF::new(list_rect.x, cur_y, row_w, row_h);
            cur_y += row_h + row_gap;
            if row.y + row.h < list_rect.y - 2.0 || row.y > list_rect.y + list_rect.h + 2.0 {
                continue;
            }
            draw_audio_device_row(
                renderer,
                &mut state.hit_regions,
                state.hover_action,
                tokens,
                row,
                list_rect,
                &dev.name,
                dev.is_default,
                true,
                HitAction::SelectAudioInput(idx),
                interactive,
            )?;
        }
    }

    draw_scrollbar(renderer, tokens, list_rect, total_h, scroll)?;
    renderer.pop_clip();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_audio_device_row(
    renderer: &GlassRenderer,
    hit_regions: &mut Vec<HitRegion>,
    hover_action: Option<HitAction>,
    tokens: &ThemeTokens,
    row: RectF,
    clip: RectF,
    name: &str,
    is_default: bool,
    is_mic: bool,
    action: HitAction,
    interactive: bool,
) -> Result<()> {
    let hovered = interactive && hover_action == Some(action);
    push_clipped_hit(hit_regions, interactive, row, clip, action);

    let (ft, fb, rt, rb) = if is_default {
        (
            tokens.accent_soft_top,
            tokens.accent_soft_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )
    } else if hovered {
        (
            tokens.card_hover_top,
            tokens.card_hover_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )
    } else {
        (
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )
    };
    renderer.draw_glass_card(row, 11.0, ft, fb, rt, rb)?;

    let icon_color = if is_default {
        tokens.accent
    } else {
        tokens.text_secondary
    };
    if is_mic {
        icons::draw_mic(renderer, row.x + 22.0, row.y + row.h * 0.5, false, icon_color)?;
    } else {
        icons::draw_speaker(renderer, row.x + 22.0, row.y + row.h * 0.5, false, icon_color)?;
    }

    renderer.draw_text(
        name,
        &renderer.font_label,
        RectF::new(row.x + 42.0, row.y, row.w - 140.0, row.h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let right_label = if is_default {
        "Active"
    } else if hovered {
        "Select"
    } else {
        ""
    };
    if !right_label.is_empty() {
        renderer.draw_text(
            right_label,
            &renderer.font_small,
            RectF::new(row.x + row.w - 88.0, row.y, 74.0, row.h),
            if is_default {
                tokens.accent
            } else {
                tokens.text_secondary
            },
            TextAlign::RightCenter,
        )?;
    }
    Ok(())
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
        let toggle_hover = interactive && state.hover_action == Some(toggle_action);
        push_hit(state, interactive, toggle_rect, toggle_action);
        renderer.draw_glass_card(
            toggle_rect,
            10.0,
            if radio_on {
                tokens.accent_soft_top
            } else if toggle_hover {
                tokens.card_hover_top
            } else {
                tokens.card_top
            },
            if radio_on {
                tokens.accent_soft_bottom
            } else {
                tokens.card_bottom
            },
            if radio_on {
                tokens.accent_stroke
            } else {
                tokens.card_rim_top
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
        let extra_hover = interactive && state.hover_action == Some(extra_action);
        push_hit(state, interactive, extra_rect, extra_action);
        renderer.draw_glass_card(
            extra_rect,
            10.0,
            if extra_hover {
                tokens.card_hover_top
            } else {
                tokens.card_top
            },
            if extra_hover {
                tokens.card_hover_bottom
            } else {
                tokens.card_bottom
            },
            tokens.card_rim_top,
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
    let scan_hover = interactive && state.hover_action == Some(refresh_action);
    push_hit(state, interactive, scan_rect, refresh_action);
    renderer.draw_glass_card(
        scan_rect,
        10.0,
        if scan_hover {
            tokens.card_hover_top
        } else {
            tokens.card_top
        },
        if scan_hover {
            tokens.card_hover_bottom
        } else {
            tokens.card_bottom
        },
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        if state.live.picker_scanning {
            "..."
        } else {
            "Scan"
        },
        &renderer.font_small,
        scan_rect,
        tokens.text_primary,
        TextAlign::Center,
    )?;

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

fn format_mm_ss(secs: f64) -> String {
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
    let icon_hover = interactive && icon_action.is_some() && state.hover_action == icon_action;
    if let Some(ia) = icon_action {
        push_hit(state, interactive, icon_hit, ia);
        if icon_hover {
            renderer.draw_rounded_card(icon_hit, 8.0, tokens.nav_pill_hover, None)?;
        }
    }

    let icon_color = if icon_hover {
        tokens.text_primary
    } else if enabled {
        tokens.text_secondary
    } else {
        tokens.text_muted
    };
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
