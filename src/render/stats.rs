use crate::render::{lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::sys::stats::{SpeedTestPhase, StatsSort};
use crate::theme::{rgba, ThemeTokens};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::core::Result;

/// Renders Section 4's Stats tab: Live CPU, GPU, RAM gauges, Top Apps, and On-Demand Speed Test.
pub fn draw_stats_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let gap = 10.0;

    // 1. Top Row: 3 Live Ring Gauge Cards (CPU, GPU, RAM)
    let gauge_h = 92.0;
    let gauge_w = (content.w - gap * 2.0) / 3.0;

    let cpu_pct = state.cpu_anim.clamp(0.0, 100.0);
    let cores = state.live.stats.logical_cores.max(1);
    let cpu_sub = if state.live.stats.cpu_name.is_empty() {
        format!("{} logical cores", cores)
    } else {
        state.live.stats.cpu_name.clone()
    };
    let cpu_foot = match state.live.stats.cpu_temp_c {
        Some(t) if state.live.stats.cpu_pct > 85.0 => format!("{:.0}°C · High load", t),
        Some(t) => format!("{:.0}°C · {} threads", t, cores),
        None if state.live.stats.cpu_pct > 85.0 => "High load".to_string(),
        None => format!("{} threads", cores),
    };
    draw_gauge_card(
        renderer,
        tokens,
        RectF::new(content.x, content.y, gauge_w, gauge_h),
        "CPU",
        &cpu_sub,
        &cpu_foot,
        Some(cpu_pct),
    )?;

    let gpu_sub = if state.live.stats.gpu_name.is_empty() {
        if state.live.stats.gpu_pct.is_some() {
            "Hardware engine"
        } else {
            "Unavailable"
        }
    } else {
        state.live.stats.gpu_name.as_str()
    };
    let (gpu_val, gpu_foot) = match state.live.stats.gpu_pct {
        Some(g) => {
            let foot = match state.live.stats.gpu_temp_c {
                Some(t) if g > 80.0 => format!("{:.0}°C · Heavy load", t),
                Some(t) => format!("{:.0}°C · Active", t),
                None if g > 80.0 => "Heavy 3D/Compute".to_string(),
                None => "Active".to_string(),
            };
            (Some(state.gpu_anim.clamp(0.0, 100.0)), foot)
        }
        None => {
            let foot = match state.live.stats.gpu_temp_c {
                Some(t) => format!("{:.0}°C · No PDH data", t),
                None => "No PDH data".to_string(),
            };
            (None, foot)
        }
    };
    draw_gauge_card(
        renderer,
        tokens,
        RectF::new(content.x + gauge_w + gap, content.y, gauge_w, gauge_h),
        "GPU",
        gpu_sub,
        &gpu_foot,
        gpu_val,
    )?;

    let ram_pct = state.ram_anim.clamp(0.0, 100.0);
    let ram_sub = if state.live.stats.ram_total_gb > 0.1 {
        format!(
            "{:.1} / {:.0} GB",
            state.live.stats.ram_used_gb, state.live.stats.ram_total_gb
        )
    } else {
        "System memory".to_string()
    };
    let ram_free = (state.live.stats.ram_total_gb - state.live.stats.ram_used_gb).max(0.0);
    let ram_foot = if state.live.stats.ram_total_gb > 0.1 {
        format!("{:.1} GB free", ram_free)
    } else {
        "Physical RAM".to_string()
    };
    draw_gauge_card(
        renderer,
        tokens,
        RectF::new(content.x + (gauge_w + gap) * 2.0, content.y, gauge_w, gauge_h),
        "RAM",
        &ram_sub,
        &ram_foot,
        Some(ram_pct),
    )?;

    // 2. Bottom Row: Top Apps (left 58%) + Speed Test (right 42%)
    let bot_y = content.y + gauge_h + 10.0;
    let bot_h = (content.y + content.h - bot_y).max(160.0);
    let apps_w = ((content.w - gap) * 0.58).round();
    let speed_w = content.w - gap - apps_w;

    let apps_card = RectF::new(content.x, bot_y, apps_w, bot_h);
    draw_top_apps_card(renderer, state, tokens, apps_card)?;

    let speed_card = RectF::new(content.x + apps_w + gap, bot_y, speed_w, bot_h);
    draw_speed_test_card(renderer, state, tokens, speed_card)?;

    Ok(())
}

