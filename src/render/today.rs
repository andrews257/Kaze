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
        if state.selected_agent_activity.is_some() {
            return draw_agent_details(renderer, state, tokens, content);
        }
        return draw_today_live_activity_view(renderer, state, tokens, content);
    }
    draw_today_main(renderer, state, tokens, content, true)
}

fn draw_agent_details(renderer: &GlassRenderer, state: &mut AppState, tokens: &ThemeTokens, content: RectF) -> Result<()> {
    let back = RectF::new(content.x, content.y, 100.0, 28.0);
    renderer.draw_rounded_card(back, 10.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
    renderer.draw_text("‹  Live", &renderer.font_micro, back, tokens.text_secondary, TextAlign::Center)?;
    state.hit_regions.push(HitRegion { rect: back, action: HitAction::CloseAgentDetails });
    let timeline_button = RectF::new(content.x + content.w - 96.0, content.y, 96.0, 28.0);
    renderer.draw_rounded_card(timeline_button, 9.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
    renderer.draw_text(if state.agent_timeline { "Overview" } else { "Timeline" }, &renderer.font_micro, timeline_button, tokens.text_primary, TextAlign::Center)?;
    state.hit_regions.push(HitRegion { rect: timeline_button, action: HitAction::ToggleAgentTimeline });
    if state.agent_timeline {
        let entries = state.selected_agent_activity.as_ref().and_then(|id| state.agent_history.get(id));
        let count = entries.map_or(0, Vec::len);
        let page_count = count.saturating_sub(1) / 7 + 1;
        let page = state.agent_timeline_page.min(page_count - 1);
        if let Some(entries) = entries {
            for (i, entry) in entries.iter().rev().skip(page * 7).take(7).enumerate() {
                let row = RectF::new(content.x, content.y + 38.0 + i as f32 * 34.0, content.w, 30.0);
                renderer.draw_rounded_card(row, 8.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
                renderer.draw_text(&format!("{:?} · {}", entry.state, entry.detail), &renderer.font_small,
                    RectF::new(row.x + 10.0, row.y, row.w - 90.0, row.h), tokens.text_primary, TextAlign::LeftCenter)?;
                renderer.draw_text(&format_relative_age(entry.at.elapsed().as_secs()), &renderer.font_micro,
                    RectF::new(row.x + row.w - 78.0, row.y, 68.0, row.h), tokens.text_muted, TextAlign::RightCenter)?;
            }
        }
        let y = content.y + 280.0;
        for (x, label, step) in [(content.x, "‹ Newer", -1), (content.x + content.w - 80.0, "Older ›", 1)] {
            if (step < 0 && page > 0) || (step > 0 && page + 1 < page_count) {
                let rect = RectF::new(x, y, 80.0, 24.0);
                renderer.draw_rounded_card(rect, 8.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
                renderer.draw_text(label, &renderer.font_micro, rect, tokens.text_secondary, TextAlign::Center)?;
                state.hit_regions.push(HitRegion { rect, action: HitAction::AgentTimelinePage(step) });
            }
        }
        return Ok(());
    }
    let Some(activity) = state.live_activities.iter().find(|a| Some(&a.id) == state.selected_agent_activity.as_ref()) else {
        renderer.draw_text("This session is no longer active.", &renderer.font_small,
            RectF::new(content.x, content.y + 42.0, content.w, 30.0), tokens.text_secondary, TextAlign::LeftCenter)?;
        return Ok(());
    };
    let a = activity;
    let t = &a.telemetry;
    renderer.draw_text(&format!("{} · Session details", a.source.label()), &renderer.font_title,
        RectF::new(content.x + 116.0, content.y, content.w - 220.0, 28.0), tokens.text_primary, TextAlign::LeftCenter)?;
    let unknown = || "Unavailable".to_string();
    let number = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_else(unknown);
    let percent = |v: Option<f32>| v.filter(|n| n.is_finite()).map(|n| format!("{n:.1}%")).unwrap_or_else(unknown);
    let _ = percent;
    let reset = |value: &Option<String>| {
        let Some(value) = value else { return unknown(); };
        if let Some(epoch) = value.strip_prefix("Unix time ").and_then(|s| s.parse::<u64>().ok()) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
            let minutes = epoch.saturating_sub(now) / 60;
            if epoch <= now { "Reset time passed".to_string() }
            else if minutes >= 1440 { format!("In {}d {}h", minutes / 1440, minutes % 1440 / 60) }
            else { format!("In {}h {}m", minutes / 60, minutes % 60) }
        } else { value.clone() }
    };
    let rows: Vec<(&str, String)> = [
        ("Status", format!("{:?}", a.state)),
        ("Current activity", a.detail.clone().unwrap_or_default()),
        ("Tool", t.tool.clone().unwrap_or_default()),
        ("Project", t.project.clone().unwrap_or_default()),
        ("Session", t.session.clone().unwrap_or_default()),
        ("Model", t.model.clone().unwrap_or_default()),
        ("Elapsed", format!("{}s", a.started.elapsed().as_secs())),
        ("Last update", format_relative_age(a.updated.elapsed().as_secs())),
        ("Plan progress", a.progress.map(|p| format!("{:.0}%", p.clamp(0.0, 1.0) * 100.0)).unwrap_or_default()),
        (
            "Input / output tokens",
            if t.input_tokens.is_some() || t.output_tokens.is_some() {
                format!("{} / {}", number(t.input_tokens), number(t.output_tokens))
            } else {
                String::new()
            },
        ),
        ("Cached tokens", t.cached_tokens.map(|n| n.to_string()).unwrap_or_default()),
        ("Context used", t.context_percent.filter(|n| n.is_finite()).map(|n| format!("{n:.1}%")).unwrap_or_default()),
        ("Limit used", t.limit_percent.filter(|n| n.is_finite()).map(|n| format!("{n:.1}%")).unwrap_or_default()),
        ("Limit reset", if t.limit_reset.is_some() { reset(&t.limit_reset) } else { String::new() }),
        ("Secondary limit used", t.secondary_limit_percent.filter(|n| n.is_finite()).map(|n| format!("{n:.1}%")).unwrap_or_default()),
        ("Secondary reset", if t.secondary_limit_reset.is_some() { reset(&t.secondary_limit_reset) } else { String::new() }),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .collect();
    let gap = 10.0;
    let cols = if rows.len() <= 4 { 1 } else { 2 };
    let width = if cols == 1 { content.w } else { (content.w - gap) / 2.0 };
    let per_col = (rows.len() + cols - 1) / cols;
    let row_h = ((content.h - 46.0) / per_col.max(1) as f32).clamp(32.0, 44.0);
    for (i, (label, value)) in rows.iter().enumerate() {
        let col = (i / per_col.max(1)) as f32;
        let row = (i % per_col.max(1)) as f32;
        let rect = RectF::new(
            content.x + col * (width + gap),
            content.y + 40.0 + row * row_h,
            width,
            row_h - 4.0,
        );
        renderer.draw_rounded_card(rect, 9.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
        renderer.draw_text(label, &renderer.font_micro, RectF::new(rect.x + 10.0, rect.y + 3.0, rect.w - 20.0, 14.0), tokens.text_muted, TextAlign::LeftCenter)?;
        renderer.draw_text(value, &renderer.font_small, RectF::new(rect.x + 10.0, rect.y + 16.0, rect.w - 20.0, rect.h - 17.0), tokens.text_primary, TextAlign::LeftCenter)?;
    }
    Ok(())
}

fn draw_semicircle_arc(
    renderer: &GlassRenderer,
    cx: f32,
    cy: f32,
    r: f32,
    start_angle: f32,
    end_angle: f32,
    fraction: f32,
    stroke_w: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    let frac = fraction.clamp(0.0, 1.0);
    if frac <= 0.005 {
        return Ok(());
    }
    let sweep = (end_angle - start_angle) * frac;
    let steps = 28usize;
    unsafe {
        let geom = renderer.d2d_factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        let p0 = D2D_POINT_2F {
            x: cx + r * start_angle.cos(),
            y: cy + r * start_angle.sin(),
        };
        sink.BeginFigure(
            p0,
            windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
        );
        for i in 1..=steps {
            let a = start_angle + sweep * (i as f32 / steps as f32);
            sink.AddLine(D2D_POINT_2F {
                x: cx + r * a.cos(),
                y: cy + r * a.sin(),
            });
        }
        sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        let brush = renderer.solid_brush(color)?;
        renderer
            .rt
            .DrawGeometry(&geom, &brush, stroke_w, Some(&renderer.round_stroke));
    }
    Ok(())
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
    use crate::state::LiveSource;

    let now = Instant::now();

    // Build connected-only agent list (prioritizing active/waiting, then most recent hook/event).
    let mut connected_agents: Vec<LiveSource> = [
        LiveSource::Antigravity,
        LiveSource::Claude,
        LiveSource::Codex,
        LiveSource::Cursor,
        LiveSource::Gemini,
        LiveSource::Copilot,
        LiveSource::Windsurf,
    ]
    .into_iter()
    .filter(|&src| state.is_integration_connected(src))
    .collect();
    connected_agents.sort_by_key(|&src| {
        let is_active = state.live_activities.iter().any(|a| {
            a.source == src
                && matches!(
                    a.state,
                    LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
                )
        });
        let hook_age = state
            .last_agent_hook
            .get(&src)
            .map(|t| now.saturating_duration_since(*t).as_secs())
            .unwrap_or(u64::MAX);
        let is_open = state.running_agent_apps.contains(&src);
        (is_active, !is_open, hook_age)
    });

    // Only truly active/waiting/errored sessions count as "working".
    let mut active_indices: Vec<usize> = state
        .live_activities
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            matches!(
                a.state,
                LiveItemState::Working | LiveItemState::Waiting | LiveItemState::Error
            )
        })
        .map(|(i, _)| i)
        .collect();
    active_indices.sort_by_key(|&idx| state.live_activities[idx].state != LiveItemState::Waiting);
    let active_count = active_indices.len();
    let waiting_count = active_indices
        .iter()
        .filter(|&&i| state.live_activities[i].state == LiveItemState::Waiting)
        .count();
    let connected_total = connected_agents.len();
    let mut working_limits = Vec::new();
    for &source in &connected_agents {
        let Some(activity) = active_indices.iter().map(|&i| &state.live_activities[i]).find(|a| a.source == source) else {
            continue;
        };
        let usage = state.live.agents.usage.iter().find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == source);
        let primary = usage.and_then(|u| u.primary_limit.as_ref()).map(|p| (p.label.clone(), p.used_percent))
            .or_else(|| activity.telemetry.limit_percent.map(|p| ("5h".into(), p)));
        let secondary = usage.and_then(|u| u.secondary_limit.as_ref()).map(|p| (p.label.clone(), p.used_percent))
            .or_else(|| activity.telemetry.secondary_limit_percent.map(|p| ("7d".into(), p)));
        let limits: Vec<_> = [primary, secondary].into_iter().flatten().filter(|(_, pct)| pct.is_finite()).collect();
        if !limits.is_empty() {
            working_limits.push((source, limits));
        }
    }
    connected_agents.retain(|src| !active_indices.iter().any(|&i| state.live_activities[i].source == *src));

    // Header bar (28px)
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

    // Live status dot + crisp summary
    let status_dot_col = if waiting_count > 0 {
        rgba(255, 184, 56, 0.96)
    } else if active_count > 0 {
        rgba(68, 219, 138, 0.96)
    } else {
        tokens.text_muted
    };
    renderer.draw_rounded_card(
        RectF::new(content.x + 90.0, content.y + 10.5, 7.0, 7.0),
        3.5,
        status_dot_col,
        None,
    )?;
    let summary = match (active_count, waiting_count, connected_total) {
        (0, 0, 0) => "Live  ·  No agents connected".to_string(),
        (0, 0, c) => format!("Live  ·  All quiet  ·  {c} connected"),
        (a, 0, c) => format!("Live  ·  {a} working  ·  {c} connected"),
        (a, w, c) => format!("Live  ·  {a} working  ·  {w} waiting  ·  {c} connected"),
    };
    renderer.draw_text(
        &summary,
        &renderer.font_micro,
        RectF::new(content.x + 103.0, content.y, content.w - 220.0, header_h),
        tokens.text_secondary,
        TextAlign::LeftCenter,
    )?;

    // Right-side Settings shortcut pill
    let manage_w = 88.0;
    let manage_rect = RectF::new(content.x + content.w - manage_w, content.y, manage_w, header_h);
    let manage_hover = state.mouse_pos.is_some_and(|(hx, hy)| manage_rect.contains(hx, hy));
    renderer.draw_rounded_card(
        manage_rect,
        10.0,
        if manage_hover { rgba(255, 255, 255, 0.14) } else { tokens.surface_sunken },
        Some(tokens.surface_sunken_rim),
    )?;
    renderer.draw_text(
        "Integrations",
        &renderer.font_micro,
        manage_rect,
        if manage_hover { tokens.text_primary } else { tokens.text_secondary },
        TextAlign::Center,
    )?;
    state.hit_regions.push(HitRegion {
        rect: manage_rect,
        action: HitAction::OpenIntegrationsSettings,
    });

    // Main 2-zone dashboard area: Left 2×2 Connected Dock + Right Primary Workspace
    let area = RectF::new(
        content.x,
        content.y + header_h + 10.0,
        content.w,
        (content.h - header_h - 10.0).max(160.0),
    );
    let dock_w = 192.0;
    let zone_gap = 14.0;
    let dock_rect = RectF::new(area.x, area.y, dock_w, area.h);
    let main_x = area.x + dock_w + zone_gap;
    let main_w = (area.w - dock_w - zone_gap).max(260.0);

    // ── ZONE 1: Left Floating Connected Blobs (2×2 grid, NO cards, integrated dual-arc limit rings) ──
    renderer.draw_text(
        "AGENT STATION",
        &renderer.font_micro,
        RectF::new(dock_rect.x + 2.0, dock_rect.y, 120.0, 16.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;
    if connected_agents.len() > 4 {
        let extra = connected_agents.len() - 4;
        let pill = RectF::new(dock_rect.x + dock_rect.w - 34.0, dock_rect.y, 34.0, 16.0);
        renderer.draw_rounded_card(pill, 8.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
        renderer.draw_text(&format!("+{extra}"), &renderer.font_micro, pill, tokens.text_secondary, TextAlign::Center)?;
    }

    let grid_y = dock_rect.y + 24.0;
    // Reserve a compact usage strip for working agents, even if their session is off-page.
    let usage_h = working_limits.len() as f32 * 31.0;
    let grid_h = (dock_rect.h - 24.0 - usage_h).max(100.0);
    if connected_agents.is_empty() {
        let empty = RectF::new(dock_rect.x, grid_y, dock_rect.w, grid_h.min(132.0));
        renderer.draw_rounded_card(empty, 13.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
        renderer.draw_text(
            if connected_total == 0 { "No agents\nconnected yet" } else { "All agents are\nat work" },
            &renderer.font_small,
            RectF::new(empty.x + 12.0, empty.y + 28.0, empty.w - 24.0, 44.0),
            tokens.text_secondary,
            TextAlign::Center,
        )?;
        let btn = RectF::new(empty.x + 34.0, empty.y + 92.0, empty.w - 68.0, 28.0);
        let bh = state.mouse_pos.is_some_and(|(hx, hy)| btn.contains(hx, hy));
        renderer.draw_rounded_card(
            btn,
            9.0,
            lerp_color(tokens.accent, rgba(255, 255, 255, 0.2), if bh { 0.18 } else { 0.0 }),
            Some(tokens.accent_stroke),
        )?;
        renderer.draw_text(if connected_total == 0 { "Connect" } else { "Manage" }, &renderer.font_micro, btn, tokens.accent_text_on, TextAlign::Center)?;
        state.hit_regions.push(HitRegion {
            rect: btn,
            action: HitAction::OpenIntegrationsSettings,
        });
    } else {
        let tile_gap = 10.0;
        let tile_w = (dock_rect.w - tile_gap) * 0.5;
        let row_count = connected_agents.len().min(4).div_ceil(2) as f32;
        let tile_h = ((grid_h - tile_gap * (row_count - 1.0)) / row_count).clamp(96.0, 122.0);
        let shown: Vec<LiveSource> = connected_agents.iter().copied().take(4).collect();
        let limit_color = |pct: f32, fallback: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F| {
            if pct >= 90.0 {
                rgba(245, 92, 92, 0.96)
            } else if pct >= 70.0 {
                rgba(255, 184, 56, 0.96)
            } else {
                fallback
            }
        };
        for (i, &src) in shown.iter().enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let tile = RectF::new(
                dock_rect.x + col * (tile_w + tile_gap) + if i + 1 == shown.len() && i % 2 == 0 { (tile_w + tile_gap) * 0.5 } else { 0.0 },
                grid_y + row * (tile_h + tile_gap),
                tile_w,
                tile_h,
            );
            let hovered = state.mouse_pos.is_some_and(|(hx, hy)| tile.contains(hx, hy));
            let key = (src as usize).min(state.agent_done_until.len() - 1);
            let blob_alpha = 1.0;

            let recently_done = state.agent_done_until[key].is_some_and(|u| now < u);
            let is_open = state.running_agent_apps.contains(&src);
            let src_col = src.mascot_color(tokens.accent);
            let usage_opt = state
                .live
                .agents
                .usage
                .iter()
                .find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == src);
            let has_limits = usage_opt
                .is_some_and(|u| u.primary_limit.is_some() || u.secondary_limit.is_some());

            let bx = tile.x + tile.w * 0.5;
            let by = tile.y + tile.h * 0.33;
            let blob_r = 16.5;
            let ring_r = 28.0;
            let stroke_w = 3.8;
            // Generous endpoint gap so top & bottom semicircle rounded caps NEVER intersect!
            let arc_gap = 0.28_f32;

            // The complete resting tile focuses its agent.
            if has_limits || blob_alpha > 0.08 {
                state.hit_regions.push(HitRegion {
                    rect: tile,
                    action: HitAction::FocusAgentSource(src),
                });
            }

            if blob_alpha > 0.02 {
                renderer.fade(tile, blob_alpha, || -> Result<()> {
                    // Subtle hover glow only (no card box around the floating blob!)
                    let glow_in = if recently_done {
                        rgba(68, 219, 138, 0.24)
                    } else {
                        let mut c = src_col;
                        c.a = if hovered { 0.26 } else if is_open { 0.16 } else { 0.09 };
                        c
                    };
                    let mut glow_out = glow_in;
                    glow_out.a = 0.0;
                    renderer.draw_radial_glow(bx, by, ring_r + 12.0, ring_r + 6.0, glow_in, glow_out)?;

                    // Floating mascot blob
                    if recently_done {
                        icons::draw_agent_blob(
                            renderer,
                            bx,
                            by,
                            blob_r,
                            src,
                            LiveItemState::Done,
                            state.live_anim_phase + i as f32 * 0.8,
                            tokens.accent,
                        )?;
                    } else if is_open {
                        icons::draw_agent_blob(
                            renderer,
                            bx,
                            by,
                            blob_r,
                            src,
                            LiveItemState::Info,
                            state.live_anim_phase + i as f32 * 0.8,
                            tokens.accent,
                        )?;
                    } else {
                        icons::draw_sleeping_blob(
                            renderer,
                            bx,
                            by,
                            blob_r * 0.96,
                            state.live_anim_phase + i as f32 * 1.1,
                            src_col,
                        )?;
                    }

                    // Tiny online dot tucked neatly below-right when app is open (if no ring)
                    if is_open && !has_limits {
                        renderer.draw_rounded_card(
                            RectF::new(bx + 14.0, by + 11.0, 6.0, 6.0),
                            3.0,
                            rgba(68, 219, 138, 0.94),
                            None,
                        )?;
                    }

                    Ok(())
                })?;
            }

            // Integrated dual-arc rate-limit ring around the resting mascot.
            if let Some(u) = usage_opt {
                if has_limits {
                    // Top semicircle: 5h window (left -> top -> right)
                    draw_semicircle_arc(
                        renderer,
                        bx,
                        by,
                        ring_r,
                        std::f32::consts::PI + arc_gap,
                        std::f32::consts::TAU - arc_gap,
                        1.0,
                        stroke_w,
                        rgba(255, 255, 255, 0.12),
                    )?;
                    if let Some(p) = &u.primary_limit {
                        draw_semicircle_arc(
                            renderer,
                            bx,
                            by,
                            ring_r,
                            std::f32::consts::PI + arc_gap,
                            std::f32::consts::TAU - arc_gap,
                            (p.used_percent / 100.0).clamp(0.0, 1.0),
                            stroke_w,
                            limit_color(p.used_percent, src_col),
                        )?;
                    }

                    // Bottom semicircle: 7d / 30d window (left -> bottom -> right)
                    draw_semicircle_arc(
                        renderer,
                        bx,
                        by,
                        ring_r,
                        std::f32::consts::PI - arc_gap,
                        arc_gap,
                        1.0,
                        stroke_w,
                        rgba(255, 255, 255, 0.12),
                    )?;
                    if let Some(s) = &u.secondary_limit {
                        draw_semicircle_arc(
                            renderer,
                            bx,
                            by,
                            ring_r,
                            std::f32::consts::PI - arc_gap,
                            arc_gap,
                            (s.used_percent / 100.0).clamp(0.0, 1.0),
                            stroke_w,
                            limit_color(s.used_percent, rgba(120, 198, 255, 0.94)),
                        )?;
                    }
                }
            }

            let label_alpha = if has_limits { 1.0 } else { blob_alpha };
            renderer.fade(tile, label_alpha, || -> Result<()> {
                // Clean name label + optional compact limit readout
                let name_y = by + ring_r + 5.0;
                renderer.draw_text(
                    src.label(),
                    &renderer.font_micro,
                    RectF::new(tile.x, name_y, tile.w, 15.0),
                    if hovered || is_open || recently_done {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    },
                    TextAlign::Center,
                )?;

                if let Some(u) = usage_opt {
                    let p_txt = u
                        .primary_limit
                        .as_ref()
                        .map(|p| format!("{} {:.0}%", p.label, p.used_percent));
                    let s_txt = u
                        .secondary_limit
                        .as_ref()
                        .map(|s| format!("{} {:.0}%", s.label, s.used_percent));
                    let meta = match (p_txt, s_txt) {
                        (Some(a), Some(b)) => format!("{a} · {b}"),
                        (Some(a), None) => a,
                        (None, Some(b)) => b,
                        (None, None) => String::new(),
                    };
                    if !meta.is_empty() {
                        renderer.draw_text(
                            &meta,
                            &renderer.font_micro,
                            RectF::new(tile.x - 4.0, name_y + 14.0, tile.w + 8.0, 14.0),
                            tokens.text_muted,
                            TextAlign::Center,
                        )?;
                    }
                }
                Ok(())
            })?;
        }
    }

    let usage_y = grid_y + grid_h;
    for (i, (source, limits)) in working_limits.iter().enumerate() {
        let row = RectF::new(dock_rect.x, usage_y + i as f32 * 31.0, dock_rect.w, 28.0);
        renderer.draw_rounded_card(row, 8.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
        let ink = source.mascot_color(tokens.accent);
        renderer.draw_rounded_card(RectF::new(row.x + 7.0, row.y + 7.0, 3.0, 14.0), 1.5, ink, None)?;
        renderer.draw_text(source.label(), &renderer.font_micro, RectF::new(row.x + 14.0, row.y, 68.0, row.h), tokens.text_primary, TextAlign::LeftCenter)?;
        let width = (row.w - 85.0) / limits.len() as f32;
        for (j, (label, pct)) in limits.iter().enumerate() {
            let cell = RectF::new(row.x + 80.0 + j as f32 * width, row.y, width, row.h);
            let color = if *pct >= 90.0 { rgba(245, 92, 92, 0.96) } else if *pct >= 70.0 { rgba(255, 184, 56, 0.96) } else { tokens.text_secondary };
            renderer.draw_text(&format!("{label} {:.0}%", pct), &renderer.font_micro, RectF::new(cell.x, cell.y + 1.0, cell.w, 19.0), color, TextAlign::Center)?;
            let track = RectF::new(cell.x + 4.0, cell.y + 22.0, cell.w - 8.0, 2.0);
            renderer.draw_rounded_card(track, 1.0, tokens.card_rim_top, None)?;
            let fill = track.w * (pct / 100.0).clamp(0.0, 1.0);
            if fill > 0.0 {
                renderer.draw_rounded_card(RectF::new(track.x, track.y, fill, track.h), 1.0, if *pct >= 70.0 { color } else { ink }, None)?;
            }
        }
        state.hit_regions.push(HitRegion { rect: row, action: HitAction::FocusAgentSource(*source) });
    }

    // ── ZONE 2: Right Primary Workspace ──
    let mut y = area.y;
    renderer.draw_text(
        "WORKING STATION",
        &renderer.font_micro,
        RectF::new(main_x + 2.0, y, 140.0, 16.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;

    // Paging controls only when more than 2 active sessions exist
    let per_page = 2;
    let total_pages = active_count.saturating_sub(1) / per_page + 1;
    let page = state.agent_session_page.min(total_pages - 1);
    if active_count > per_page {
        for (px, label, step) in [
            (main_x + main_w - 50.0, "Next ›", 1),
            (main_x + main_w - 104.0, "‹ Prev", -1),
        ] {
            if (step < 0 && page > 0) || (step > 0 && page + 1 < total_pages) {
                let pr = RectF::new(px, y - 1.0, 50.0, 18.0);
                renderer.draw_rounded_card(pr, 6.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
                renderer.draw_text(label, &renderer.font_micro, pr, tokens.text_secondary, TextAlign::Center)?;
                state.hit_regions.push(HitRegion {
                    rect: pr,
                    action: HitAction::AgentSessionPage(step),
                });
            }
        }
    }
    y += 22.0;

    if active_indices.is_empty() {
        let idle_h = 112.0;
        let idle_card = RectF::new(main_x, y, main_w, idle_h);
        renderer.draw_glass_card(
            idle_card,
            13.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        let pulse = 0.5 + 0.5 * (state.live_anim_phase * 1.1).sin();
        let mut dot_col = tokens.accent;
        dot_col.a = 0.55 + pulse * 0.35;
        let mut g_in = tokens.accent;
        g_in.a = 0.14 + pulse * 0.08;
        let mut g_out = g_in;
        g_out.a = 0.0;
        renderer.draw_radial_glow(idle_card.x + 28.0, idle_card.y + idle_card.h * 0.5, 28.0, 22.0, g_in, g_out)?;
        renderer.draw_rounded_card(
            RectF::new(idle_card.x + 24.0, idle_card.y + idle_card.h * 0.5 - 4.0, 8.0, 8.0),
            4.0,
            dot_col,
            None,
        )?;
        renderer.draw_text(
            "All quiet right now",
            &renderer.font_title,
            RectF::new(idle_card.x + 44.0, idle_card.y + idle_card.h * 0.5 - 20.0, idle_card.w - 60.0, 22.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Active tasks, edits & approvals appear here. Click any connected blob to focus it.",
            &renderer.font_micro,
            RectF::new(idle_card.x + 44.0, idle_card.y + idle_card.h * 0.5 + 2.0, idle_card.w - 60.0, 20.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
        y += idle_h + 12.0;
    } else {
        let shown_active: Vec<usize> = active_indices
            .iter()
            .copied()
            .skip(page * per_page)
            .take(per_page)
            .collect();

        let card_gap = 8.0;
        for (slot, act_idx) in shown_active.into_iter().enumerate() {
            let act = state.live_activities[act_idx].clone();
            let cur_ca = *state.live_card_alpha.get(&act.id).unwrap_or(&0.0);
            let next_ca = cur_ca + (1.0 - cur_ca) * 0.18;
            let card_alpha = if next_ca > 0.99 { 1.0 } else { next_ca };
            state.live_card_alpha.insert(act.id.clone(), card_alpha);

            let telemetry = &act.telemetry;
            let usage = state.live.agents.usage.iter().find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == act.source);
            let mut metrics = Vec::new();
            if let Some(model) = &telemetry.model { metrics.push(("Model".to_string(), model.clone(), None)); }
            if let Some(context) = telemetry.context_percent.filter(|p| p.is_finite()) { metrics.push(("Context used".into(), format!("{context:.0}%"), Some(context))); }
            if let Some(tool) = &telemetry.tool { metrics.push(("Tool".into(), tool.clone(), None)); }
            for (label, count) in [("Input", telemetry.input_tokens), ("Output", telemetry.output_tokens), ("Cached", telemetry.cached_tokens)] {
                if let Some(count) = count { metrics.push((label.into(), format!("{} tok", crate::sys::agents::format_tokens_compact(count)), None)); }
            }
            for (snapshot, reported, fallback) in [
                (usage.and_then(|u| u.primary_limit.as_ref()), telemetry.limit_percent, "5h"),
                (usage.and_then(|u| u.secondary_limit.as_ref()), telemetry.secondary_limit_percent, "7d"),
            ] {
                if let Some(pct) = snapshot.map(|p| p.used_percent).or(reported).filter(|p| p.is_finite()) {
                    let label = snapshot.map_or(fallback, |p| p.label.as_str());
                    let reset = snapshot.and_then(|p| p.resets_at_unix).map(|at| {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                        crate::sys::agents::format_reset_countdown(at, now)
                    });
                    let value = reset.map_or_else(|| format!("{pct:.0}% used"), |reset| format!("{pct:.0}% · {reset}"));
                    metrics.push((format!("{label} limit"), value, Some(pct)));
                }
            }
            if let Some(progress) = act.progress.filter(|p| p.is_finite()) {
                metrics.push(("Plan".into(), format!("{:.0}%", progress * 100.0), Some(progress * 100.0)));
            }
            let pending_approval = act.is_pending_agent_approval();
            if pending_approval { metrics.clear(); }
            let metric_rows = metrics.len().div_ceil(3);
            let card_h = if pending_approval { 100.0 } else { 82.0 + metric_rows as f32 * 35.0 };
            let card = RectF::new(main_x, y, main_w, card_h);
            renderer.fade(card, card_alpha, || -> Result<()> {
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
                // Left semantic accent rail
                renderer.draw_rounded_card(
                    RectF::new(card.x + 1.5, card.y + 14.0, 3.0, card.h - 28.0),
                    1.5,
                    semantic,
                    None,
                )?;

                let mx = card.x + 32.0;
                let my = card.y + 34.0;
                let mut g_in = semantic;
                g_in.a = 0.22;
                let mut g_out = semantic;
                g_out.a = 0.0;
                renderer.draw_radial_glow(mx, my, 32.0, 24.0, g_in, g_out)?;
                icons::draw_agent_blob(
                    renderer,
                    mx,
                    my,
                    13.0,
                    act.source,
                    act.state,
                    state.live_anim_phase + slot as f32 * 0.7,
                    tokens.accent,
                )?;

                let close_rect = RectF::new(card.x + card.w - 28.0, card.y + 8.0, 20.0, 20.0);
                let close_hover = state.mouse_pos.is_some_and(|(hx, hy)| close_rect.contains(hx, hy));
                if close_hover {
                    renderer.draw_rounded_card(close_rect, 6.0, rgba(255, 255, 255, 0.12), None)?;
                }
                icons::draw_close_x(
                    renderer,
                    close_rect.x + close_rect.w * 0.5,
                    close_rect.y + close_rect.h * 0.5,
                    3.4,
                    if close_hover { tokens.text_primary } else { tokens.text_muted },
                )?;
                state.hit_regions.push(HitRegion {
                    rect: close_rect,
                    action: HitAction::DismissLiveActivity(act_idx),
                });

                let secs = now.saturating_duration_since(act.started).as_secs();
                let elapsed = if secs < 60 {
                    format!("{secs}s")
                } else if secs < 3600 {
                    format!("{}m {:02}s", secs / 60, secs % 60)
                } else {
                    format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
                };
                let tx = card.x + 58.0;
                let timer_w = 52.0;
                let tw = (close_rect.x - tx - timer_w - 8.0).max(80.0);
                let title_str = if pending_approval {
                    format!("{} · Approval required", act.source.label())
                } else { match act
                    .telemetry
                    .project
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    Some(proj) => format!("{}  ·  {}", act.source.label(), proj),
                    None => act.source.label().to_string(),
                } };
                renderer.draw_text(
                    &title_str,
                    &renderer.font_small,
                    RectF::new(tx, card.y + 9.0, tw, 18.0),
                    tokens.text_primary,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    &elapsed,
                    &renderer.font_mono,
                    RectF::new(close_rect.x - timer_w - 4.0, card.y + 9.0, timer_w, 18.0),
                    tokens.text_muted,
                    TextAlign::RightCenter,
                )?;
                let state_label = match act.state {
                    LiveItemState::Working => "Working",
                    LiveItemState::Waiting => "Needs input",
                    LiveItemState::Done => "Done",
                    LiveItemState::Error => "Error",
                    LiveItemState::Info => "Active",
                };
                let sub = act.detail.as_deref().unwrap_or(state_label);
                renderer.draw_text(
                    sub,
                    &renderer.font_micro,
                    RectF::new(tx, card.y + 28.0, (close_rect.x - tx - 8.0).max(80.0), 17.0),
                    semantic,
                    TextAlign::LeftCenter,
                )?;

                let cell_gap = 5.0;
                let cell_w = (card.w - 28.0 - cell_gap * 2.0) / 3.0;
                for (i, (label, value, fraction)) in metrics.iter().enumerate() {
                    let cell = RectF::new(card.x + 14.0 + (i % 3) as f32 * (cell_w + cell_gap), card.y + 48.0 + (i / 3) as f32 * 35.0, cell_w, 31.0);
                    renderer.draw_rounded_card(cell, 7.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
                    renderer.draw_text(label, &renderer.font_micro, RectF::new(cell.x + 7.0, cell.y, cell.w - 14.0, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                    renderer.draw_text(value, &renderer.font_micro, RectF::new(cell.x + 7.0, cell.y + 12.0, cell.w - 14.0, 15.0), tokens.text_primary, TextAlign::LeftCenter)?;
                    if let Some(pct) = fraction {
                        let track = RectF::new(cell.x + 7.0, cell.y + 28.0, cell.w - 14.0, 2.0);
                        renderer.draw_rounded_card(track, 1.0, tokens.card_rim_top, None)?;
                        let fill = track.w * (pct / 100.0).clamp(0.0, 1.0);
                        if fill > 0.0 {
                            let color = if *pct >= 90.0 { rgba(245, 92, 92, 0.96) } else if *pct >= 70.0 { rgba(255, 184, 56, 0.96) } else { accent };
                            renderer.draw_rounded_card(RectF::new(track.x, track.y, fill, track.h), 1.0, color, None)?;
                        }
                    }
                }

                // Bottom action row
                let mut bx = if pending_approval { card.x + card.w - 132.0 } else { card.x + 14.0 };
                let by = card.y + card.h - if pending_approval { 32.0 } else { 26.0 };
                let open_rect = RectF::new(bx, by, 54.0, 20.0);
                let oh = state.mouse_pos.is_some_and(|(hx, hy)| open_rect.contains(hx, hy));
                renderer.draw_rounded_card(
                    open_rect,
                    7.0,
                    if oh { rgba(255, 255, 255, 0.18) } else { rgba(255, 255, 255, 0.08) },
                    Some(tokens.card_rim_top),
                )?;
                renderer.draw_text("Focus", &renderer.font_micro, open_rect, tokens.text_primary, TextAlign::Center)?;
                state.hit_regions.push(HitRegion {
                    rect: open_rect,
                    action: HitAction::OpenLiveActivityTarget(act_idx),
                });
                bx += 60.0;

                let det_rect = RectF::new(bx, by, 62.0, 20.0);
                let dh = state.mouse_pos.is_some_and(|(hx, hy)| det_rect.contains(hx, hy));
                renderer.draw_rounded_card(
                    det_rect,
                    7.0,
                    if dh { rgba(255, 255, 255, 0.14) } else { tokens.surface_sunken },
                    Some(tokens.surface_sunken_rim),
                )?;
                renderer.draw_text("Details ›", &renderer.font_micro, det_rect, tokens.text_secondary, TextAlign::Center)?;
                state.hit_regions.push(HitRegion {
                    rect: det_rect,
                    action: HitAction::OpenAgentDetails(act_idx),
                });
                bx += 68.0;
                if pending_approval { bx = card.x + 14.0; }
                let actions_right = if pending_approval { open_rect.x - 6.0 } else { card.x + card.w - 10.0 };

                for ac in &act.actions {
                    let bw = if pending_approval { 76.0 } else { (ac.label.len() as f32 * 6.0 + 16.0).clamp(50.0, 90.0) };
                    if bx + bw > actions_right {
                        break;
                    }
                    let btn = RectF::new(bx, by, bw, if pending_approval { 26.0 } else { 20.0 });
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
                    renderer.draw_rounded_card(btn, 7.0, bg, Some(rim))?;
                    renderer.draw_text(&ac.label, &renderer.font_micro, btn, fg, TextAlign::Center)?;
                    state.hit_regions.push(HitRegion {
                        rect: btn,
                        action: HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&act.id, &ac.id)),
                    });
                    bx += bw + 6.0;
                }
                Ok(())
            })?;
            y += card_h + card_gap;
        }
        y += 2.0;
    }

    // ── ZONE 2C: Compact Recent Events Ticker (when room allows) ──
    if !state.recent_live_events.is_empty() && y + 48.0 <= area.y + area.h {
        renderer.draw_text(
            "RECENT",
            &renderer.font_micro,
            RectF::new(main_x + 2.0, y, 100.0, 16.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
        let clear_rect = RectF::new(main_x + main_w - 48.0, y, 46.0, 16.0);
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
        y += 20.0;

        for ev in state.recent_live_events.iter().take(3).cloned().collect::<Vec<_>>() {
            let row_h = 26.0;
            if y + row_h > area.y + area.h {
                break;
            }
            let row = RectF::new(main_x, y, main_w, row_h);
            renderer.draw_rounded_card(row, 8.0, tokens.surface_sunken, Some(tokens.surface_sunken_rim))?;
            icons::draw_agent_blob(
                renderer,
                row.x + 16.0,
                row.y + row.h * 0.5,
                5.8,
                ev.source,
                ev.state,
                0.0,
                tokens.accent,
            )?;
            let age = format_relative_age(now.saturating_duration_since(ev.started).as_secs());
            let age_w = 50.0;
            let pending = ev.id.strip_suffix(":notice").and_then(|id| {
                state.live_activities.iter().find(|activity| activity.id == id && activity.is_pending_agent_approval()).cloned()
            });
            let action_w = if pending.is_some() { 116.0 } else { 0.0 };
            let text_w = (row.w - 32.0 - age_w - action_w - 10.0).max(60.0);
            let text = match &ev.detail {
                Some(d) => format!("{}  —  {}", ev.title, d),
                None => ev.title.clone(),
            };
            renderer.draw_text(
                &text,
                &renderer.font_micro,
                RectF::new(row.x + 30.0, row.y, text_w, row.h),
                tokens.text_secondary,
                TextAlign::LeftCenter,
            )?;
            renderer.draw_text(
                &age,
                &renderer.font_micro,
                RectF::new(row.x + row.w - age_w - 8.0, row.y, age_w, row.h),
                tokens.text_muted,
                TextAlign::RightCenter,
            )?;
            if let Some(activity) = pending {
                for (id, label, offset, ink) in [("allow", "Allow", 170.0, rgba(68, 219, 138, 0.94)), ("deny", "Deny", 114.0, rgba(245, 92, 92, 0.92))] {
                    if activity.actions.iter().any(|action| action.id == id) {
                        let button = RectF::new(row.x + row.w - offset, row.y + 3.0, 52.0, 20.0);
                        let hovered = state.mouse_pos.is_some_and(|(x, y)| button.contains(x, y));
                        let mut fill = ink;
                        fill.a = if hovered { 0.35 } else { 0.16 };
                        renderer.draw_rounded_card(button, 6.0, fill, Some(ink))?;
                        renderer.draw_text(label, &renderer.font_micro, button, tokens.text_primary, TextAlign::Center)?;
                        state.hit_regions.push(HitRegion { rect: button, action: HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&activity.id, id)) });
                    }
                }
            }
            y += row_h + 4.0;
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
