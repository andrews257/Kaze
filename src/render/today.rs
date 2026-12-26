use crate::render::{focus, icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, LiveItemState, RectF};
use crate::sys::today::{format_last_updated, read_local_calendar};
use crate::theme::{rgba, ThemeTokens};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::core::Result;

/// Renders Section 6's Today tab. Transitions to the Focus Timer subpage are driven
/// natively by `PanelView::FocusTimer` inside `shell::draw_expanded_shell`.
pub fn draw_today_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    if state.today_activity_view {
        return draw_today_live_activity_view(renderer, state, tokens, content);
    }
    draw_today_main(renderer, state, tokens, content, true)
}

fn format_relative_age(secs: u64) -> String {
    if secs < 5 {
        "just now".to_string()
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else {
        format!("{}h ago", secs / 3600)
    }
}

fn draw_today_live_activity_view(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let header_h = 28.0;
    let back_rect = RectF::new(content.x, content.y, 76.0, header_h);
    let back_hover = state.mouse_pos.is_some_and(|(hx, hy)| back_rect.contains(hx, hy));
    renderer.draw_rounded_card(
        back_rect,
        10.0,
        if back_hover { rgba(255, 255, 255, 0.14) } else { tokens.surface_sunken },
        Some(tokens.surface_sunken_rim),
    )?;
    renderer.draw_text(
        "‹  Today",
        &renderer.font_micro,
        back_rect,
        if back_hover { tokens.text_primary } else { tokens.text_secondary },
        TextAlign::Center,
    )?;
    state.hit_regions.push(HitRegion {
        rect: back_rect,
        action: HitAction::ToggleTodayActivityView,
    });

    let active_count = state.live_activities.len();
    let recent_count = state.recent_live_events.len();
    let summary = match (active_count, recent_count) {
        (0, 0) => "Live  ·  All quiet".to_string(),
        (a, 0) => format!("Live  ·  {a} active"),
        (0, r) => format!("Live  ·  {r} recent"),
        (a, r) => format!("Live  ·  {a} active  ·  {r} recent"),
    };
    renderer.draw_text(
        &summary,
        &renderer.font_micro,
        RectF::new(content.x + 88.0, content.y, content.w - 92.0, header_h),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    let area = RectF::new(
        content.x,
        content.y + header_h + 10.0,
        content.w,
        (content.h - header_h - 10.0).max(120.0),
    );
    let mut y = area.y;
    let gap = 9.0;
    let now = Instant::now();

    if state.live_activities.is_empty() && state.recent_live_events.is_empty() {
        let card = RectF::new(area.x, y, area.w, area.h.min(248.0));
        renderer.draw_glass_card(
            card,
            14.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;

        // Centered parade of mini animated Fluid Kaze-Blobs
        let parade = [
            (crate::state::LiveSource::Antigravity, crate::state::LiveItemState::Working),
            (crate::state::LiveSource::Claude, crate::state::LiveItemState::Waiting),
            (crate::state::LiveSource::Codex, crate::state::LiveItemState::Working),
            (crate::state::LiveSource::Cursor, crate::state::LiveItemState::Done),
            (crate::state::LiveSource::Gemini, crate::state::LiveItemState::Info),
        ];
        let spacing = 46.0;
        let total_w = (parade.len() - 1) as f32 * spacing;
        let start_x = card.x + (card.w - total_w) * 0.5;
        let blob_y = card.y + 62.0;
        for (i, &(src, st)) in parade.iter().enumerate() {
            let bx = start_x + i as f32 * spacing;
            let mut glow_in = src.mascot_color(tokens.accent);
            glow_in.a = 0.20;
            let mut glow_out = glow_in;
            glow_out.a = 0.0;
            renderer.draw_radial_glow(bx, blob_y, 28.0, 22.0, glow_in, glow_out)?;
            icons::draw_agent_blob(
                renderer,
                bx,
                blob_y,
                12.0,
                src,
                st,
                state.live_anim_phase + i as f32 * 0.85,
                tokens.accent,
            )?;
        }

        renderer.draw_text(
            "No live agents or events right now",
            &renderer.font_title,
            RectF::new(card.x + 24.0, card.y + 102.0, card.w - 48.0, 24.0),
            tokens.text_primary,
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Active agents, downloads, and system events will show up here and as scrollable notch pages.",
            &renderer.font_small,
            RectF::new(card.x + 48.0, card.y + 128.0, card.w - 96.0, 32.0),
            tokens.text_secondary,
            TextAlign::Center,
        )?;

        let cmd_box = RectF::new(card.x + 36.0, card.y + 178.0, card.w - 72.0, 34.0);
        renderer.draw_sunken_field(cmd_box, 10.0, tokens)?;
        renderer.draw_text(
            "kaze.exe --activity --source claude --title \"Claude Code\" --detail \"Editing state.rs\"",
            &renderer.font_mono,
            RectF::new(cmd_box.x + 12.0, cmd_box.y, cmd_box.w - 24.0, cmd_box.h),
            tokens.accent_text,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    // Active Live Activities hero cards
    let activities = state.live_activities.clone();
    for (idx, act) in activities.iter().enumerate() {
        let has_progress = act.progress.is_some();
        let card_h = if has_progress { 78.0 } else { 68.0 };
        if y + card_h > area.y + area.h {
            break;
        }
        let card = RectF::new(area.x, y, area.w, card_h);
        renderer.draw_glass_card(
            card,
            13.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;

        let accent = act.source.mascot_color(tokens.accent);
        let semantic = match act.state {
            LiveItemState::Waiting => rgba(255, 184, 56, 0.96),
            LiveItemState::Done => rgba(68, 219, 138, 0.96),
            LiveItemState::Error => rgba(245, 92, 92, 0.96),
            LiveItemState::Working | LiveItemState::Info => accent,
        };

        // Subtle left-edge semantic stripe for urgent / completed states
        if matches!(act.state, LiveItemState::Waiting | LiveItemState::Error | LiveItemState::Done) {
            renderer.draw_rounded_card(
                RectF::new(card.x + 1.5, card.y + 14.0, 3.0, card.h - 28.0),
                1.5,
                semantic,
                None,
            )?;
        }

        // Ambient glow behind Fluid Kaze-Blob
        let mx = card.x + 34.0;
        let my = card.y + card.h * 0.5;
        let pulse = 0.5 + 0.5 * (state.live_anim_phase * 1.4).sin();
        let mut glow_in = semantic;
        glow_in.a = if act.state == LiveItemState::Waiting {
            0.22 + pulse * 0.14
        } else {
            0.18
        };
        let mut glow_out = semantic;
        glow_out.a = 0.0;
        renderer.draw_radial_glow(mx, my, 40.0, 30.0, glow_in, glow_out)?;

        icons::draw_agent_blob(
            renderer,
            mx,
            my,
            13.5,
            act.source,
            act.state,
            state.live_anim_phase,
            tokens.accent,
        )?;

        let secs = now.saturating_duration_since(act.started).as_secs();
        let elapsed = if secs < 60 {
            format!("{secs}s")
        } else if secs < 3600 {
            format!("{}m {:02}s", secs / 60, secs % 60)
        } else {
            format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
        };
        let state_label = match act.state {
            LiveItemState::Working => "Working",
            LiveItemState::Waiting => "Needs input",
            LiveItemState::Done => "Done",
            LiveItemState::Error => "Error",
            LiveItemState::Info => "Active",
        };

        // Right-side tactile action buttons
        let mut bx = card.x + card.w - 12.0;
        let by = card.y + (card.h - 26.0) * 0.5;

        let close_rect = RectF::new(bx - 24.0, by, 24.0, 26.0);
        let close_hover = state.mouse_pos.is_some_and(|(hx, hy)| close_rect.contains(hx, hy));
        if close_hover {
            renderer.draw_rounded_card(close_rect, 8.0, rgba(255, 255, 255, 0.12), None)?;
        }
        icons::draw_close_x(
            renderer,
            close_rect.x + close_rect.w * 0.5,
            close_rect.y + close_rect.h * 0.5,
            3.9,
            if close_hover { tokens.text_primary } else { tokens.text_muted },
        )?;
        state.hit_regions.push(HitRegion {
            rect: close_rect,
            action: HitAction::DismissLiveActivity(idx),
        });
        bx = close_rect.x - 6.0;

        if act.target_hwnd.is_some() || act.target_url.is_some() {
            let open_w = 56.0;
            let open_rect = RectF::new(bx - open_w, by, open_w, 26.0);
            let hovered = state.mouse_pos.is_some_and(|(hx, hy)| open_rect.contains(hx, hy));
            renderer.draw_rounded_card(
                open_rect,
                8.0,
                if hovered { rgba(255, 255, 255, 0.18) } else { rgba(255, 255, 255, 0.08) },
                Some(tokens.card_rim_top),
            )?;
            renderer.draw_text("Open", &renderer.font_micro, open_rect, tokens.text_primary, TextAlign::Center)?;
            state.hit_regions.push(HitRegion {
                rect: open_rect,
                action: HitAction::OpenLiveActivityTarget(idx),
            });
            bx = open_rect.x - 6.0;
        }

        for (ac_idx, ac) in act.actions.iter().enumerate().rev() {
            let bw = (ac.label.len() as f32 * 6.5 + 20.0).clamp(58.0, 102.0);
            let btn = RectF::new(bx - bw, by, bw, 26.0);
            let hovered = state.mouse_pos.is_some_and(|(hx, hy)| btn.contains(hx, hy));
            let (bg, rim, fg) = if ac.is_primary {
                (
                    if hovered { rgba(68, 219, 138, 0.92) } else { rgba(68, 219, 138, 0.22) },
                    rgba(68, 219, 138, 0.58),
                    if hovered { rgba(10, 14, 18, 0.98) } else { tokens.text_primary },
                )
            } else if ac.is_destructive {
                (
                    if hovered { rgba(245, 92, 92, 0.88) } else { rgba(245, 92, 92, 0.18) },
                    rgba(245, 92, 92, 0.48),
                    tokens.text_primary,
                )
            } else {
                (
                    if hovered { rgba(255, 255, 255, 0.16) } else { rgba(255, 255, 255, 0.08) },
                    tokens.card_rim_top,
                    tokens.text_primary,
                )
            };
            renderer.draw_rounded_card(btn, 8.0, bg, Some(rim))?;
            renderer.draw_text(&ac.label, &renderer.font_micro, btn, fg, TextAlign::Center)?;
            state.hit_regions.push(HitRegion {
                rect: btn,
                action: HitAction::TriggerLiveActivityAction(idx, ac_idx),
            });
            bx = btn.x - 6.0;
        }

        let tx = card.x + 62.0;
        let tw = (bx - tx - 10.0).max(80.0);
        let top_y = if has_progress { card.y + 12.0 } else { card.y + 14.0 };
        let title_str = if act.title.eq_ignore_ascii_case(act.source.label()) {
            act.title.clone()
        } else {
            format!("{}  ·  {}", act.title, act.source.label())
        };
        renderer.draw_text(
            &title_str,
            &renderer.font_small,
            RectF::new(tx, top_y, (tw - 58.0).max(40.0), 19.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        // Subtle elapsed pill
        let elapsed_pill = RectF::new(tx + tw - 52.0, top_y + 1.0, 52.0, 17.0);
        renderer.draw_rounded_card(elapsed_pill, 8.5, tokens.surface_sunken, None)?;
        renderer.draw_text(
            &elapsed,
            &renderer.font_mono,
            elapsed_pill,
            tokens.text_muted,
            TextAlign::Center,
        )?;

        let sub = act.detail.as_deref().unwrap_or(state_label);
        renderer.draw_text(
            sub,
            &renderer.font_micro,
            RectF::new(tx, top_y + 21.0, tw, 17.0),
            semantic,
            TextAlign::LeftCenter,
        )?;

        if let Some(p) = act.progress {
            let track = RectF::new(tx, card.y + card.h - 15.0, tw, 4.5);
            renderer.draw_rounded_card(track, 2.25, rgba(255, 255, 255, 0.11), None)?;
            let fw = (tw * p.clamp(0.0, 1.0)).max(4.5);
            renderer.draw_rounded_card(RectF::new(track.x, track.y, fw, track.h), 2.25, semantic, None)?;
        }

        y += card_h + gap;
    }

    // Recent Events timeline
    if !state.recent_live_events.is_empty() && y + 36.0 < area.y + area.h {
        y += 2.0;
        renderer.draw_text(
            "Recent",
            &renderer.font_micro,
            RectF::new(area.x + 4.0, y, 160.0, 20.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
        let clear_rect = RectF::new(area.x + area.w - 56.0, y, 52.0, 20.0);
        let clear_hover = state.mouse_pos.is_some_and(|(hx, hy)| clear_rect.contains(hx, hy));
        renderer.draw_text(
            "Clear",
            &renderer.font_micro,
            clear_rect,
            if clear_hover { tokens.text_primary } else { tokens.text_muted },
            TextAlign::RightCenter,
        )?;
        state.hit_regions.push(HitRegion {
            rect: clear_rect,
            action: HitAction::ClearRecentLiveEvents,
        });
        y += 24.0;

        for ev in state.recent_live_events.iter().take(6) {
            let row_h = 32.0;
            if y + row_h > area.y + area.h {
                break;
            }
            let row = RectF::new(area.x, y, area.w, row_h);
            renderer.draw_rounded_card(row, 9.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
            icons::draw_agent_blob(
                renderer,
                row.x + 19.0,
                row.y + row.h * 0.5,
                6.8,
                ev.source,
                ev.state,
                state.live_anim_phase,
                tokens.accent,
            )?;
            let age = format_relative_age(now.saturating_duration_since(ev.started).as_secs());
            let age_w = 56.0;
            let text_w = (row.w - 38.0 - age_w - 10.0).max(60.0);
            let text = match &ev.detail {
                Some(d) => format!("{}  —  {}", ev.title, d),
                None => ev.title.clone(),
            };
            renderer.draw_text(
                &text,
                &renderer.font_micro,
                RectF::new(row.x + 36.0, row.y, text_w, row.h),
                tokens.text_secondary,
                TextAlign::LeftCenter,
            )?;
            renderer.draw_text(
                &age,
                &renderer.font_micro,
                RectF::new(row.x + row.w - age_w - 10.0, row.y, age_w, row.h),
                tokens.text_muted,
                TextAlign::RightCenter,
            )?;
            y += row_h + 5.0;
        }
    }

    Ok(())
}

fn draw_today_main(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    interactive: bool,
) -> Result<()> {
    let _ = interactive;
    let col_gap = 10.0;
    let left_w = 340.0;
    let right_w = content.w - col_gap - left_w;
    let left_x = content.x;
    let right_x = content.x + left_w + col_gap;

    let cal = read_local_calendar();

    // 1. Top-Left: Date & Weather Glass Card
    let dw_h = 96.0;
    let dw_card = RectF::new(left_x, content.y, left_w, dw_h);
    renderer.draw_glass_card(
        dw_card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    // Clock & Date
    renderer.draw_text(
        &cal.time_str,
        &renderer.font_big,
        RectF::new(dw_card.x + 14.0, dw_card.y + 16.0, 96.0, 30.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        cal.am_pm,
        &renderer.font_small,
        RectF::new(dw_card.x + 84.0, dw_card.y + 24.0, 34.0, 18.0),
        tokens.accent,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &cal.date_str,
        &renderer.font_small,
        RectF::new(dw_card.x + 14.0, dw_card.y + 52.0, 146.0, 20.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Subtle vertical divider
    let div_x = dw_card.x + 166.0;
    unsafe {
        let b = renderer.solid_brush(tokens.card_rim_bottom)?;
        renderer.rt.DrawLine(
            D2D_POINT_2F {
                x: div_x,
                y: dw_card.y + 14.0,
            },
            D2D_POINT_2F {
                x: div_x,
                y: dw_card.y + dw_card.h - 14.0,
            },
            &b,
            1.0,
            None,
        );
    }

    // Weather side (Temp unit toggle + Refresh button + Open-Meteo attribution)
    let wx = div_x + 12.0;
    let ww = dw_card.x + dw_card.w - wx - 10.0;
    let weather = &state.live.today.weather;
    let unit_f = state.live.today.temp_unit_f;
    let weather_enabled = state.config.weather_enabled;
    let location_configured =
        state.config.weather_auto_location || !state.config.weather_city.trim().is_empty();

    if !weather_enabled || !location_configured {
        let cfg_rect = RectF::new(wx, dw_card.y + 8.0, ww, dw_card.h - 16.0);
        let cfg_hover = state.hover_t(HitAction::OpenWeatherSettings);
        state.hit_regions.push(HitRegion {
            rect: cfg_rect,
            action: HitAction::OpenWeatherSettings,
        });
        if cfg_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= cfg_hover;
            renderer.draw_rounded_card(cfg_rect, 9.0, bg, None)?;
        }

        icons::draw_weather(
            renderer,
            wx + 14.0,
            dw_card.y + 24.0,
            0,
            tokens.text_muted,
            tokens.accent,
        )?;
        renderer.draw_text(
            if !weather_enabled { "Off" } else { "--°" },
            &renderer.font_big,
            RectF::new(wx + 32.0, dw_card.y + 8.0, ww - 36.0, 30.0),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            if !weather_enabled {
                "Weather disabled"
            } else {
                "No location set"
            },
            &renderer.font_small,
            RectF::new(wx, dw_card.y + 42.0, ww, 17.0),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            if !weather_enabled {
                "Enable in Settings"
            } else {
                "Set city/Auto IP in Settings"
            },
            &renderer.font_micro,
            RectF::new(wx, dw_card.y + 62.0, ww, 16.0),
            tokens.accent,
            TextAlign::LeftCenter,
        )?;
    } else {
        let temp_hit = RectF::new(wx, dw_card.y + 8.0, ww - 28.0, 30.0);
        let temp_hover = state.hover_t(HitAction::ToggleTempUnit);
        state.hit_regions.push(HitRegion {
            rect: temp_hit,
            action: HitAction::ToggleTempUnit,
        });
        if temp_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= temp_hover;
            renderer.draw_rounded_card(temp_hit, 8.0, bg, None)?;
        }

        icons::draw_weather(
            renderer,
            wx + 14.0,
            dw_card.y + 23.0,
            weather.wmo_code,
            tokens.text_primary,
            tokens.accent,
        )?;

        let temp_str = match weather.temp_c {
            Some(c) => {
                if unit_f {
                    format!("{:.0}°F", c * 9.0 / 5.0 + 32.0)
                } else {
                    format!("{:.0}°C", c)
                }
            }
            None => {
                if weather.loading {
                    "...".to_string()
                } else {
                    "--°".to_string()
                }
            }
        };
        renderer.draw_text(
            &temp_str,
            &renderer.font_big,
            RectF::new(wx + 32.0, dw_card.y + 8.0, ww - 60.0, 30.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let ref_rect = RectF::new(dw_card.x + dw_card.w - 34.0, dw_card.y + 10.0, 24.0, 24.0);
        let ref_hover = state.hover_t(HitAction::RefreshWeather);
        state.hit_regions.push(HitRegion {
            rect: ref_rect,
            action: HitAction::RefreshWeather,
        });
        if ref_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= ref_hover;
            renderer.draw_rounded_card(ref_rect, 7.0, bg, None)?;
        }
        let ref_cx = ref_rect.x + ref_rect.w * 0.5;
        let ref_cy = ref_rect.y + ref_rect.h * 0.5;
        let ref_color = if weather.loading {
            tokens.accent
        } else {
            lerp_color(tokens.text_muted, tokens.accent, ref_hover)
        };
        if weather.loading {
            let rad = state.weather_spin_angle.to_radians();
            let (s, c) = rad.sin_cos();
            let mut prev = windows::Foundation::Numerics::Matrix3x2::default();
            unsafe {
                renderer.rt.GetTransform(&mut prev);
                let rot = windows::Foundation::Numerics::Matrix3x2 {
                    M11: c,
                    M12: s,
                    M21: -s,
                    M22: c,
                    M31: ref_cx - ref_cx * c + ref_cy * s,
                    M32: ref_cy - ref_cx * s - ref_cy * c,
                };
                let combined = rot * prev;
                renderer.rt.SetTransform(&combined);
            }
            let draw_res = icons::draw_restart(renderer, ref_cx, ref_cy, ref_color);
            unsafe {
                renderer.rt.SetTransform(&prev);
            }
            draw_res?;
        } else {
            icons::draw_restart(renderer, ref_cx, ref_cy, ref_color)?;
        }

        let cond_line = if weather.loading && weather.temp_c.is_none() {
            "Fetching weather...".to_string()
        } else if let Some(ref err) = weather.error {
            if weather.temp_c.is_some() {
                format!("{} · {}", weather.condition, weather.city)
            } else {
                err.clone()
            }
        } else if !weather.condition.is_empty() {
            if weather.city.is_empty() {
                weather.condition.clone()
            } else {
                format!("{} · {}", weather.condition, weather.city)
            }
        } else {
            "Click refresh".to_string()
        };
        renderer.draw_text(
            &cond_line,
            &renderer.font_small,
            RectF::new(wx, dw_card.y + 40.0, ww, 17.0),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;

        let extra_line = match (weather.feels_like_c, weather.wind_kmh) {
            (Some(f), Some(w)) => {
                let feels = if unit_f {
                    format!("{:.0}°F", f * 9.0 / 5.0 + 32.0)
                } else {
                    format!("{:.0}°C", f)
                };
                format!("Feels {} · Wind {:.0} km/h", feels, w)
            }
            _ => "Tap °C/°F to switch".to_string(),
        };
        renderer.draw_text(
            &extra_line,
            &renderer.font_small,
            RectF::new(wx, dw_card.y + 58.0, ww, 16.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;

        let info_rect = RectF::new(dw_card.x + dw_card.w - 26.0, dw_card.y + 72.0, 16.0, 16.0);
        let info_hover = state.hover_t(HitAction::ToggleWeatherInfo);
        let info_open = state.weather_info_open;
        state.hit_regions.push(HitRegion {
            rect: info_rect,
            action: HitAction::ToggleWeatherInfo,
        });
        let badge_bg = if info_open {
            tokens.accent_soft_top
        } else {
            lerp_color(tokens.surface_sunken, tokens.nav_pill_hover, info_hover)
        };
        let badge_rim = if info_open {
            tokens.accent_stroke
        } else {
            lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, info_hover)
        };
        renderer.draw_rounded_card(info_rect, 8.0, badge_bg, Some(badge_rim))?;
        renderer.draw_text(
            "i",
            &renderer.font_micro,
            info_rect,
            if info_open {
                tokens.accent_text
            } else {
                lerp_color(tokens.text_muted, tokens.text_primary, info_hover)
            },
            TextAlign::Center,
        )?;
        if info_open {
            let pop_w = (info_rect.x - wx - 6.0).max(80.0);
            let pop_rect = RectF::new(wx, dw_card.y + 71.0, pop_w, 18.0);
            renderer.draw_rounded_card(
                pop_rect,
                6.0,
                tokens.surface_sunken,
                Some(tokens.surface_sunken_rim),
            )?;
            renderer.draw_text(
                "Weather by Open-Meteo.com",
                &renderer.font_micro,
                RectF::new(pop_rect.x + 6.0, pop_rect.y, pop_rect.w - 12.0, pop_rect.h),
                tokens.text_secondary,
                TextAlign::LeftCenter,
            )?;
        } else {
            let updated_label = if weather.loading {
                "Syncing...".to_string()
            } else {
                let rel = format_last_updated(state.live.today.last_fetched_unix);
                if rel.is_empty() {
                    String::new()
                } else {
                    format!("Updated {}", rel)
                }
            };
            if !updated_label.is_empty() {
                renderer.draw_text(
                    &updated_label,
                    &renderer.font_micro,
                    RectF::new(wx, dw_card.y + 74.0, (info_rect.x - wx - 4.0).max(60.0), 14.0),
                    if weather.loading {
                        tokens.accent
                    } else {
                        tokens.text_muted
                    },
                    TextAlign::LeftCenter,
                )?;
            }
        }
    }

    // 2. Middle-Left: Weekly Calendar Card
    let cal_y = dw_card.y + dw_h + 10.0;
    let cal_h = 88.0;
    let cal_card = RectF::new(left_x, cal_y, left_w, cal_h);
    renderer.draw_glass_card(
        cal_card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    renderer.draw_text(
        &cal.month_year,
        &renderer.font_label,
        RectF::new(cal_card.x + 14.0, cal_card.y + 7.0, 180.0, 18.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        "This Week",
        &renderer.font_small,
        RectF::new(cal_card.x + cal_card.w - 94.0, cal_card.y + 7.0, 80.0, 18.0),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    let day_gap = 6.0;
    let day_w = (cal_card.w - 24.0 - day_gap * 6.0) / 7.0;
    let day_y = cal_card.y + 30.0;
    let day_h = 48.0;

    for (i, d) in cal.week_days.iter().enumerate() {
        let pill = RectF::new(
            cal_card.x + 12.0 + i as f32 * (day_w + day_gap),
            day_y,
            day_w,
            day_h,
        );
        if d.is_today {
            renderer.draw_glass_card(
                pill,
                10.0,
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )?;
        } else {
            renderer.draw_rounded_card(pill, 10.0, rgba(255, 255, 255, 0.03), None)?;
        }
        renderer.draw_text(
            d.dow_short,
            &renderer.font_small,
            RectF::new(pill.x, pill.y + 5.0, pill.w, 14.0),
            if d.is_today {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::Center,
        )?;
        renderer.draw_text(
            &format!("{}", d.day_num),
            &renderer.font_label,
            RectF::new(pill.x, pill.y + 21.0, pill.w, 20.0),
            if d.is_today {
                tokens.text_primary
            } else {
                tokens.text_secondary
            },
            TextAlign::Center,
        )?;
    }

    // 3. Bottom-Left: Focus Timer Card
    let foc_y = cal_y + cal_h + 10.0;
    let foc_h = (content.y + content.h - foc_y).max(88.0);
    let foc_card = RectF::new(left_x, foc_y, left_w, foc_h);
    let on_break = state.focus_is_on_break();
    let active_session = state.focus_has_started || state.focus_running;
    let finished_recent = state
        .focus_finished_flash
        .map(|t| t.elapsed().as_secs_f32() < 4.0)
        .unwrap_or(false)
        && !active_session;
    let glass = (1.0 - tokens.oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let accent_live = if on_break {
        // Softer, less glaring amber for break mode in both appearances.
        rgba(235, 178, 56, 1.0)
    } else if finished_recent {
        rgba(52, 211, 153, 1.0)
    } else {
        tokens.accent
    };

    // Golden/emerald break border ONLY in Liquid Glass mode — never in OLED Black.
    let card_rim_top = if (finished_recent || on_break) && glass > 0.01 {
        let mut r = accent_live;
        r.a = (if on_break { 0.42 } else { 0.48 }) * glass;
        lerp_color(tokens.card_rim_top, r, glass)
    } else {
        tokens.card_rim_top
    };
    renderer.draw_glass_card(
        foc_card,
        13.0,
        if finished_recent && glass > 0.01 {
            lerp_color(tokens.card_top, tokens.accent_soft_top, glass * 0.65)
        } else {
            tokens.card_top
        },
        if finished_recent && glass > 0.01 {
            lerp_color(tokens.card_bottom, tokens.accent_soft_bottom, glass * 0.65)
        } else {
            tokens.card_bottom
        },
        card_rim_top,
        tokens.card_rim_bottom,
    )?;

    // Smooth animated glow from the left — rounded-clipped in Glass and naturally contained in OLED
    // so it never hits a hard invisible rectangle edge.
    let glow_t = state.focus_glow_anim.clamp(0.0, 1.0);
    if glow_t > 0.005 {
        let base_a = if finished_recent {
            0.16 * glass + 0.10 * (1.0 - glass)
        } else if on_break {
            0.095 * glass + 0.065 * (1.0 - glass)
        } else {
            0.12 * glass + 0.08 * (1.0 - glass)
        };
        let mut inner = accent_live;
        inner.a = base_a * glow_t;
        let mut outer = accent_live;
        outer.a = 0.0;
        if glass > 0.02 {
            renderer.draw_rounded_radial_glow(
                foc_card,
                13.0,
                foc_card.x + 62.0,
                foc_card.y + foc_card.h * 0.52,
                118.0,
                56.0,
                inner,
                outer,
            )?;
        } else {
            // In OLED Black there is no border, so keep the radial glow fully inside the card bounds.
            let rx = (foc_card.w * 0.42).min(96.0);
            let ry = (foc_card.h * 0.46).min(42.0);
            renderer.draw_radial_glow(
                foc_card.x + rx * 0.92,
                foc_card.y + foc_card.h * 0.52,
                rx,
                ry,
                inner,
                outer,
            )?;
        }
    }

    // Header: Title with smooth crossfade/slide transition + clickable `>` expand button
    let foc_title = if finished_recent {
        "Session Complete!"
    } else if on_break {
        "On Break"
    } else if state.focus_running {
        "Focus Running"
    } else {
        "Focus Timer"
    };
    state.set_focus_today_title(foc_title);
    let title_t = state.spring_focus_today_title.value.clamp(0.0, 1.0);
    let title_col = if finished_recent || state.focus_running || on_break {
        accent_live
    } else {
        let open_h = if interactive {
            state.hover_t(HitAction::OpenFocusSubView)
        } else {
            0.0
        };
        lerp_color(tokens.text_primary, tokens.accent, open_h * 0.45)
    };
    let open_rect = RectF::new(foc_card.x + 8.0, foc_card.y + 6.0, 128.0, 22.0);
    let open_hover = if interactive {
        state.hover_t(HitAction::OpenFocusSubView)
    } else {
        0.0
    };
    if interactive {
        state.hit_regions.push(HitRegion {
            rect: open_rect,
            action: HitAction::OpenFocusSubView,
        });
    }
    let title_rect = RectF::new(foc_card.x + 14.0, foc_card.y + 8.0, 118.0, 20.0);
    if let Some(prev) = state.focus_today_title_prev.clone() {
        let mut p_col = title_col;
        p_col.a *= (1.0 - title_t).clamp(0.0, 1.0);
        renderer.draw_text(
            &prev,
            &renderer.font_label,
            RectF::new(title_rect.x, title_rect.y - title_t * 5.0, title_rect.w, title_rect.h),
            p_col,
            TextAlign::LeftCenter,
        )?;
    }
    let mut c_col = title_col;
    c_col.a *= title_t;
    renderer.draw_text(
        &state.focus_today_title_cur,
        &renderer.font_label,
        RectF::new(
            title_rect.x,
            title_rect.y + (1.0 - title_t) * 5.0,
            title_rect.w,
            title_rect.h,
        ),
        c_col,
        TextAlign::LeftCenter,
    )?;

    // Dedicated crisp `>` button on top-right of card header
    let expand_btn = RectF::new(foc_card.x + foc_card.w - 30.0, foc_card.y + 7.0, 20.0, 22.0);
    if interactive {
        state.hit_regions.push(HitRegion {
            rect: expand_btn,
            action: HitAction::OpenFocusSubView,
        });
    }
    renderer.draw_interactive_card(state, expand_btn, 7.0, false, HitAction::OpenFocusSubView, tokens)?;
    icons::draw_chevron_h(
        renderer,
        expand_btn.x + expand_btn.w * 0.5 + open_hover * 1.2,
        expand_btn.y + expand_btn.h * 0.5,
        true,
        3.4,
        lerp_color(tokens.text_secondary, tokens.accent, open_hover),
    )?;

    // Preset dock: 5m, 15m, 25m, 45m with stretchy sliding selection pill
    let presets = [(300u32, "5m"), (900, "15m"), (1500, "25m"), (2700, "45m")];
    let chip_w = 34.0;
    let chip_gap = 2.0;
    let dock_pad = 2.0;
    let dock_w = presets.len() as f32 * chip_w + (presets.len() - 1) as f32 * chip_gap + dock_pad * 2.0;
    let dock_rect = RectF::new(expand_btn.x - 6.0 - dock_w, foc_card.y + 7.0, dock_w, 22.0);
    renderer.draw_sunken_field(dock_rect, 8.0, tokens)?;

    let stride = chip_w + chip_gap;
    let pill_a = state.focus_today_preset_alpha.clamp(0.0, 1.0);
    if pill_a > 0.01 {
        let p_start = state.focus_today_preset_pill.start.value;
        let p_end = state.focus_today_preset_pill.end.value;
        let pill_rect = RectF::new(
            dock_rect.x + dock_pad + p_start * stride,
            dock_rect.y + dock_pad,
            ((p_end - p_start) * stride - chip_gap).max(chip_w * 0.4),
            dock_rect.h - dock_pad * 2.0,
        );
        let pill_tokens = tokens.with_alpha(pill_a);
        renderer.draw_selection_pill(pill_rect, &pill_tokens)?;
    }

    let mut cx = dock_rect.x + dock_pad;
    for (secs, label) in presets {
        let chip = RectF::new(cx, dock_rect.y + dock_pad, chip_w, dock_rect.h - dock_pad * 2.0);
        cx += stride;
        let action = HitAction::SetFocusPreset(secs);
        let active = state.focus_duration_secs == secs;
        let hover = if interactive { state.hover_t(action) } else { 0.0 };
        state.hit_regions.push(HitRegion { rect: chip, action });
        if !active && hover > 0.01 {
            let mut hc = tokens.nav_pill_hover;
            hc.a *= hover;
            renderer.draw_rounded_card(chip, 6.0, hc, None)?;
        }
        renderer.draw_text(
            label,
            &renderer.font_small,
            chip,
            if active {
                tokens.text_primary
            } else {
                lerp_color(tokens.text_muted, tokens.text_secondary, hover)
            },
            TextAlign::Center,
        )?;
    }

    let rem_secs = state.focus_animated_display_secs().ceil().max(0.0) as u32;
    let hh = rem_secs / 3600;
    let mm = (rem_secs % 3600) / 60;
    let ss = rem_secs % 60;
    let clock_label = if hh > 0 {
        format!("{hh}:{mm:02}:{ss:02}")
    } else {
        format!("{mm:02}:{ss:02}")
    };
    renderer.draw_text(
        &clock_label,
        &renderer.font_big,
        RectF::new(foc_card.x + 14.0, foc_card.y + 34.0, 150.0, 30.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let start_rect = RectF::new(foc_card.x + foc_card.w - 144.0, foc_card.y + 36.0, 74.0, 28.0);
    let reset_rect = RectF::new(foc_card.x + foc_card.w - 64.0, foc_card.y + 36.0, 52.0, 28.0);

    let start_hover = state.hover_t(HitAction::ToggleFocusTimer);
    let start_press = state.press_t(HitAction::ToggleFocusTimer);
    let sp = start_press * 1.1;
    let start_draw = RectF::new(
        start_rect.x + sp,
        start_rect.y + sp,
        start_rect.w - sp * 2.0,
        start_rect.h - sp * 2.0,
    );
    state.hit_regions.push(HitRegion {
        rect: start_rect,
        action: HitAction::ToggleFocusTimer,
    });
    let glow_scale = (0.35 + 0.65 * glass) * (0.55 + 0.45 * glow_t);
    let mut g_in = tokens.accent;
    g_in.a = (0.14 + start_hover * 0.24) * glow_scale;
    let mut g_out = tokens.accent;
    g_out.a = 0.0;
    renderer.draw_radial_glow(
        start_rect.x + start_rect.w * 0.5,
        start_rect.y + start_rect.h * 0.5,
        start_rect.w * 0.58 + start_hover * 6.0,
        start_rect.h * 0.68 + start_hover * 4.0,
        g_in,
        g_out,
    )?;
    renderer.draw_accent_glass_disc(
        start_draw,
        9.0,
        tokens.accent,
        tokens.accent,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
        tokens.accent,
        1.0,
        start_hover,
        tokens.oled_t,
    )?;
    let btn_label = if state.focus_running {
        "Pause"
    } else if rem_secs < state.focus_duration_secs && rem_secs > 0 {
        "Resume"
    } else {
        "Start"
    };
    state.set_focus_btn_label(btn_label);
    let btn_t = state.spring_focus_btn.value.clamp(0.0, 1.0);
    if let Some(prev) = state.focus_btn_prev.clone() {
        let mut p_col = tokens.accent_text_on;
        p_col.a *= (1.0 - btn_t).clamp(0.0, 1.0);
        renderer.draw_text(
            &prev,
            &renderer.font_small,
            RectF::new(start_draw.x, start_draw.y - btn_t * 4.0, start_draw.w, start_draw.h),
            p_col,
            TextAlign::Center,
        )?;
    }
    let mut b_col = tokens.accent_text_on;
    b_col.a *= btn_t;
    renderer.draw_text(
        &state.focus_btn_cur,
        &renderer.font_small,
        RectF::new(
            start_draw.x,
            start_draw.y + (1.0 - btn_t) * 4.0,
            start_draw.w,
            start_draw.h,
        ),
        b_col,
        TextAlign::Center,
    )?;

    state.hit_regions.push(HitRegion {
        rect: reset_rect,
        action: HitAction::ResetFocusTimer,
    });
    renderer.draw_interactive_card(
        state,
        reset_rect,
        9.0,
        false,
        HitAction::ResetFocusTimer,
        tokens,
    )?;
    renderer.draw_text(
        "Reset",
        &renderer.font_small,
        reset_rect,
        tokens.text_secondary,
        TextAlign::Center,
    )?;

    // Timer progress bar (segmented with pulsing break dots when breaks are configured)
    let bar_track = RectF::new(foc_card.x + 14.0, foc_card.y + foc_card.h - 16.0, foc_card.w - 28.0, 10.0);
    focus::draw_segmented_focus_bar(renderer, state, tokens, bar_track, false)?;

    // 4. Right Column: Quick To-Dos Card (slightly shorter to make room for thin Live card below)
    let live_h = 58.0;
    let live_gap = 10.0;
    let todo_h = (content.h - live_h - live_gap).max(140.0);
    let todo_card = RectF::new(right_x, content.y, right_w, todo_h);
    renderer.draw_glass_card(
        todo_card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let todos = &state.live.today.todos;
    let remaining_count = todos.iter().filter(|t| !t.done).count();
    let has_done = todos.iter().any(|t| t.done);

    renderer.draw_text(
        &format!("Quick To-Dos  ·  {} left", remaining_count),
        &renderer.font_label,
        RectF::new(todo_card.x + 14.0, todo_card.y + 10.0, todo_card.w - 110.0, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    if has_done {
        let clr_rect = RectF::new(todo_card.x + todo_card.w - 86.0, todo_card.y + 9.0, 74.0, 22.0);
        let clr_hover = state.hover_t(HitAction::ClearDoneTodos);
        state.hit_regions.push(HitRegion {
            rect: clr_rect,
            action: HitAction::ClearDoneTodos,
        });
        renderer.draw_rounded_card(
            clr_rect,
            7.0,
            lerp_color(tokens.nav_pill_hover, rgba(242, 95, 92, 0.22), clr_hover),
            None,
        )?;
        renderer.draw_text(
            "Clear Done",
            &renderer.font_small,
            clr_rect,
            lerp_color(tokens.text_secondary, tokens.danger, clr_hover),
            TextAlign::Center,
        )?;
    }

    // Add To-Do Input Bar
    let input_rect = RectF::new(todo_card.x + 12.0, todo_card.y + 38.0, todo_card.w - 24.0, 32.0);
    let input_hover = state.hover_t(HitAction::FocusTodoInput);
    state.hit_regions.push(HitRegion {
        rect: input_rect,
        action: HitAction::FocusTodoInput,
    });
    if state.todo_input_active {
        renderer.draw_glass_card(
            input_rect,
            9.0,
            tokens.nav_pill_active_top,
            tokens.nav_pill_active_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    } else if input_hover > 0.01 {
        renderer.draw_rounded_card(
            input_rect,
            9.0,
            lerp_color(tokens.surface_sunken, tokens.card_hover_top, input_hover * 0.45),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, input_hover)),
        )?;
    } else {
        renderer.draw_sunken_field(input_rect, 9.0, tokens)?;
    }

    let placeholder = if state.todo_input_active {
        "Type a task and press Enter..."
    } else {
        "+ Add a quick task..."
    };
    let todo_len = state.todo_buffer.chars().count();
    let (cursor, sel) = if state.todo_input_active && state.text_edit_field == 6 {
        (state.text_edit.cursor.min(todo_len), state.text_edit.selection())
    } else {
        (todo_len, None)
    };
    renderer.draw_text_input_edited(
        &state.todo_buffer,
        placeholder,
        state.todo_input_active,
        state.caret_visible(),
        cursor,
        sel,
        RectF::new(input_rect.x + 12.0, input_rect.y, input_rect.w - 24.0, input_rect.h),
        tokens,
    )?;

    // Scrollable To-Do List
    let list_y = input_rect.y + input_rect.h + 10.0;
    let list_rect = RectF::new(
        todo_card.x + 12.0,
        list_y,
        todo_card.w - 24.0,
        (todo_card.y + todo_card.h - 10.0 - list_y).max(60.0),
    );

    if todos.is_empty() {
        state.todo_max_scroll = 0.0;
        state.todo_scroll_target = 0.0;
        state.todo_scroll_anim = 0.0;
        renderer.draw_text(
            "No tasks yet — add one above",
            &renderer.font_small,
            list_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return draw_today_live_card(renderer, state, tokens, RectF::new(right_x, content.y + todo_h + live_gap, right_w, live_h));
    }

    let row_h = 34.0;
    let gap = 6.0;
    let total = todos.len();
    let total_h = total as f32 * row_h + (total.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - list_rect.h).max(0.0);
    state.todo_max_scroll = max_scroll;
    state.todo_scroll_target = state.todo_scroll_target.clamp(0.0, max_scroll);
    state.todo_scroll_anim = state.todo_scroll_anim.clamp(0.0, max_scroll);

    let scroll = state.todo_scroll_anim;
    let row_w = list_rect.w - if max_scroll > 0.5 { 8.0 } else { 0.0 };

    let items_snapshot: Vec<(u64, String, bool)> =
        todos.iter().map(|t| (t.id, t.text.clone(), t.done)).collect();

    renderer.scroll_fade_v(list_rect, scroll, max_scroll, || {

    for (idx, (id, text, done)) in items_snapshot.iter().enumerate() {
        let ry = list_y + idx as f32 * (row_h + gap) - scroll;
        if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
            continue;
        }

        let row = RectF::new(list_rect.x, ry, row_w, row_h);
        let del_rect = RectF::new(row.x + row.w - 28.0, row.y + 5.0, 24.0, 24.0);
        let tog_rect = RectF::new(row.x, row.y, row.w - 30.0, row.h);

        if let Some(vis) = tog_rect.intersect(list_rect) {
            state.hit_regions.push(HitRegion {
                rect: vis,
                action: HitAction::ToggleTodo(*id),
            });
        }
        if let Some(vis) = del_rect.intersect(list_rect) {
            state.hit_regions.push(HitRegion {
                rect: vis,
                action: HitAction::DeleteTodo(*id),
            });
        }

        let row_hover = state.hover_t(HitAction::ToggleTodo(*id));
        renderer.draw_rounded_card(
            row,
            9.0,
            lerp_color(rgba(255, 255, 255, 0.03), rgba(255, 255, 255, 0.065), row_hover),
            Some(tokens.card_rim_bottom),
        )?;

        // Checkbox
        let cb = RectF::new(row.x + 10.0, row.y + 9.0, 16.0, 16.0);
        if *done {
            renderer.draw_accent_glass_disc(
                cb,
                5.0,
                tokens.accent,
                tokens.accent,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
                tokens.accent,
                1.0,
                row_hover * 0.5,
                tokens.oled_t,
            )?;
            unsafe {
                let b = renderer.solid_brush(tokens.accent_text_on)?;
                renderer.rt.DrawLine(
                    D2D_POINT_2F {
                        x: cb.x + 4.0,
                        y: cb.y + 8.5,
                    },
                    D2D_POINT_2F {
                        x: cb.x + 7.0,
                        y: cb.y + 11.5,
                    },
                    &b,
                    1.6,
                    None,
                );
                renderer.rt.DrawLine(
                    D2D_POINT_2F {
                        x: cb.x + 7.0,
                        y: cb.y + 11.5,
                    },
                    D2D_POINT_2F {
                        x: cb.x + 12.0,
                        y: cb.y + 5.0,
                    },
                    &b,
                    1.6,
                    None,
                );
            }
        } else {
            renderer.draw_rounded_card(cb, 5.0, rgba(0, 0, 0, 0.2), Some(tokens.card_rim_top))?;
        }

        renderer.draw_text(
            text,
            &renderer.font_small,
            RectF::new(row.x + 34.0, row.y, row.w - 66.0, row.h),
            if *done {
                tokens.text_muted
            } else {
                tokens.text_primary
            },
            TextAlign::LeftCenter,
        )?;

        let del_hover = state.hover_t(HitAction::DeleteTodo(*id));
        if del_hover > 0.01 {
            let mut bg = rgba(242, 95, 92, 0.20);
            bg.a *= del_hover;
            renderer.draw_rounded_card(del_rect, 6.0, bg, None)?;
        }
        icons::draw_close_x(
            renderer,
            del_rect.x + del_rect.w * 0.5,
            del_rect.y + del_rect.h * 0.5,
            3.4,
            lerp_color(tokens.text_muted, tokens.danger, del_hover),
        )?;
    }

    if max_scroll > 0.5 {
        let track_x = list_rect.x + list_rect.w - 3.5;
        let thumb_h = ((list_rect.h / total_h) * list_rect.h).clamp(20.0, list_rect.h * 0.8);
        let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_y = list_rect.y + ratio * (list_rect.h - thumb_h);
        renderer.draw_rounded_card(
            RectF::new(track_x, thumb_y, 3.0, thumb_h),
            1.5,
            tokens.text_muted,
            None,
        )?;
    }

        Ok(())
    })?;

    draw_today_live_card(renderer, state, tokens, RectF::new(right_x, content.y + todo_h + live_gap, right_w, live_h))
}

fn draw_today_live_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    live_card: RectF,
) -> Result<()> {
    let live_hover = state.hover_t(HitAction::ToggleTodayActivityView);
    renderer.draw_glass_card(
        live_card,
        13.0,
        lerp_color(tokens.card_top, tokens.card_hover_top, live_hover),
        lerp_color(tokens.card_bottom, tokens.card_hover_bottom, live_hover),
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    // Pick highest-priority active activity (Waiting > Error > Working > Done > Info)
    let featured = state.live_activities.iter().max_by_key(|a| match a.state {
        LiveItemState::Waiting => 5,
        LiveItemState::Error => 4,
        LiveItemState::Working => 3,
        LiveItemState::Done => 2,
        LiveItemState::Info => 1,
    });

    let active_count = state.live_activities.len();
    let subtitle = if let Some(act) = featured {
        if act.state == LiveItemState::Waiting {
            format!("{} needs input", act.title)
        } else if active_count > 1 {
            format!("{} active  ·  {}", active_count, act.title)
        } else {
            act.detail
                .clone()
                .unwrap_or_else(|| format!("{} is active", act.title))
        }
    } else if !state.recent_live_events.is_empty() {
        format!("All quiet  ·  {} recent", state.recent_live_events.len())
    } else {
        "All quiet".to_string()
    };

    let sub_color = match featured.map(|a| a.state) {
        Some(LiveItemState::Waiting) => rgba(255, 184, 56, 0.96),
        Some(LiveItemState::Error) => rgba(245, 92, 92, 0.96),
        Some(LiveItemState::Done) => rgba(68, 219, 138, 0.96),
        Some(_) => tokens.accent_text,
        None => tokens.text_muted,
    };

    let blob_cx = live_card.x + live_card.w - 38.0;
    let blob_cy = live_card.y + live_card.h * 0.54;
    let text_w = (blob_cx - 28.0 - (live_card.x + 14.0)).max(80.0);

    renderer.draw_text(
        "Live",
        &renderer.font_small,
        RectF::new(live_card.x + 14.0, live_card.y + 11.0, text_w, 18.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &subtitle,
        &renderer.font_micro,
        RectF::new(live_card.x + 14.0, live_card.y + 30.0, text_w, 17.0),
        sub_color,
        TextAlign::LeftCenter,
    )?;

    if let Some(act) = featured {
        let mut glow_in = act.source.mascot_color(tokens.accent);
        glow_in.a = 0.24;
        let mut glow_out = glow_in;
        glow_out.a = 0.0;
        renderer.draw_radial_glow(blob_cx, blob_cy, 34.0, 24.0, glow_in, glow_out)?;
        icons::draw_agent_blob(
            renderer,
            blob_cx,
            blob_cy,
            12.0,
            act.source,
            act.state,
            state.live_anim_phase,
            tokens.accent,
        )?;
    } else {
        let mut glow_in = tokens.accent;
        glow_in.a = 0.14;
        let mut glow_out = glow_in;
        glow_out.a = 0.0;
        renderer.draw_radial_glow(blob_cx, blob_cy, 30.0, 22.0, glow_in, glow_out)?;
        icons::draw_sleeping_blob(
            renderer,
            blob_cx,
            blob_cy,
            11.5,
            state.live_anim_phase,
            tokens.accent,
        )?;
    }

    state.hit_regions.push(HitRegion {
        rect: live_card,
        action: HitAction::ToggleTodayActivityView,
    });
    Ok(())
}