fn draw_gauge_card(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    card: RectF,
    title: &str,
    sub: &str,
    foot: &str,
    pct: Option<f32>,
) -> Result<()> {
    renderer.draw_glass_card(
        card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    let ring_cx = card.x + 42.0;
    let ring_cy = card.y + card.h * 0.5;
    let ring_r = 26.0;
    let val = pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let ring_color = if pct.is_none() {
        tokens.text_muted
    } else if val >= 88.0 {
        tokens.danger
    } else {
        tokens.accent
    };

    if pct.is_some() {
        renderer.with_clip(card, || {
            let mut inner = ring_color;
            inner.a = 0.16 * (1.0 - tokens.oled_t * 0.45);
            let mut outer = ring_color;
            outer.a = 0.0;
            renderer.draw_radial_glow(ring_cx, ring_cy, 44.0, 44.0, inner, outer)
        })?;
    }

    draw_ring_gauge(
        renderer,
        ring_cx,
        ring_cy,
        ring_r,
        if pct.is_some() { val / 100.0 } else { 0.0 },
        tokens.surface_sunken_rim,
        ring_color,
        tokens.oled_t,
    )?;

    let center_label = match pct {
        Some(v) => format!("{}%", v.round() as i32),
        None => "--".to_string(),
    };
    renderer.draw_text(
        &center_label,
        &renderer.font_mono,
        RectF::new(ring_cx - 24.0, ring_cy - 10.0, 48.0, 20.0),
        tokens.text_primary,
        TextAlign::Center,
    )?;

    let text_x = card.x + 80.0;
    let text_w = (card.x + card.w - 12.0 - text_x).max(60.0);
    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(text_x, card.y + 15.0, text_w, 20.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        sub,
        &renderer.font_small,
        RectF::new(text_x, card.y + 37.0, text_w, 16.0),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        foot,
        &renderer.font_small,
        RectF::new(text_x, card.y + 56.0, text_w, 16.0),
        if pct.is_some() && val >= 88.0 {
            tokens.danger
        } else {
            tokens.text_muted
        },
        TextAlign::LeftCenter,
    )?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_ring_gauge(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    radius: f32,
    ratio: f32,
    track_color: D2D1_COLOR_F,
    fill_color: D2D1_COLOR_F,
    oled_t: f32,
) -> Result<()> {
    unsafe {
        let track_brush = renderer.solid_brush(track_color)?;
        renderer.rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: radius,
                radiusY: radius,
            },
            &track_brush,
            5.0,
            None,
        );

        let r = ratio.clamp(0.0, 1.0);
        if r <= 0.005 {
            return Ok(());
        }

        let glass = (1.0 - oled_t.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let top_col = lerp_color(
            fill_color,
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
            0.22 * glass + 0.10 * (1.0 - glass),
        );
        let bot_col = D2D1_COLOR_F {
            r: (fill_color.r * (0.60 + 0.08 * glass)).clamp(0.0, 1.0),
            g: (fill_color.g * (0.60 + 0.08 * glass)).clamp(0.0, 1.0),
            b: (fill_color.b * (0.60 + 0.08 * glass)).clamp(0.0, 1.0),
            a: fill_color.a,
        };
        let fill_brush =
            renderer.vertical_gradient_brush(cy - radius, cy + radius, top_col, bot_col)?;
        if r >= 0.995 {
            renderer.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: radius,
                    radiusY: radius,
                },
                &fill_brush,
                5.0,
                None,
            );
            return Ok(());
        }

        let angle = r * std::f32::consts::TAU;
        let start = D2D_POINT_2F {
            x: cx,
            y: cy - radius,
        };
        let end = D2D_POINT_2F {
            x: cx + radius * angle.sin(),
            y: cy - radius * angle.cos(),
        };

        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: end,
            size: D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if r >= 0.5 {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        renderer.rt.DrawGeometry(&geom, &fill_brush, 5.0, Some(&renderer.round_stroke));
    }
    Ok(())
}

fn draw_top_apps_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    card: RectF,
) -> Result<()> {
    renderer.draw_glass_card(
        card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    // Header + Unified Stretchy Sort Toggle [CPU | RAM]
    renderer.draw_text(
        "Top Apps",
        &renderer.font_label,
        RectF::new(card.x + 14.0, card.y + 8.0, 120.0, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let slot_w = 46.0;
    let slot_h = 20.0;
    let track = RectF::new(card.x + card.w - (slot_w * 2.0 + 6.0) - 10.0, card.y + 6.0, slot_w * 2.0 + 6.0, slot_h + 6.0);
    renderer.draw_sunken_field(track, 9.0, tokens)?;

    let first_slot = RectF::new(track.x + 3.0, track.y + 3.0, slot_w, slot_h);
    let ram_slot = first_slot.offset(slot_w, 0.0);
    for (slot, sort) in [(first_slot, StatsSort::Cpu), (ram_slot, StatsSort::Ram)] {
        let action = HitAction::SetStatsSort(sort);
        let active = state.stats_sort == sort;
        state.hit_regions.push(HitRegion { rect: slot, action });
        let hover = state.hover_t(action).max(state.press_t(action));
        if !active && hover > 0.01 {
            let mut fill = tokens.nav_pill_hover;
            fill.a *= hover;
            renderer.draw_rounded_card(slot, 7.0, fill, None)?;
        }
    }
    let (ps, pe) = state.stats_sort_pill.span();
    let ps = ps.clamp(0.0, 2.0);
    let pe = pe.clamp(ps, 2.0);
    let pill = RectF::new(
        first_slot.x + slot_w * ps,
        first_slot.y,
        slot_w * (pe - ps).max(0.2),
        slot_h,
    );
    renderer.draw_selection_pill(pill, tokens)?;

    let center = state.stats_sort_pill.center_slot();
    for (idx, (slot, label)) in [(first_slot, "CPU"), (ram_slot, "RAM")].into_iter().enumerate() {
        let proximity = (1.0 - (center - idx as f32).abs()).clamp(0.0, 1.0);
        renderer.draw_text(
            label,
            &renderer.font_small,
            slot,
            lerp_color(tokens.text_muted, tokens.text_primary, proximity),
            TextAlign::Center,
        )?;
    }

    let list_y = card.y + 36.0;
    let apps = &state.live.stats.top_apps;
    if apps.is_empty() {
        renderer.draw_text(
            "Sampling running processes...",
            &renderer.font_small,
            RectF::new(card.x + 14.0, list_y, card.w - 28.0, card.h - 46.0),
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    let max_ram = apps
        .iter()
        .map(|a| a.ram_mb)
        .fold(256.0f32, f32::max);
    let max_cpu = apps
        .iter()
        .map(|a| a.cpu_pct)
        .fold(10.0f32, f32::max);

    let max_rows = 5usize;
    let row_h = ((card.y + card.h - 10.0 - list_y) / max_rows as f32).clamp(24.0, 32.0);

    for (idx, app) in apps.iter().take(max_rows).enumerate() {
        let ry = list_y + idx as f32 * row_h;
        let row = RectF::new(card.x + 10.0, ry, card.w - 20.0, row_h - 3.0);

        renderer.draw_rounded_card(row, 8.0, rgba(255, 255, 255, 0.025), None)?;

        let ratio = match state.stats_sort {
            StatsSort::Cpu => (app.cpu_pct / max_cpu).clamp(0.0, 1.0),
            StatsSort::Ram => (app.ram_mb / max_ram).clamp(0.0, 1.0),
        };
        if ratio > 0.02 {
            let mut bar_fill = tokens.accent_soft_bottom;
            bar_fill.a *= 0.55;
            renderer.draw_rounded_card(
                RectF::new(row.x, row.y, (row.w * ratio).max(8.0), row.h),
                8.0,
                bar_fill,
                None,
            )?;
        }

        let name_label = if app.count > 1 {
            format!("{} ({})", app.name, app.count)
        } else {
            app.name.clone()
        };
        renderer.draw_text(
            &name_label,
            &renderer.font_small,
            RectF::new(row.x + 10.0, row.y, row.w - 144.0, row.h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        renderer.draw_text(
            &format!("{:.1}%", app.cpu_pct),
            &renderer.font_mono,
            RectF::new(row.x + row.w - 126.0, row.y, 52.0, row.h),
            if state.stats_sort == StatsSort::Cpu {
                tokens.accent_text
            } else {
                tokens.text_secondary
            },
            TextAlign::RightCenter,
        )?;

        let ram_text = if app.ram_mb >= 1024.0 {
            format!("{:.1} GB", app.ram_mb / 1024.0)
        } else {
            format!("{:.0} MB", app.ram_mb)
        };
        renderer.draw_text(
            &ram_text,
            &renderer.font_mono,
            RectF::new(row.x + row.w - 72.0, row.y, 62.0, row.h),
            if state.stats_sort == StatsSort::Ram {
                tokens.accent_text
            } else {
                tokens.text_secondary
            },
            TextAlign::RightCenter,
        )?;
    }

    Ok(())
}

fn draw_speed_test_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    card: RectF,
) -> Result<()> {
    renderer.draw_glass_card(
        card,
        13.0,
        tokens.card_top,
        tokens.card_bottom,
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;

    renderer.draw_text(
        "Speed Test",
        &renderer.font_label,
        RectF::new(card.x + 14.0, card.y + 8.0, 120.0, 22.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let sp = &state.live.stats.speed;
    let btn_rect = RectF::new(card.x + card.w - 90.0, card.y + 7.0, 78.0, 24.0);
    let btn_hover = state.hover_t(HitAction::ToggleSpeedTest);
    let btn_press = state.press_t(HitAction::ToggleSpeedTest);
    let bp = btn_press * 1.0;
    let draw_btn = RectF::new(
        btn_rect.x + bp,
        btn_rect.y + bp,
        btn_rect.w - bp * 2.0,
        btn_rect.h - bp * 2.0,
    );
    state.hit_regions.push(HitRegion {
        rect: btn_rect,
        action: HitAction::ToggleSpeedTest,
    });

    if sp.running {
        renderer.draw_glass_card(
            draw_btn,
            8.0,
            rgba(242, 95, 92, 0.24),
            rgba(242, 95, 92, 0.10),
            tokens.danger,
            tokens.card_rim_bottom,
        )?;
    } else {
        renderer.draw_glass_card(
            draw_btn,
            8.0,
            lerp_color(tokens.accent_soft_top, tokens.text_primary, btn_hover),
            lerp_color(tokens.accent_soft_bottom, tokens.text_primary, btn_hover),
            lerp_color(tokens.accent_stroke, tokens.text_primary, btn_hover),
            tokens.card_rim_bottom,
        )?;
    }
    renderer.draw_text(
        if sp.running { "Stop" } else { "Run Test" },
        &renderer.font_small,
        btn_rect,
        if sp.running {
            tokens.danger
        } else {
            lerp_color(tokens.accent, tokens.accent_text_on, btn_hover)
        },
        TextAlign::Center,
    )?;

    // 3 Metric rows (Ping, Download, Upload)
    let ping_str = sp
        .ping_ms
        .map(|p| format!("{:.0} ms", p))
        .unwrap_or_else(|| "--".to_string());
    let dl_str = sp
        .download_mbps
        .map(|d| format!("{:.1} Mbps", d))
        .unwrap_or_else(|| "--".to_string());
    let ul_str = sp
        .upload_mbps
        .map(|u| format!("{:.1} Mbps", u))
        .unwrap_or_else(|| "--".to_string());

    let metrics = [
        ("Ping", ping_str, sp.phase == SpeedTestPhase::Ping),
        ("Download", dl_str, sp.phase == SpeedTestPhase::Download),
        ("Upload", ul_str, sp.phase == SpeedTestPhase::Upload),
    ];

    let row_y0 = card.y + 40.0;
    let row_h = 34.0;
    let row_gap = 6.0;

    for (idx, (label, val, active)) in metrics.iter().enumerate() {
        let row = RectF::new(
            card.x + 12.0,
            row_y0 + idx as f32 * (row_h + row_gap),
            card.w - 24.0,
            row_h,
        );
        if *active {
            renderer.draw_glass_card(
                row,
                9.0,
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )?;
        } else {
            renderer.draw_sunken_field(row, 9.0, tokens)?;
        }
        renderer.draw_text(
            label,
            &renderer.font_small,
            RectF::new(row.x + 10.0, row.y, 90.0, row.h),
            tokens.text_secondary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            val,
            &renderer.font_mono,
            RectF::new(row.x + 100.0, row.y, row.w - 110.0, row.h),
            if *active || val != "--" {
                tokens.text_primary
            } else {
                tokens.text_muted
            },
            TextAlign::RightCenter,
        )?;
    }

    // Bottom status & progress bar
    let status_text = match &sp.phase {
        SpeedTestPhase::Idle => "On-demand only · Click Run Test",
        SpeedTestPhase::Ping => "Measuring latency...",
        SpeedTestPhase::Download => "Testing download speed...",
        SpeedTestPhase::Upload => "Testing upload speed...",
        SpeedTestPhase::Done => "Speed test complete",
        SpeedTestPhase::Error(e) => e.as_str(),
    };
    let status_y = card.y + card.h - 32.0;
    renderer.draw_text(
        status_text,
        &renderer.font_small,
        RectF::new(card.x + 12.0, status_y, card.w - 24.0, 16.0),
        match &sp.phase {
            SpeedTestPhase::Error(_) => tokens.danger,
            SpeedTestPhase::Done => tokens.accent,
            _ => tokens.text_muted,
        },
        TextAlign::LeftCenter,
    )?;

    let bar_track = RectF::new(card.x + 12.0, card.y + card.h - 12.0, card.w - 24.0, 4.0);
    renderer.draw_sunken_field(bar_track, 2.0, tokens)?;
    if sp.progress > 0.01 {
        let fill_w = (bar_track.w * sp.progress.clamp(0.0, 1.0)).max(6.0);
        let fill_rect = RectF::new(bar_track.x, bar_track.y, fill_w, bar_track.h);
        renderer.draw_accent_glass_disc(
            fill_rect,
            2.0,
            tokens.accent,
            tokens.accent,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
            tokens.accent,
            1.0,
            0.0,
            tokens.oled_t,
        )?;
    }

    Ok(())
}
