use crate::render::{focus, icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, LiveItemState, RectF};
use crate::sys::today::{format_last_updated, read_local_calendar};
use crate::theme::{rgba, ThemeTokens};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::core::Result;

fn gauge_key(ns: u64, id: &str, slot: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ns.hash(&mut h);
    id.hash(&mut h);
    slot.hash(&mut h);
    h.finish()
}

/// Renders Section 6's Today tab. Transitions to the Focus Timer subpage are driven
/// natively by `PanelView::FocusTimer` inside `shell::draw_expanded_shell`.
pub fn draw_today_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let live_t = state.today_live_subview_spring.value.clamp(0.0, 1.0);
    let det_t = state.agent_details_spring.value.clamp(0.0, 1.0);
    let cx = content.x + content.w * 0.5;
    let cy = content.y + content.h * 0.5;
    if state.today_activity_view {
        if state.selected_agent_activity.is_some() {
            let enter = det_t.min(if live_t < 0.999 { live_t } else { 1.0 });
            let dy = (1.0 - enter) * 10.0;
            let scale = 0.982 + 0.018 * enter;
            return renderer.fade(content, enter, || {
                renderer.with_transform(cx, cy, scale, 0.0, dy, || {
                    draw_agent_details(renderer, state, tokens, content)
                })
            });
        }
        let enter = live_t.min(if det_t > 0.001 { 1.0 - det_t * 0.35 } else { 1.0 });
        let dy = (1.0 - live_t) * 10.0 - det_t * 6.0;
        let scale = 0.984 + 0.016 * live_t;
        return renderer.fade(content, enter, || {
            renderer.with_transform(cx, cy, scale, 0.0, dy, || {
                draw_today_live_activity_view(renderer, state, tokens, content)
            })
        });
    }
    let enter = 1.0 - live_t * 0.35;
    let dy = -live_t * 6.0;
    renderer.fade(content, enter, || {
        renderer.with_transform(cx, cy, 0.988 + 0.012 * (1.0 - live_t), 0.0, dy, || {
            draw_today_main(renderer, state, tokens, content, true)
        })
    })
}

fn format_tokens_grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_elapsed_compact(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn friendly_state_label(state: LiveItemState) -> &'static str {
    match state {
        LiveItemState::Working => "Working",
        LiveItemState::Waiting => "Needs input",
        LiveItemState::Done => "Done",
        LiveItemState::Error => "Error",
        LiveItemState::Info => "Active",
    }
}

fn state_semantic_color(
    state: LiveItemState,
    accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    match state {
        LiveItemState::Waiting => rgba(255, 184, 56, 0.96),
        LiveItemState::Done => rgba(68, 219, 138, 0.96),
        LiveItemState::Error => rgba(245, 92, 92, 0.96),
        LiveItemState::Working | LiveItemState::Info => accent,
    }
}

fn resolve_activity_limits(
    state: &AppState,
    activity: &crate::state::LiveActivity,
    now_unix: u64,
) -> Vec<LimitDisplay> {
    let t = &activity.telemetry;
    let usage = state
        .live
        .agents
        .usage
        .iter()
        .find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == activity.source);
    let parse_reset = |raw: &Option<String>| -> Option<String> {
        let value = raw.as_deref()?;
        if let Some(epoch) = value.strip_prefix("Unix time ").and_then(|s| s.parse::<u64>().ok()) {
            Some(crate::sys::agents::format_reset_countdown(epoch, now_unix))
        } else {
            let trimmed = value.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
        }
    };
    let mut out = Vec::new();
    for (snapshot, reported_pct, reported_reset, fallback) in [
        (usage.and_then(|u| u.primary_limit.as_ref()), t.limit_percent, &t.limit_reset, "5h"),
        (usage.and_then(|u| u.secondary_limit.as_ref()), t.secondary_limit_percent, &t.secondary_limit_reset, "7d"),
    ] {
        if let Some(pct) = snapshot.map(|p| p.used_percent).or(reported_pct).filter(|p| p.is_finite()) {
            let label = snapshot.map_or(fallback, |p| p.label.as_str()).to_string();
            let reset = snapshot
                .and_then(|p| p.resets_at_unix)
                .map(|at| crate::sys::agents::format_reset_countdown(at, now_unix))
                .or_else(|| parse_reset(reported_reset));
            out.push(LimitDisplay { label, reset, pct });
        }
    }
    out
}

fn draw_agent_details(renderer: &GlassRenderer, state: &mut AppState, tokens: &ThemeTokens, content: RectF) -> Result<()> {
    let act_idx_opt = state
        .live_activities
        .iter()
        .position(|a| Some(&a.id) == state.selected_agent_activity.as_ref());
    let activity_opt = act_idx_opt.map(|i| state.live_activities[i].clone());

    // Header bar (30 DIP)
    let header_h = 30.0;
    let back = RectF::new(content.x, content.y, 72.0, header_h);
    let back_hover = state.hover_t(HitAction::CloseAgentDetails);
    let back_press = state.press_t(HitAction::CloseAgentDetails);
    renderer.with_transform(
        back.x + back.w * 0.5,
        back.y + back.h * 0.5,
        1.0 - back_press * 0.055,
        0.0,
        0.0,
        || -> Result<()> {
            renderer.draw_rounded_card(
                back,
                9.0,
                lerp_color(tokens.surface_sunken, rgba(255, 255, 255, 0.14), back_hover),
                Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, back_hover * 0.7)),
            )?;
            renderer.draw_text(
                "‹  Live",
                &renderer.font_micro,
                back,
                lerp_color(tokens.text_secondary, tokens.text_primary, back_hover),
                TextAlign::Center,
            )
        },
    )?;
    state.hit_regions.push(HitRegion { rect: back, action: HitAction::CloseAgentDetails });

    // Segmented Overview | Timeline toggle (StretchyPill)
    let seg_w = 152.0;
    let seg_rect = RectF::new(content.x + content.w - seg_w, content.y, seg_w, header_h);
    renderer.draw_sunken_field(seg_rect, 9.0, tokens)?;
    let pad = 3.0;
    let slot_w = (seg_rect.w - pad * 2.0) * 0.5;
    let slot_h = seg_rect.h - pad * 2.0;
    let ovw_slot = RectF::new(seg_rect.x + pad, seg_rect.y + pad, slot_w, slot_h);
    let tml_slot = RectF::new(ovw_slot.x + slot_w, seg_rect.y + pad, slot_w, slot_h);
    let (ps, pe) = state.agent_details_pill.span();
    let ps = ps.clamp(0.0, 2.0);
    let pe = pe.clamp(ps, 2.0);
    renderer.draw_selection_pill(
        RectF::new(ovw_slot.x + slot_w * ps, ovw_slot.y, slot_w * (pe - ps).max(0.2), slot_h),
        tokens,
    )?;
    let center = state.agent_details_pill.center_slot();
    let seg_hover = state.hover_t(HitAction::ToggleAgentTimeline);
    let seg_press = state.press_t(HitAction::ToggleAgentTimeline);
    for (idx, (slot, label, is_timeline)) in [
        (ovw_slot, "Overview", false),
        (tml_slot, "Timeline", true),
    ]
    .into_iter()
    .enumerate()
    {
        let prox = (1.0 - (center - idx as f32).abs()).clamp(0.0, 1.0);
        let active = state.agent_timeline == is_timeline;
        if !active && seg_hover > 0.01 {
            let mut fill = tokens.nav_pill_hover;
            fill.a *= seg_hover;
            renderer.draw_rounded_card(slot, 6.5, fill, None)?;
        }
        renderer.with_transform(
            slot.x + slot.w * 0.5,
            slot.y + slot.h * 0.5,
            if !active { 1.0 - seg_press * 0.05 } else { 1.0 },
            0.0,
            0.0,
            || {
                renderer.draw_text(
                    label,
                    &renderer.font_micro,
                    slot,
                    lerp_color(tokens.text_muted, tokens.text_primary, prox.max(seg_hover * 0.45)),
                    TextAlign::Center,
                )
            },
        )?;
        if !active {
            state.hit_regions.push(HitRegion {
                rect: slot,
                action: HitAction::ToggleAgentTimeline,
            });
        }
    }

    // Focus shortcut button to the left of the segmented control
    let mut header_right = seg_rect.x - 10.0;
    if let Some(act_idx) = act_idx_opt {
        let focus_action = HitAction::OpenLiveActivityTarget(act_idx);
        let focus_w = 56.0;
        let focus_rect = RectF::new(seg_rect.x - 8.0 - focus_w, content.y + 1.0, focus_w, header_h - 2.0);
        let fh = state.hover_t(focus_action);
        let fp = state.press_t(focus_action);
        renderer.with_transform(
            focus_rect.x + focus_rect.w * 0.5,
            focus_rect.y + focus_rect.h * 0.5,
            1.0 - fp * 0.055,
            0.0,
            0.0,
            || -> Result<()> {
                renderer.draw_rounded_card(
                    focus_rect,
                    8.0,
                    lerp_color(rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.17), fh),
                    Some(lerp_color(rgba(255, 255, 255, 0.11), rgba(255, 255, 255, 0.22), fh)),
                )?;
                renderer.draw_text("Focus", &renderer.font_micro, focus_rect, tokens.text_primary, TextAlign::Center)
            },
        )?;
        state.hit_regions.push(HitRegion {
            rect: focus_rect,
            action: focus_action,
        });
        header_right = focus_rect.x - 10.0;
    }

    // Agent identity in header
    if let Some(a) = &activity_opt {
        let accent = a.source.mascot_color(tokens.accent);
        let semantic = state_semantic_color(a.state, accent);
        let bx = back.x + back.w + 26.0;
        let by = content.y + header_h * 0.5;
        let mut g_in = semantic;
        g_in.a = 0.22;
        let mut g_out = semantic;
        g_out.a = 0.0;
        renderer.draw_radial_glow(bx, by, 22.0, 16.0, g_in, g_out)?;
        icons::draw_agent_blob(
            renderer,
            bx,
            by,
            10.5,
            a.source,
            a.state,
            state.live_anim_phase,
            tokens.accent,
        )?;
        let name_x = bx + 20.0;
        let name = a.source.label();
        let name_w = renderer.measure_text_width(name, &renderer.font_title);
        renderer.draw_text(
            name,
            &renderer.font_title,
            RectF::new(name_x, content.y, name_w + 4.0, header_h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;
        let status_label = friendly_state_label(a.state);
        let badge_w = (renderer.measure_text_width(status_label, &renderer.font_micro) + 14.0).max(52.0);
        if name_x + name_w + 10.0 + badge_w <= header_right {
            let badge = RectF::new(name_x + name_w + 10.0, content.y + 6.0, badge_w, 18.0);
            let mut badge_bg = semantic;
            badge_bg.a = 0.16;
            let mut badge_rim = semantic;
            badge_rim.a = 0.36;
            renderer.draw_rounded_card(badge, 6.0, badge_bg, Some(badge_rim))?;
            renderer.draw_text(
                status_label,
                &renderer.font_micro,
                badge,
                lerp_color(semantic, tokens.text_primary, 0.28),
                TextAlign::Center,
            )?;
        }
    }

    let body_y = content.y + header_h + 12.0;
    let body_h = (content.y + content.h - body_y).max(120.0);

    // ── TIMELINE TAB ──
    if state.agent_timeline {
        let tml_enter = state.agent_timeline_spring.value.clamp(0.0, 1.0);
        let slide_dx = (1.0 - tml_enter) * 18.0 + state.agent_timeline_page_slide.value * 24.0;
        let entries_opt = state
            .selected_agent_activity
            .as_ref()
            .and_then(|id| state.agent_history.get(id));
        let count = entries_opt.map_or(0, Vec::len);
        let per_page = 7usize;
        let page_count = count.saturating_sub(1) / per_page + 1;
        let page = state.agent_timeline_page.min(page_count - 1);
        let footer_h = 28.0;
        let list_card = RectF::new(content.x, body_y, content.w, (body_h - footer_h - 8.0).max(100.0));
        renderer.fade(list_card, tml_enter, || -> Result<()> {
            renderer.with_transform(list_card.x + list_card.w * 0.5, list_card.y + list_card.h * 0.5, 1.0, slide_dx, 0.0, || -> Result<()> {
                draw_card_surface(renderer, list_card, tokens, false)?;

                if let Some(entries) = entries_opt.filter(|e| !e.is_empty()) {
                    let visible: Vec<_> = entries.iter().rev().skip(page * per_page).take(per_page).collect();
                    let row_h = ((list_card.h - 16.0) / per_page as f32).clamp(28.0, 42.0);
                    let spine_x = list_card.x + 22.0;
                    if visible.len() > 1 {
                        let y1 = list_card.y + 8.0 + row_h * 0.5;
                        let y2 = list_card.y + 8.0 + (visible.len() - 1) as f32 * row_h + row_h * 0.5;
                        draw_hairline(renderer, spine_x, y1, spine_x, y2, rgba(255, 255, 255, 0.12))?;
                    }
                    let accent = activity_opt
                        .as_ref()
                        .map_or(tokens.accent, |a| a.source.mascot_color(tokens.accent));
                    for (i, entry) in visible.iter().enumerate() {
                        let ry = list_card.y + 8.0 + i as f32 * row_h;
                        if i > 0 {
                            draw_hairline(
                                renderer,
                                list_card.x + 40.0,
                                ry,
                                list_card.x + list_card.w - 14.0,
                                ry,
                                rgba(255, 255, 255, 0.055),
                            )?;
                        }
                        let dot_col = state_semantic_color(entry.state, accent);
                        renderer.draw_rounded_card(
                            RectF::new(spine_x - 3.5, ry + row_h * 0.5 - 3.5, 7.0, 7.0),
                            3.5,
                            dot_col,
                            None,
                        )?;
                        let st_label = friendly_state_label(entry.state);
                        let st_w = (renderer.measure_text_width(st_label, &renderer.font_micro) + 12.0).clamp(48.0, 82.0);
                        let tag = RectF::new(list_card.x + 40.0, ry + (row_h - 17.0) * 0.5, st_w, 17.0);
                        let mut tag_bg = dot_col;
                        tag_bg.a = 0.14;
                        renderer.draw_rounded_card(tag, 5.0, tag_bg, None)?;
                        renderer.draw_text(
                            st_label,
                            &renderer.font_micro,
                            tag,
                            lerp_color(dot_col, tokens.text_primary, 0.25),
                            TextAlign::Center,
                        )?;
                        let age_w = 64.0;
                        let text_x = tag.x + tag.w + 10.0;
                        let text_w = (list_card.x + list_card.w - 16.0 - age_w - text_x).max(60.0);
                        renderer.draw_text(
                            &entry.detail,
                            &renderer.font_small,
                            RectF::new(text_x, ry, text_w, row_h),
                            tokens.text_primary,
                            TextAlign::LeftCenter,
                        )?;
                        renderer.draw_text(
                            &format_relative_age(entry.at.elapsed().as_secs()),
                            &renderer.font_mono,
                            RectF::new(list_card.x + list_card.w - 16.0 - age_w, ry, age_w, row_h),
                            tokens.text_muted,
                            TextAlign::RightCenter,
                        )?;
                    }
                } else {
                    renderer.draw_text(
                        "No timeline events recorded for this session yet.",
                        &renderer.font_small,
                        list_card,
                        tokens.text_muted,
                        TextAlign::Center,
                    )?;
                }
                Ok(())
            })
        })?;

        // Bottom paging footer
        let fy = content.y + content.h - footer_h;
        renderer.draw_text(
            &format!("Page {} of {page_count}", page + 1),
            &renderer.font_micro,
            RectF::new(content.x, fy, content.w, footer_h),
            tokens.text_muted,
            TextAlign::Center,
        )?;
        for (x, label, step) in [
            (content.x, "‹  Newer", -1),
            (content.x + content.w - 82.0, "Older  ›", 1),
        ] {
            if (step < 0 && page > 0) || (step > 0 && page + 1 < page_count) {
                let action = HitAction::AgentTimelinePage(step);
                let rect = RectF::new(x, fy + 2.0, 82.0, 24.0);
                let hovered = state.hover_t(action);
                let pressed = state.press_t(action);
                renderer.with_transform(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, 1.0 - pressed * 0.055, 0.0, 0.0, || -> Result<()> {
                    renderer.draw_rounded_card(
                        rect,
                        7.0,
                        lerp_color(tokens.surface_sunken, rgba(255, 255, 255, 0.14), hovered),
                        Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, hovered * 0.7)),
                    )?;
                    renderer.draw_text(
                        label,
                        &renderer.font_micro,
                        rect,
                        lerp_color(tokens.text_secondary, tokens.text_primary, hovered),
                        TextAlign::Center,
                    )
                })?;
                state.hit_regions.push(HitRegion { rect, action });
            }
        }
        return Ok(());
    }

    // ── OVERVIEW TAB (Adaptive Dashboard) ──
    let Some(a) = activity_opt else {
        let empty = RectF::new(content.x, body_y, content.w, 96.0);
        draw_card_surface(renderer, empty, tokens, false)?;
        renderer.draw_text(
            "This session is no longer active.",
            &renderer.font_small,
            empty,
            tokens.text_secondary,
            TextAlign::Center,
        )?;
        return Ok(());
    };
    let t = &a.telemetry;
    let accent = a.source.mascot_color(tokens.accent);
    let semantic = state_semantic_color(a.state, accent);
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let limits = resolve_activity_limits(state, &a, now_unix);
    let tokens_list: Vec<(&str, u64)> = [
        ("Input", t.input_tokens),
        ("Output", t.output_tokens),
        ("Cached", t.cached_tokens),
    ]
    .into_iter()
    .filter_map(|(label, val)| val.map(|n| (label, n)))
    .collect();
    let ctx_pct = t.context_percent.filter(|p| p.is_finite());
    let plan_pct = a.progress.filter(|p| p.is_finite()).map(|p| (p * 100.0).clamp(0.0, 100.0));
    let has_context = ctx_pct.is_some() || plan_pct.is_some();
    let has_tokens = !tokens_list.is_empty();
    let has_limits = !limits.is_empty();
    let project_str = t.project.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let session_str = t.session.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let model_str = t.model.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let has_identity = project_str.is_some() || session_str.is_some() || model_str.is_some();

    let gap = 12.0;
    let mut y = body_y;

    // Row 1: Active Task + Optional Context/Plan Arc Gauge
    let row1_h = if has_context { 104.0 } else { 96.0 };
    let (task_card, ctx_card) = if has_context {
        let task_w = ((content.w - gap) * 0.62).round();
        (
            RectF::new(content.x, y, task_w, row1_h),
            Some(RectF::new(content.x + task_w + gap, y, content.w - task_w - gap, row1_h)),
        )
    } else {
        (RectF::new(content.x, y, content.w, row1_h), None)
    };

    draw_card_surface(renderer, task_card, tokens, a.is_pending_agent_approval())?;
    renderer.draw_rounded_card(
        RectF::new(task_card.x + 1.5, task_card.y + 14.0, 3.0, task_card.h - 28.0),
        1.5,
        semantic,
        None,
    )?;
    let tx = task_card.x + 16.0;
    let tw = task_card.w - 30.0;
    renderer.draw_text(
        "ACTIVE TASK",
        &renderer.font_micro,
        RectF::new(tx, task_card.y + 10.0, 120.0, 14.0),
        tokens.text_muted,
        TextAlign::LeftCenter,
    )?;
    renderer.draw_text(
        &format_elapsed_compact(a.started.elapsed().as_secs()),
        &renderer.font_mono,
        RectF::new(tx + tw - 80.0, task_card.y + 10.0, 80.0, 14.0),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;
    let mut act_x = tx;
    let act_y = task_card.y + 31.0;
    if let Some(tool) = t.tool.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let tag_w = (renderer.measure_text_width(tool, &renderer.font_micro) + 12.0).clamp(36.0, 108.0);
        let tag = RectF::new(act_x, act_y + 1.0, tag_w, 17.0);
        let mut bg = semantic;
        bg.a = 0.16;
        renderer.draw_rounded_card(tag, 5.0, bg, None)?;
        renderer.draw_text(tool, &renderer.font_micro, tag, lerp_color(semantic, tokens.text_primary, 0.30), TextAlign::Center)?;
        act_x += tag_w + 8.0;
    }
    let detail_text = a
        .detail
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| friendly_state_label(a.state));
    renderer.draw_text_wrapped(
        detail_text,
        &renderer.font_body,
        RectF::new(act_x, act_y - 1.0, (tx + tw - act_x).max(60.0), 40.0),
        if a.state == LiveItemState::Waiting { rgba(255, 198, 92, 0.96) } else { tokens.text_primary },
    )?;
    renderer.draw_text(
        &format!("Updated {}", format_relative_age(a.updated.elapsed().as_secs())),
        &renderer.font_micro,
        RectF::new(tx, task_card.y + task_card.h - 22.0, tw, 14.0),
        rgba(168, 178, 198, 0.62),
        TextAlign::LeftCenter,
    )?;

    if let Some(cc) = ctx_card {
        draw_card_surface(renderer, cc, tokens, false)?;
        let (ring_title, ring_pct, is_plan) = match (ctx_pct, plan_pct) {
            (Some(c), _) => ("CONTEXT USED", c, false),
            (None, Some(p)) => ("PLAN PROGRESS", p, true),
            (None, None) => unreachable!(),
        };
        let r = 28.0;
        let cx = cc.x + 18.0 + r;
        let cy = cc.y + cc.h * 0.5;
        let ring_col = if is_plan { plan_accent(ring_pct, accent) } else { limit_accent(ring_pct, accent) };
        let anim_ring_pct = state.smooth_agent_gauge_from_zero(gauge_key(10, &a.id, 0), ring_pct);
        draw_semicircle_arc(renderer, cx, cy, r, 0.0, std::f32::consts::TAU, 1.0, 5.0, rgba(255, 255, 255, 0.10))?;
        draw_semicircle_arc(
            renderer,
            cx,
            cy,
            r,
            -std::f32::consts::FRAC_PI_2,
            std::f32::consts::FRAC_PI_2 * 3.0,
            (anim_ring_pct / 100.0).clamp(0.0, 1.0),
            5.0,
            ring_col,
        )?;
        renderer.draw_text(
            &format!("{anim_ring_pct:.0}%"),
            &renderer.font_label,
            RectF::new(cx - r, cy - 12.0, r * 2.0, 24.0),
            tokens.text_primary,
            TextAlign::Center,
        )?;
        let rx = cx + r + 16.0;
        let rw = (cc.x + cc.w - 16.0 - rx).max(40.0);
        let top_y = if ctx_pct.is_some() && plan_pct.is_some() { cc.y + 18.0 } else { cc.y + 28.0 };
        renderer.draw_text(
            ring_title,
            &renderer.font_micro,
            RectF::new(rx, top_y, rw, 14.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
        let ring_sub = if is_plan {
            format!("{ring_pct:.0}% complete")
        } else {
            format!("{ring_pct:.1}% used")
        };
        renderer.draw_text(
            &ring_sub,
            &renderer.font_title,
            RectF::new(rx, top_y + 14.0, rw, 22.0),
            if is_plan {
                if ring_pct >= 99.5 { ring_col } else { tokens.text_primary }
            } else if ring_pct >= 70.0 {
                ring_col
            } else {
                tokens.text_primary
            },
            TextAlign::LeftCenter,
        )?;
        if ctx_pct.is_some() {
            if let Some(plan) = plan_pct {
                let anim_plan = state.smooth_agent_gauge_from_zero(gauge_key(10, &a.id, 1), plan);
                let py = top_y + 42.0;
                renderer.draw_text(
                    "Plan",
                    &renderer.font_micro,
                    RectF::new(rx, py, 36.0, 13.0),
                    tokens.text_muted,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    &format!("{plan:.0}%"),
                    &renderer.font_micro,
                    RectF::new(rx + rw - 36.0, py, 36.0, 13.0),
                    tokens.text_secondary,
                    TextAlign::RightCenter,
                )?;
                draw_meter_bar(renderer, RectF::new(rx, py + 16.0, rw, 3.0), anim_plan, plan_accent(plan, accent))?;
            } else {
                renderer.draw_text(
                    &format!("{:.0}% remaining", (100.0 - ring_pct).max(0.0)),
                    &renderer.font_micro,
                    RectF::new(rx, top_y + 38.0, rw, 14.0),
                    rgba(168, 178, 198, 0.62),
                    TextAlign::LeftCenter,
                )?;
            }
        }
    }
    y += row1_h + gap;

    // Row 2: Token Usage &/or Rate Limits (collapses cleanly when absent)
    if has_tokens || has_limits {
        let row2_h = 114.0;
        let (tok_card, lim_card) = if has_tokens && has_limits {
            let tok_w = ((content.w - gap) * 0.57).round();
            (
                Some(RectF::new(content.x, y, tok_w, row2_h)),
                Some(RectF::new(content.x + tok_w + gap, y, content.w - tok_w - gap, row2_h)),
            )
        } else if has_tokens {
            (Some(RectF::new(content.x, y, content.w, row2_h)), None)
        } else {
            (None, Some(RectF::new(content.x, y, content.w, row2_h)))
        };

        if let Some(tc) = tok_card {
            draw_card_surface(renderer, tc, tokens, false)?;
            let ix = tc.x + 16.0;
            let iw = tc.w - 32.0;
            renderer.draw_text(
                "TOKEN USAGE",
                &renderer.font_micro,
                RectF::new(ix, tc.y + 11.0, iw, 14.0),
                tokens.text_muted,
                TextAlign::LeftCenter,
            )?;
            let col_w = iw / tokens_list.len() as f32;
            let col_y = tc.y + 30.0;
            for (i, (label, raw_count)) in tokens_list.iter().enumerate() {
                let cx = ix + i as f32 * col_w;
                let compact = crate::sys::agents::format_tokens_compact(*raw_count);
                renderer.draw_text(
                    &compact,
                    &renderer.font_big,
                    RectF::new(cx, col_y, col_w - 6.0, 26.0),
                    tokens.text_primary,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    label,
                    &renderer.font_micro,
                    RectF::new(cx, col_y + 26.0, col_w - 6.0, 14.0),
                    tokens.text_secondary,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    &format_tokens_grouped(*raw_count),
                    &renderer.font_micro,
                    RectF::new(cx, col_y + 39.0, col_w - 6.0, 13.0),
                    rgba(168, 178, 198, 0.56),
                    TextAlign::LeftCenter,
                )?;
            }
            if let (Some(inp), Some(cac)) = (t.input_tokens.filter(|&n| n > 0), t.cached_tokens) {
                let hit_pct = ((cac as f64 / inp as f64) * 100.0).clamp(0.0, 100.0) as f32;
                let anim_hit = state.smooth_agent_gauge_from_zero(gauge_key(11, &a.id, 0), hit_pct);
                let hy = tc.y + tc.h - 26.0;
                renderer.draw_text(
                    "Cache hit ratio",
                    &renderer.font_micro,
                    RectF::new(ix, hy, 110.0, 13.0),
                    tokens.text_muted,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    &format!("{anim_hit:.0}%"),
                    &renderer.font_micro,
                    RectF::new(ix + iw - 42.0, hy, 42.0, 13.0),
                    tokens.text_primary,
                    TextAlign::RightCenter,
                )?;
                draw_meter_bar(renderer, RectF::new(ix, hy + 16.0, iw, 3.0), anim_hit, accent)?;
            }
        }

        if let Some(lc) = lim_card {
            draw_card_surface(renderer, lc, tokens, false)?;
            let ix = lc.x + 16.0;
            let iw = lc.w - 32.0;
            renderer.draw_text(
                "RATE LIMITS",
                &renderer.font_micro,
                RectF::new(ix, lc.y + 11.0, iw, 14.0),
                tokens.text_muted,
                TextAlign::LeftCenter,
            )?;
            let side_by_side = lc.w > 420.0 && limits.len() == 2;
            for (i, lim) in limits.iter().enumerate() {
                let (lx, ly, lw) = if side_by_side {
                    let g = 24.0;
                    let w = (iw - g) * 0.5;
                    (ix + i as f32 * (w + g), lc.y + 38.0, w)
                } else {
                    (ix, lc.y + 31.0 + i as f32 * 40.0, iw)
                };
                let bar_col = limit_accent(lim.pct, accent);
                renderer.draw_text(
                    &format!("{} window", lim.label),
                    &renderer.font_small,
                    RectF::new(lx, ly, lw - 46.0, 16.0),
                    tokens.text_secondary,
                    TextAlign::LeftCenter,
                )?;
                renderer.draw_text(
                    &format!("{:.0}%", lim.pct),
                    &renderer.font_label,
                    RectF::new(lx + lw - 44.0, ly, 44.0, 16.0),
                    if lim.pct >= 70.0 { bar_col } else { tokens.text_primary },
                    TextAlign::RightCenter,
                )?;
                let anim_lim = state.smooth_agent_gauge_from_zero(gauge_key(12, &a.id, i as u64), lim.pct);
                draw_meter_bar(renderer, RectF::new(lx, ly + 20.0, lw, 4.0), anim_lim, bar_col)?;
                if let Some(reset) = &lim.reset {
                    renderer.draw_text(
                        &format!("Resets in {reset}"),
                        &renderer.font_micro,
                        RectF::new(lx, ly + 26.0, lw, 13.0),
                        rgba(168, 178, 198, 0.58),
                        TextAlign::LeftCenter,
                    )?;
                }
            }
        }
        y += row2_h + gap;
    }

    // Row 3: Prominent Project & Session Identity Card
    if has_identity {
        let row3_h = if project_str.is_some() || session_str.is_some() { 86.0 } else { 58.0 };
        let id_card = RectF::new(content.x, y, content.w, row3_h);
        draw_card_surface(renderer, id_card, tokens, false)?;
        let ix = id_card.x + 16.0;
        let iw = id_card.w - 32.0;

        match (project_str, session_str, model_str) {
            (Some(proj), Some(sess), model) => {
                let left_w = (iw * 0.52).round();
                let div_x = ix + left_w + 14.0;
                draw_hairline(renderer, div_x, id_card.y + 14.0, div_x, id_card.y + id_card.h - 14.0, rgba(255, 255, 255, 0.08))?;
                let rx = div_x + 16.0;
                let rw = ix + iw - rx;

                // PROJECT (dominant)
                renderer.draw_text("PROJECT", &renderer.font_micro, RectF::new(ix, id_card.y + 12.0, left_w, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(project_basename(proj), &renderer.font_title, RectF::new(ix, id_card.y + 27.0, left_w, 22.0), tokens.text_primary, TextAlign::LeftCenter)?;
                renderer.draw_text(proj, &renderer.font_small, RectF::new(ix, id_card.y + 52.0, left_w, 18.0), tokens.text_secondary, TextAlign::LeftCenter)?;

                // SESSION ID (prominent mono) + Model
                renderer.draw_text("SESSION ID", &renderer.font_micro, RectF::new(rx, id_card.y + 12.0, rw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(sess, &renderer.font_mono, RectF::new(rx, id_card.y + 28.0, rw, 20.0), tokens.text_primary, TextAlign::LeftCenter)?;
                if let Some(m) = model {
                    renderer.draw_text(&format!("Model  ·  {m}"), &renderer.font_small, RectF::new(rx, id_card.y + 52.0, rw, 18.0), tokens.text_secondary, TextAlign::LeftCenter)?;
                }
            }
            (Some(proj), None, Some(m)) => {
                let left_w = (iw * 0.62).round();
                let div_x = ix + left_w + 14.0;
                draw_hairline(renderer, div_x, id_card.y + 14.0, div_x, id_card.y + id_card.h - 14.0, rgba(255, 255, 255, 0.08))?;
                let rx = div_x + 16.0;
                let rw = ix + iw - rx;

                renderer.draw_text("PROJECT", &renderer.font_micro, RectF::new(ix, id_card.y + 12.0, left_w, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(project_basename(proj), &renderer.font_title, RectF::new(ix, id_card.y + 27.0, left_w, 22.0), tokens.text_primary, TextAlign::LeftCenter)?;
                renderer.draw_text(proj, &renderer.font_small, RectF::new(ix, id_card.y + 52.0, left_w, 18.0), tokens.text_secondary, TextAlign::LeftCenter)?;

                renderer.draw_text("MODEL", &renderer.font_micro, RectF::new(rx, id_card.y + 12.0, rw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(m, &renderer.font_title, RectF::new(rx, id_card.y + 32.0, rw, 24.0), tokens.text_primary, TextAlign::LeftCenter)?;
            }
            (None, Some(sess), Some(m)) => {
                let left_w = (iw * 0.62).round();
                let div_x = ix + left_w + 14.0;
                draw_hairline(renderer, div_x, id_card.y + 14.0, div_x, id_card.y + id_card.h - 14.0, rgba(255, 255, 255, 0.08))?;
                let rx = div_x + 16.0;
                let rw = ix + iw - rx;

                renderer.draw_text("SESSION ID", &renderer.font_micro, RectF::new(ix, id_card.y + 12.0, left_w, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(sess, &renderer.font_mono, RectF::new(ix, id_card.y + 32.0, left_w, 24.0), tokens.text_primary, TextAlign::LeftCenter)?;

                renderer.draw_text("MODEL", &renderer.font_micro, RectF::new(rx, id_card.y + 12.0, rw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(m, &renderer.font_title, RectF::new(rx, id_card.y + 32.0, rw, 24.0), tokens.text_primary, TextAlign::LeftCenter)?;
            }
            (Some(proj), None, None) => {
                renderer.draw_text("PROJECT", &renderer.font_micro, RectF::new(ix, id_card.y + 12.0, iw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(project_basename(proj), &renderer.font_title, RectF::new(ix, id_card.y + 27.0, iw, 22.0), tokens.text_primary, TextAlign::LeftCenter)?;
                renderer.draw_text(proj, &renderer.font_small, RectF::new(ix, id_card.y + 52.0, iw, 18.0), tokens.text_secondary, TextAlign::LeftCenter)?;
            }
            (None, Some(sess), None) => {
                renderer.draw_text("SESSION ID", &renderer.font_micro, RectF::new(ix, id_card.y + 12.0, iw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(sess, &renderer.font_mono, RectF::new(ix, id_card.y + 32.0, iw, 24.0), tokens.text_primary, TextAlign::LeftCenter)?;
            }
            (None, None, Some(m)) => {
                renderer.draw_text("MODEL", &renderer.font_micro, RectF::new(ix, id_card.y + 10.0, iw, 13.0), tokens.text_muted, TextAlign::LeftCenter)?;
                renderer.draw_text(m, &renderer.font_title, RectF::new(ix, id_card.y + 24.0, iw, 22.0), tokens.text_primary, TextAlign::LeftCenter)?;
            }
            (None, None, None) => {}
        }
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

fn project_basename(path: &str) -> &str {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .find(|seg| !seg.is_empty())
        .unwrap_or(trimmed)
}

fn plan_accent(
    pct: f32,
    fallback: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    let green = rgba(68, 219, 138, 0.96);
    if pct >= 99.5 {
        green
    } else if pct >= 70.0 {
        let t = ((pct - 70.0) / 30.0).clamp(0.0, 1.0);
        lerp_color(fallback, green, t)
    } else {
        fallback
    }
}

fn limit_accent(
    pct: f32,
    fallback: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    if pct >= 90.0 {
        rgba(245, 92, 92, 0.96)
    } else if pct >= 70.0 {
        rgba(255, 184, 56, 0.96)
    } else {
        fallback
    }
}

fn draw_hairline(
    renderer: &GlassRenderer,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    unsafe {
        let brush = renderer.solid_brush(color)?;
        renderer.rt.DrawLine(
            D2D_POINT_2F { x: x1, y: y1 },
            D2D_POINT_2F { x: x2, y: y2 },
            &brush,
            1.0,
            None,
        );
    }
    Ok(())
}

fn draw_card_surface(
    renderer: &GlassRenderer,
    card: RectF,
    tokens: &ThemeTokens,
    pending_approval: bool,
) -> Result<()> {
    if tokens.oled_t < 0.99 {
        renderer.draw_glass_card(
            card,
            13.0,
            tokens.card_top,
            tokens.card_bottom,
            if pending_approval { rgba(255, 184, 56, 0.34) } else { tokens.card_rim_top },
            tokens.card_rim_bottom,
        )?;
    }
    if tokens.oled_t > 0.01 {
        let fill = rgba(255, 255, 255, 0.036 * tokens.oled_t);
        let rim = if pending_approval {
            rgba(255, 184, 56, 0.38 * tokens.oled_t)
        } else {
            rgba(255, 255, 255, 0.085 * tokens.oled_t)
        };
        renderer.draw_rounded_card(card, 13.0, fill, Some(rim))?;
    }
    Ok(())
}

fn draw_meter_bar(
    renderer: &GlassRenderer,
    track: RectF,
    pct: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    let radius = track.h * 0.5;
    renderer.draw_rounded_card(track, radius, rgba(255, 255, 255, 0.095), None)?;
    let clamped = (pct / 100.0).clamp(0.0, 1.0);
    if clamped > 0.0 {
        let fill_w = (track.w * clamped).max(track.h.min(track.w));
        renderer.draw_rounded_card(
            RectF::new(track.x, track.y, fill_w.min(track.w), track.h),
            radius,
            color,
            None,
        )?;
    }
    Ok(())
}

struct LimitDisplay {
    label: String,
    reset: Option<String>,
    pct: f32,
}

fn draw_working_agent_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    act_idx: usize,
    act: &crate::state::LiveActivity,
    limits: &[LimitDisplay],
    card: RectF,
    slot: usize,
    now: Instant,
) -> Result<()> {
    let pending_approval = act.is_pending_agent_approval();
    let accent = act.source.mascot_color(tokens.accent);
    let semantic = match act.state {
        LiveItemState::Waiting => rgba(255, 184, 56, 0.96),
        LiveItemState::Done => rgba(68, 219, 138, 0.96),
        LiveItemState::Error => rgba(245, 92, 92, 0.96),
        LiveItemState::Working | LiveItemState::Info => accent,
    };
    let hairline_col = rgba(255, 255, 255, 0.075);
    let pad_x = 14.0;
    let inner_x = card.x + pad_x;
    let inner_w = card.w - pad_x * 2.0;

    draw_card_surface(renderer, card, tokens, pending_approval)?;

    // Left semantic accent rail
    renderer.draw_rounded_card(
        RectF::new(card.x + 1.5, card.y + 12.0, 3.0, (card.h - 24.0).max(8.0)),
        1.5,
        semantic,
        None,
    )?;

    // Band 1: Identity, live status & dismiss
    let mx = card.x + 30.0;
    let my = card.y + if pending_approval { 30.0 } else { 29.0 };
    let mut g_in = semantic;
    g_in.a = 0.22;
    let mut g_out = semantic;
    g_out.a = 0.0;
    renderer.draw_radial_glow(mx, my, 28.0, 22.0, g_in, g_out)?;
    icons::draw_agent_blob(
        renderer,
        mx,
        my,
        12.5,
        act.source,
        act.state,
        state.live_anim_phase + slot as f32 * 0.7,
        tokens.accent,
    )?;

    let close_action = HitAction::DismissLiveActivity(act_idx);
    let close_rect = RectF::new(card.x + card.w - 28.0, card.y + 9.0, 20.0, 20.0);
    let close_hover = state.hover_t(close_action);
    let close_press = state.press_t(close_action);
    renderer.with_transform(close_rect.x + close_rect.w * 0.5, close_rect.y + close_rect.h * 0.5, 1.0 - close_press * 0.12, 0.0, 0.0, || -> Result<()> {
        if close_hover > 0.01 {
            renderer.draw_rounded_card(close_rect, 6.0, rgba(255, 255, 255, 0.13 * close_hover), None)?;
        }
        icons::draw_close_x(
            renderer,
            close_rect.x + close_rect.w * 0.5,
            close_rect.y + close_rect.h * 0.5,
            3.4,
            lerp_color(tokens.text_muted, tokens.text_primary, close_hover),
        )
    })?;
    state.hit_regions.push(HitRegion {
        rect: close_rect,
        action: close_action,
    });

    let secs = now.saturating_duration_since(act.started).as_secs();
    let elapsed = if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    };

    let tx = card.x + 54.0;
    let title_y = card.y + 10.0;
    let title_h = 18.0;
    let timer_w = renderer.measure_text_width(&elapsed, &renderer.font_mono).max(34.0) + 4.0;
    let timer_x = close_rect.x - timer_w - 4.0;
    renderer.draw_text(
        &elapsed,
        &renderer.font_mono,
        RectF::new(timer_x, title_y, timer_w, title_h),
        tokens.text_muted,
        TextAlign::RightCenter,
    )?;

    let mut title_right = timer_x - 8.0;
    if !pending_approval {
        if let Some(model) = act.telemetry.model.as_deref().filter(|s| !s.trim().is_empty()) {
            let max_model_w = 140.0;
            let mw = renderer.measure_text_width(model, &renderer.font_micro).min(max_model_w);
            let sep_w = 10.0;
            if title_right - (mw + sep_w) > tx + 110.0 {
                let model_x = title_right - mw;
                renderer.draw_text(
                    model,
                    &renderer.font_micro,
                    RectF::new(model_x, title_y + 0.5, mw + 2.0, title_h),
                    tokens.text_muted,
                    TextAlign::RightCenter,
                )?;
                renderer.draw_text(
                    "·",
                    &renderer.font_micro,
                    RectF::new(model_x - sep_w, title_y + 0.5, sep_w, title_h),
                    rgba(255, 255, 255, 0.28),
                    TextAlign::Center,
                )?;
                title_right = model_x - sep_w - 2.0;
            }
        }
    }

    let proj_short = act
        .telemetry
        .project
        .as_deref()
        .map(project_basename)
        .filter(|s| !s.is_empty());
    let agent_name = act.source.label();
    let name_w = renderer.measure_text_width(agent_name, &renderer.font_label);
    let avail_title_w = (title_right - tx).max(60.0);
    renderer.draw_text(
        agent_name,
        &renderer.font_label,
        RectF::new(tx, title_y, name_w.min(avail_title_w), title_h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let mut after_name_x = tx + name_w;
    if pending_approval {
        let badge_w = 58.0;
        if after_name_x + 8.0 + badge_w <= title_right {
            let badge = RectF::new(after_name_x + 8.0, title_y + 1.5, badge_w, 15.0);
            renderer.draw_rounded_card(badge, 5.0, rgba(255, 184, 56, 0.16), Some(rgba(255, 184, 56, 0.42)))?;
            renderer.draw_text("Approval", &renderer.font_micro, badge, rgba(255, 198, 92, 0.98), TextAlign::Center)?;
            after_name_x = badge.x + badge.w;
        }
    }
    if let Some(proj) = proj_short {
        let rem_w = title_right - after_name_x;
        if rem_w > 34.0 {
            renderer.draw_text(
                &format!("·  {proj}"),
                &renderer.font_small,
                RectF::new(after_name_x + 6.0, title_y + 0.5, rem_w - 6.0, title_h),
                tokens.text_secondary,
                TextAlign::LeftCenter,
            )?;
        }
    }

    // Activity line: optional quiet inline tool tag + live detail
    let sub_y = card.y + 30.0;
    let sub_h = 18.0;
    let mut sub_x = tx;
    let sub_right = close_rect.x - 8.0;
    if !pending_approval {
        if let Some(tool) = act.telemetry.tool.as_deref().filter(|s| !s.trim().is_empty()) {
            let tw = (renderer.measure_text_width(tool, &renderer.font_micro) + 10.0).clamp(32.0, 96.0);
            if sub_x + tw + 30.0 < sub_right {
                let tag = RectF::new(sub_x, sub_y + 1.5, tw, 15.0);
                let mut tag_bg = semantic;
                tag_bg.a = 0.14;
                renderer.draw_rounded_card(tag, 4.5, tag_bg, None)?;
                let tag_fg = lerp_color(semantic, tokens.text_primary, 0.35);
                renderer.draw_text(tool, &renderer.font_micro, tag, tag_fg, TextAlign::Center)?;
                sub_x += tw + 7.0;
            }
        }
    }
    let state_label = match act.state {
        LiveItemState::Working => "Working",
        LiveItemState::Waiting => "Needs input",
        LiveItemState::Done => "Done",
        LiveItemState::Error => "Error",
        LiveItemState::Info => "Active",
    };
    let sub = act.detail.as_deref().unwrap_or(state_label);
    let sub_color = match act.state {
        LiveItemState::Waiting => rgba(255, 198, 92, 0.96),
        LiveItemState::Error => rgba(248, 120, 120, 0.96),
        _ => tokens.text_secondary,
    };
    renderer.draw_text(
        sub,
        &renderer.font_small,
        RectF::new(sub_x, sub_y, (sub_right - sub_x).max(40.0), sub_h),
        sub_color,
        TextAlign::LeftCenter,
    )?;

    if pending_approval {
        let div_y = card.y + 55.0;
        draw_hairline(renderer, inner_x, div_y, inner_x + inner_w, div_y, hairline_col)?;
        let by = card.y + card.h - 36.0;
        let bh = 25.0;
        let mut bx = inner_x;
        let right_btns_w = 54.0 + 6.0 + 64.0;
        let actions_right = inner_x + inner_w - right_btns_w - 8.0;
        for ac in &act.actions {
            let bw = 78.0;
            if bx + bw > actions_right {
                break;
            }
            let ac_action = HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&act.id, &ac.id));
            let btn = RectF::new(bx, by, bw, bh);
            let hovered = state.hover_t(ac_action);
            let pressed = state.press_t(ac_action);
            let (bg, rim, fg) = if ac.is_primary {
                (
                    lerp_color(rgba(68, 219, 138, 0.20), rgba(68, 219, 138, 0.92), hovered),
                    rgba(68, 219, 138, 0.56),
                    lerp_color(tokens.text_primary, rgba(10, 14, 18, 0.98), hovered),
                )
            } else if ac.is_destructive {
                (
                    lerp_color(rgba(245, 92, 92, 0.16), rgba(245, 92, 92, 0.88), hovered),
                    rgba(245, 92, 92, 0.46),
                    tokens.text_primary,
                )
            } else {
                (
                    lerp_color(rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.18), hovered),
                    tokens.card_rim_top,
                    tokens.text_primary,
                )
            };
            renderer.with_transform(btn.x + btn.w * 0.5, btn.y + btn.h * 0.5, 1.0 - pressed * 0.06, 0.0, 0.0, || -> Result<()> {
                renderer.draw_rounded_card(btn, 7.0, bg, Some(rim))?;
                renderer.draw_text(&ac.label, &renderer.font_micro, btn, fg, TextAlign::Center)
            })?;
            state.hit_regions.push(HitRegion {
                rect: btn,
                action: ac_action,
            });
            bx += bw + 7.0;
        }
        let open_action = HitAction::OpenLiveActivityTarget(act_idx);
        let open_rect = RectF::new(inner_x + inner_w - right_btns_w, by, 54.0, bh);
        let oh = state.hover_t(open_action);
        let op = state.press_t(open_action);
        renderer.with_transform(open_rect.x + open_rect.w * 0.5, open_rect.y + open_rect.h * 0.5, 1.0 - op * 0.06, 0.0, 0.0, || -> Result<()> {
            renderer.draw_rounded_card(
                open_rect,
                7.0,
                lerp_color(rgba(255, 255, 255, 0.07), rgba(255, 255, 255, 0.17), oh),
                Some(lerp_color(rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.22), oh)),
            )?;
            renderer.draw_text("Focus", &renderer.font_micro, open_rect, tokens.text_primary, TextAlign::Center)
        })?;
        state.hit_regions.push(HitRegion { rect: open_rect, action: open_action });

        let det_action = HitAction::OpenAgentDetails(act_idx);
        let det_rect = RectF::new(open_rect.x + open_rect.w + 6.0, by, 64.0, bh);
        let dh = state.hover_t(det_action);
        let dp = state.press_t(det_action);
        renderer.with_transform(det_rect.x + det_rect.w * 0.5, det_rect.y + det_rect.h * 0.5, 1.0 - dp * 0.06, 0.0, 0.0, || -> Result<()> {
            if dh > 0.01 {
                renderer.draw_rounded_card(det_rect, 7.0, rgba(255, 255, 255, 0.10 * dh), None)?;
            }
            renderer.draw_text("Details ›", &renderer.font_micro, det_rect, lerp_color(tokens.text_secondary, tokens.text_primary, dh), TextAlign::Center)
        })?;
        state.hit_regions.push(HitRegion { rect: det_rect, action: det_action });
        return Ok(());
    }

    let telemetry = &act.telemetry;
    let tokens_list: Vec<(&str, String)> = [
        ("Input", telemetry.input_tokens),
        ("Output", telemetry.output_tokens),
        ("Cached", telemetry.cached_tokens),
    ]
    .into_iter()
    .filter_map(|(label, val)| val.map(|n| (label, crate::sys::agents::format_tokens_compact(n))))
    .collect();
    let ctx_pct = telemetry.context_percent.filter(|p| p.is_finite());
    let plan_pct = act.progress.filter(|p| p.is_finite()).map(|p| (p * 100.0).clamp(0.0, 100.0));
    let has_tokens = !tokens_list.is_empty();
    let has_context = ctx_pct.is_some() || plan_pct.is_some();
    let has_telemetry = has_tokens || has_context;
    let has_limits = !limits.is_empty();

    let mut cursor = card.y + 48.0;
    if has_telemetry || has_limits {
        draw_hairline(renderer, inner_x, cursor + 5.0, inner_x + inner_w, cursor + 5.0, hairline_col)?;
        cursor += 11.0;
    }

    // Band 2: Quantitative telemetry strip (borderless hero stats + context bar)
    if has_telemetry {
        let band_h = 36.0;
        let (tok_rect, ctx_rect) = if has_tokens && has_context {
            let tok_w = (inner_w * 0.56).round();
            let div_x = inner_x + tok_w + 10.0;
            draw_hairline(renderer, div_x, cursor + 2.0, div_x, cursor + band_h - 2.0, hairline_col)?;
            let cx = div_x + 14.0;
            (
                Some(RectF::new(inner_x, cursor, tok_w, band_h)),
                Some(RectF::new(cx, cursor, inner_x + inner_w - cx, band_h)),
            )
        } else if has_tokens {
            (Some(RectF::new(inner_x, cursor, inner_w, band_h)), None)
        } else {
            (None, Some(RectF::new(inner_x, cursor, inner_w, band_h)))
        };

        if let Some(tr) = tok_rect {
            let col_w = tr.w / tokens_list.len() as f32;
            for (i, (label, val)) in tokens_list.iter().enumerate() {
                let cx = tr.x + i as f32 * col_w;
                renderer.draw_text(
                    label,
                    &renderer.font_micro,
                    RectF::new(cx, tr.y, col_w - 6.0, 13.0),
                    tokens.text_muted,
                    TextAlign::LeftCenter,
                )?;
                let val_w = renderer.measure_text_width(val, &renderer.font_title);
                renderer.draw_text(
                    val,
                    &renderer.font_title,
                    RectF::new(cx, tr.y + 13.0, val_w + 4.0, 22.0),
                    tokens.text_primary,
                    TextAlign::LeftCenter,
                )?;
                let unit_x = cx + val_w + 3.0;
                if unit_x + 22.0 <= cx + col_w - 2.0 {
                    renderer.draw_text(
                        "tok",
                        &renderer.font_micro,
                        RectF::new(unit_x, tr.y + 17.0, 24.0, 16.0),
                        rgba(168, 178, 198, 0.52),
                        TextAlign::LeftCenter,
                    )?;
                }
            }
        }

        if let Some(cr) = ctx_rect {
            let (label, pct, sub_right, is_plan) = match (ctx_pct, plan_pct) {
                (Some(c), Some(p)) => ("Context", c, Some(format!("Plan {p:.0}%")), false),
                (Some(c), None) => ("Context", c, None, false),
                (None, Some(p)) => ("Plan", p, None, true),
                (None, None) => unreachable!(),
            };
            let label_w = renderer.measure_text_width(label, &renderer.font_micro);
            renderer.draw_text(
                label,
                &renderer.font_micro,
                RectF::new(cr.x, cr.y + 2.0, label_w + 4.0, 15.0),
                tokens.text_muted,
                TextAlign::LeftCenter,
            )?;
            if let Some(note) = sub_right {
                renderer.draw_text(
                    &format!("·  {note}"),
                    &renderer.font_micro,
                    RectF::new(cr.x + label_w + 6.0, cr.y + 2.0, (cr.w - label_w - 50.0).max(0.0), 15.0),
                    rgba(168, 178, 198, 0.62),
                    TextAlign::LeftCenter,
                )?;
            }
            let bar_col = if is_plan { plan_accent(pct, accent) } else { limit_accent(pct, accent) };
            let pct_txt = format!("{pct:.0}%");
            renderer.draw_text(
                &pct_txt,
                &renderer.font_label,
                RectF::new(cr.x + cr.w - 48.0, cr.y + 1.0, 48.0, 16.0),
                if is_plan {
                    if pct >= 99.5 { bar_col } else { tokens.text_primary }
                } else if pct >= 70.0 {
                    bar_col
                } else {
                    tokens.text_primary
                },
                TextAlign::RightCenter,
            )?;
            let anim_ctx = state.smooth_agent_gauge(gauge_key(20, &act.id, 0), pct);
            draw_meter_bar(renderer, RectF::new(cr.x, cr.y + 24.0, cr.w, 4.0), anim_ctx, bar_col)?;
        }

        cursor += band_h;
        if has_limits {
            cursor += 7.0;
        }
    }

    // Band 3: Paired rate-limit meters (zero mini-boxes, no orphan slot)
    if has_limits {
        let band_h = 24.0;
        let col_gap = 22.0;
        let col_w = if limits.len() == 1 {
            (inner_w * 0.56).max(220.0).min(inner_w)
        } else {
            (inner_w - col_gap) * 0.5
        };
        for (i, lim) in limits.iter().enumerate() {
            let lx = inner_x + i as f32 * (col_w + col_gap);
            let title = format!("{} limit", lim.label);
            let title_w = renderer.measure_text_width(&title, &renderer.font_micro);
            renderer.draw_text(
                &title,
                &renderer.font_micro,
                RectF::new(lx, cursor, title_w + 4.0, 14.0),
                tokens.text_muted,
                TextAlign::LeftCenter,
            )?;
            let pct_w = 34.0;
            if let Some(reset) = &lim.reset {
                let rx = lx + title_w + 6.0;
                let rw = (lx + col_w - pct_w - 4.0 - rx).max(0.0);
                if rw > 24.0 {
                    renderer.draw_text(
                        &format!("·  {reset}"),
                        &renderer.font_micro,
                        RectF::new(rx, cursor, rw, 14.0),
                        rgba(168, 178, 198, 0.58),
                        TextAlign::LeftCenter,
                    )?;
                }
            }
            let bar_col = limit_accent(lim.pct, accent);
            renderer.draw_text(
                &format!("{:.0}%", lim.pct),
                &renderer.font_micro,
                RectF::new(lx + col_w - pct_w, cursor, pct_w, 14.0),
                if lim.pct >= 70.0 { bar_col } else { tokens.text_primary },
                TextAlign::RightCenter,
            )?;
            let anim_lim = state.smooth_agent_gauge(gauge_key(21, &act.id, i as u64), lim.pct);
            draw_meter_bar(renderer, RectF::new(lx, cursor + 19.0, col_w, 3.0), anim_lim, bar_col)?;
        }
        cursor += band_h;
    }

    // Band 4: Footer action row
    let by = (cursor + 6.0).min(card.y + card.h - 30.0);
    let bh = 21.0;
    let mut bx = inner_x;

    let open_action = HitAction::OpenLiveActivityTarget(act_idx);
    let open_rect = RectF::new(bx, by, 54.0, bh);
    let oh = state.hover_t(open_action);
    let op = state.press_t(open_action);
    renderer.with_transform(open_rect.x + open_rect.w * 0.5, open_rect.y + open_rect.h * 0.5, 1.0 - op * 0.06, 0.0, 0.0, || -> Result<()> {
        renderer.draw_rounded_card(
            open_rect,
            6.5,
            lerp_color(rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.17), oh),
            Some(lerp_color(rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.22), oh)),
        )?;
        renderer.draw_text("Focus", &renderer.font_micro, open_rect, tokens.text_primary, TextAlign::Center)
    })?;
    state.hit_regions.push(HitRegion {
        rect: open_rect,
        action: open_action,
    });
    bx += 60.0;

    let det_action = HitAction::OpenAgentDetails(act_idx);
    let det_rect = RectF::new(bx, by, 62.0, bh);
    let dh = state.hover_t(det_action);
    let dp = state.press_t(det_action);
    renderer.with_transform(det_rect.x + det_rect.w * 0.5, det_rect.y + det_rect.h * 0.5, 1.0 - dp * 0.06, 0.0, 0.0, || -> Result<()> {
        if dh > 0.01 {
            renderer.draw_rounded_card(det_rect, 6.5, rgba(255, 255, 255, 0.10 * dh), None)?;
        }
        renderer.draw_text(
            "Details ›",
            &renderer.font_micro,
            det_rect,
            lerp_color(tokens.text_secondary, tokens.text_primary, dh),
            TextAlign::Center,
        )
    })?;
    state.hit_regions.push(HitRegion {
        rect: det_rect,
        action: det_action,
    });
    bx += 68.0;

    let actions_right = inner_x + inner_w;
    for ac in &act.actions {
        let bw = (ac.label.len() as f32 * 6.0 + 16.0).clamp(50.0, 90.0);
        if bx + bw > actions_right {
            break;
        }
        let action_key_id = HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&act.id, &ac.id));
        let btn = RectF::new(bx, by, bw, bh);
        let hovered = state.hover_t(action_key_id);
        let pressed = state.press_t(action_key_id);
        let (bg, rim, fg) = if ac.is_primary {
            (
                lerp_color(rgba(68, 219, 138, 0.22), rgba(68, 219, 138, 0.92), hovered),
                rgba(68, 219, 138, 0.58),
                lerp_color(tokens.text_primary, rgba(10, 14, 18, 0.98), hovered),
            )
        } else if ac.is_destructive {
            (
                lerp_color(rgba(245, 92, 92, 0.18), rgba(245, 92, 92, 0.88), hovered),
                rgba(245, 92, 92, 0.48),
                tokens.text_primary,
            )
        } else {
            (
                lerp_color(rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.18), hovered),
                tokens.card_rim_top,
                tokens.text_primary,
            )
        };
        renderer.with_transform(btn.x + btn.w * 0.5, btn.y + btn.h * 0.5, 1.0 - pressed * 0.06, 0.0, 0.0, || -> Result<()> {
            renderer.draw_rounded_card(btn, 6.5, bg, Some(rim))?;
            renderer.draw_text(&ac.label, &renderer.font_micro, btn, fg, TextAlign::Center)
        })?;
        state.hit_regions.push(HitRegion {
            rect: btn,
            action: action_key_id,
        });
        bx += bw + 6.0;
    }
    Ok(())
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

    // Only truly active/waiting/errored sessions count as "working" (approvals always lead Page 1).
    let active_indices = state.sorted_working_station_indices();
    let active_count = active_indices.len();
    let waiting_count = active_indices
        .iter()
        .filter(|&&i| state.live_activities[i].state == LiveItemState::Waiting)
        .count();
    let connected_total = connected_agents.len();
    connected_agents.retain(|src| !active_indices.iter().any(|&i| state.live_activities[i].source == *src));

    // Header bar (28px)
    let header_h = 28.0;
    let back_rect = RectF::new(content.x, content.y, 76.0, header_h);
    let back_hover = state.hover_t(HitAction::ToggleTodayActivityView);
    let back_press = state.press_t(HitAction::ToggleTodayActivityView);
    renderer.with_transform(back_rect.x + back_rect.w * 0.5, back_rect.y + back_rect.h * 0.5, 1.0 - back_press * 0.055, 0.0, 0.0, || -> Result<()> {
        renderer.draw_rounded_card(
            back_rect,
            10.0,
            lerp_color(tokens.surface_sunken, rgba(255, 255, 255, 0.14), back_hover),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, back_hover * 0.7)),
        )?;
        renderer.draw_text(
            "‹  Today",
            &renderer.font_micro,
            back_rect,
            lerp_color(tokens.text_secondary, tokens.text_primary, back_hover),
            TextAlign::Center,
        )
    })?;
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
    let dot_pulse = if active_count > 0 {
        0.65 + 0.35 * (state.live_anim_phase * 1.4).sin()
    } else {
        1.0
    };
    let mut pulsed_dot = status_dot_col;
    pulsed_dot.a *= dot_pulse;
    renderer.draw_rounded_card(
        RectF::new(content.x + 90.0, content.y + 10.5, 7.0, 7.0),
        3.5,
        pulsed_dot,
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
    let manage_hover = state.hover_t(HitAction::OpenIntegrationsSettings);
    let manage_press = state.press_t(HitAction::OpenIntegrationsSettings);
    renderer.with_transform(manage_rect.x + manage_rect.w * 0.5, manage_rect.y + manage_rect.h * 0.5, 1.0 - manage_press * 0.055, 0.0, 0.0, || -> Result<()> {
        renderer.draw_rounded_card(
            manage_rect,
            10.0,
            lerp_color(tokens.surface_sunken, rgba(255, 255, 255, 0.14), manage_hover),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, manage_hover * 0.7)),
        )?;
        renderer.draw_text(
            "Integrations",
            &renderer.font_micro,
            manage_rect,
            lerp_color(tokens.text_secondary, tokens.text_primary, manage_hover),
            TextAlign::Center,
        )
    })?;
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
    let grid_h = (dock_rect.h - 24.0).max(100.0);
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
        let btn_action = HitAction::OpenIntegrationsSettings;
        let btn = RectF::new(empty.x + 34.0, empty.y + 92.0, empty.w - 68.0, 28.0);
        let bh = state.hover_t(btn_action);
        let bp = state.press_t(btn_action);
        renderer.with_transform(btn.x + btn.w * 0.5, btn.y + btn.h * 0.5, 1.0 - bp * 0.055, 0.0, 0.0, || -> Result<()> {
            renderer.draw_rounded_card(
                btn,
                9.0,
                lerp_color(tokens.accent, rgba(255, 255, 255, 0.2), bh * 0.2),
                Some(tokens.accent_stroke),
            )?;
            renderer.draw_text(if connected_total == 0 { "Connect" } else { "Manage" }, &renderer.font_micro, btn, tokens.accent_text_on, TextAlign::Center)
        })?;
        state.hit_regions.push(HitRegion {
            rect: btn,
            action: btn_action,
        });
    } else {
        let tile_gap = 10.0;
        let tile_w = (dock_rect.w - tile_gap) * 0.5;
        let row_count = connected_agents.len().min(4).div_ceil(2) as f32;
        let tile_h = ((grid_h - tile_gap * (row_count - 1.0)) / row_count).clamp(96.0, 122.0);
        let shown: Vec<LiveSource> = connected_agents.iter().copied().take(4).collect();
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut hovered_limit_tip: Option<(RectF, Vec<String>)> = None;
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
            let tile_action = HitAction::FocusAgentSource(src);
            let tile_hover = state.hover_t(tile_action);
            let tile_press = state.press_t(tile_action);
            let usage_snapshot = state
                .live
                .agents
                .usage
                .iter()
                .find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == src)
                .map(|u| {
                    (
                        u.primary_limit.as_ref().map(|p| (p.label.clone(), p.used_percent, p.resets_at_unix)),
                        u.secondary_limit.as_ref().map(|s| (s.label.clone(), s.used_percent, s.resets_at_unix)),
                    )
                });
            let has_limits = usage_snapshot
                .as_ref()
                .is_some_and(|(p, s)| p.is_some() || s.is_some());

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
                    action: tile_action,
                });
            }

            let blob_scale = 1.0 + tile_hover * 0.12 - tile_press * 0.07;
            if blob_alpha > 0.02 {
                renderer.fade(tile, blob_alpha, || -> Result<()> {
                    // Smooth hover glow bloom (no card box around the floating blob!)
                    let glow_in = if recently_done {
                        rgba(68, 219, 138, 0.24 + tile_hover * 0.10)
                    } else {
                        let mut c = src_col;
                        let base_a = if is_open { 0.16 } else { 0.09 };
                        c.a = base_a + tile_hover * 0.18;
                        c
                    };
                    let mut glow_out = glow_in;
                    glow_out.a = 0.0;
                    renderer.draw_radial_glow(bx, by, (ring_r + 12.0) * (1.0 + tile_hover * 0.08), (ring_r + 6.0) * (1.0 + tile_hover * 0.08), glow_in, glow_out)?;

                    // Floating mascot blob with smooth hover pop & tactile press squish
                    renderer.with_transform(bx, by, blob_scale, 0.0, -tile_hover * 1.6, || {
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
                            )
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
                            )
                        } else {
                            icons::draw_sleeping_blob(
                                renderer,
                                bx,
                                by,
                                blob_r * 0.96,
                                state.live_anim_phase + i as f32 * 1.1,
                                src_col,
                            )
                        }
                    })?;

                    // Awake vs sleeping blob already indicates open state; no extra idle green dot needed.

                    Ok(())
                })?;
            }

            // Integrated dual-arc rate-limit ring around the resting mascot (smoothly eased).
            if let Some((ref primary, ref secondary)) = usage_snapshot {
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
                        rgba(255, 255, 255, 0.12 + tile_hover * 0.05),
                    )?;
                    if let Some((_, p_pct, _)) = primary {
                        let anim_p = state.smooth_agent_gauge(gauge_key(30, src.label(), 0), *p_pct);
                        draw_semicircle_arc(
                            renderer,
                            bx,
                            by,
                            ring_r,
                            std::f32::consts::PI + arc_gap,
                            std::f32::consts::TAU - arc_gap,
                            (anim_p / 100.0).clamp(0.0, 1.0),
                            stroke_w,
                            limit_color(*p_pct, src_col),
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
                        rgba(255, 255, 255, 0.12 + tile_hover * 0.05),
                    )?;
                    if let Some((_, s_pct, _)) = secondary {
                        let anim_s = state.smooth_agent_gauge(gauge_key(30, src.label(), 1), *s_pct);
                        draw_semicircle_arc(
                            renderer,
                            bx,
                            by,
                            ring_r,
                            std::f32::consts::PI - arc_gap,
                            arc_gap,
                            (anim_s / 100.0).clamp(0.0, 1.0),
                            stroke_w,
                            limit_color(*s_pct, rgba(120, 198, 255, 0.94)),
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
                    if is_open || recently_done {
                        tokens.text_primary
                    } else {
                        lerp_color(tokens.text_secondary, tokens.text_primary, tile_hover)
                    },
                    TextAlign::Center,
                )?;

                if let Some((ref primary, ref secondary)) = usage_snapshot {
                    let p_txt = primary.as_ref().map(|(l, pct, _)| format!("{l} {pct:.0}%"));
                    let s_txt = secondary.as_ref().map(|(l, pct, _)| format!("{l} {pct:.0}%"));
                    let meta = match (p_txt, s_txt) {
                        (Some(a), Some(b)) => format!("{a} · {b}"),
                        (Some(a), None) => a,
                        (None, Some(b)) => b,
                        (None, None) => String::new(),
                    };
                    if !meta.is_empty() {
                        let meta_rect = RectF::new(tile.x - 4.0, name_y + 14.0, tile.w + 8.0, 14.0);
                        let limit_hover = state.mouse_pos.is_some_and(|(hx, hy)| {
                            meta_rect.contains(hx, hy) || (hovered && hy >= by - ring_r - 6.0)
                        });
                        renderer.draw_text(
                            &meta,
                            &renderer.font_micro,
                            meta_rect,
                            lerp_color(tokens.text_muted, tokens.text_primary, if limit_hover { tile_hover.max(0.75) } else { 0.0 }),
                            TextAlign::Center,
                        )?;
                        if limit_hover {
                            let mut lines = Vec::new();
                            if let Some((label, _, reset_at)) = primary {
                                let reset = reset_at
                                    .map(|at| crate::sys::agents::format_reset_countdown(at, now_unix))
                                    .unwrap_or_else(|| "—".to_string());
                                lines.push(format!("{label} resets {reset}"));
                            }
                            if let Some((label, _, reset_at)) = secondary {
                                let reset = reset_at
                                    .map(|at| crate::sys::agents::format_reset_countdown(at, now_unix))
                                    .unwrap_or_else(|| "—".to_string());
                                lines.push(format!("{label} resets {reset}"));
                            }
                            if !lines.is_empty() {
                                hovered_limit_tip = Some((meta_rect, lines));
                            }
                        }
                    }
                }
                Ok(())
            })?;
        }
        state.agent_limit_tip_active = hovered_limit_tip.is_some();
        if let Some((anchor, lines)) = hovered_limit_tip {
            state.agent_limit_tip_cache = Some((0, anchor, lines));
        }
        let tip_t = state.agent_limit_tip_spring.value;
        if tip_t > 0.01 {
            if let Some((_, anchor, lines)) = state.agent_limit_tip_cache.clone() {
                let line_h = 14.0;
                let pad_x = 9.0;
                let pad_y = 6.0;
                let max_text_w = lines
                    .iter()
                    .map(|l| renderer.measure_text_width(l, &renderer.font_micro))
                    .fold(0.0_f32, f32::max);
                let tip_w = (max_text_w + pad_x * 2.0).max(96.0).min(dock_rect.w);
                let tip_h = lines.len() as f32 * line_h + pad_y * 2.0;
                let tip_x = (anchor.x + (anchor.w - tip_w) * 0.5)
                    .clamp(dock_rect.x, dock_rect.x + dock_rect.w - tip_w);
                let below_y = anchor.y + anchor.h + 5.0;
                let tip_y = if below_y + tip_h <= dock_rect.y + dock_rect.h {
                    below_y
                } else {
                    (anchor.y - tip_h - 4.0).max(dock_rect.y)
                };
                let tip_rect = RectF::new(tip_x, tip_y, tip_w, tip_h);
                let alpha = tip_t.clamp(0.0, 1.0);
                let scale = (0.90 + 0.10 * tip_t).clamp(0.88, 1.06);
                let dy = (1.0 - alpha) * 5.0;
                renderer.fade(tip_rect, alpha, || {
                    renderer.with_transform(tip_rect.x + tip_rect.w * 0.5, tip_rect.y + tip_rect.h * 0.5, scale, 0.0, dy, || -> Result<()> {
                        renderer.draw_rounded_card(
                            tip_rect,
                            8.0,
                            rgba(16, 19, 26, 0.96),
                            Some(rgba(255, 255, 255, 0.14)),
                        )?;
                        for (li, line) in lines.iter().enumerate() {
                            renderer.draw_text(
                                line,
                                &renderer.font_micro,
                                RectF::new(
                                    tip_rect.x + pad_x,
                                    tip_rect.y + pad_y + li as f32 * line_h,
                                    tip_rect.w - pad_x * 2.0,
                                    line_h,
                                ),
                                tokens.text_secondary,
                                TextAlign::Center,
                            )?;
                        }
                        Ok(())
                    })
                })?;
            }
        }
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

    // Paging controls only when more than 2 active sessions exist (with off-page approval alert)
    let per_page = 2;
    let total_pages = active_count.saturating_sub(1) / per_page + 1;
    let page = state.agent_session_page.min(total_pages - 1);
    if active_count > per_page {
        let prev_approval = active_indices
            .iter()
            .take(page * per_page)
            .any(|&i| state.live_activities[i].is_pending_agent_approval());
        let next_approval = active_indices
            .iter()
            .skip((page + 1) * per_page)
            .any(|&i| state.live_activities[i].is_pending_agent_approval());
        let next_rect = RectF::new(main_x + main_w - 50.0, y - 1.0, 50.0, 18.0);
        let page_rect = RectF::new(next_rect.x - 38.0, y - 1.0, 34.0, 18.0);
        let prev_rect = RectF::new(page_rect.x - 54.0, y - 1.0, 50.0, 18.0);
        renderer.draw_text(
            &format!("{}/{total_pages}", page + 1),
            &renderer.font_micro,
            page_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
        for (pr, label, step, has_approval) in [
            (prev_rect, "‹ Prev", -1, prev_approval),
            (next_rect, "Next ›", 1, next_approval),
        ] {
            if (step < 0 && page > 0) || (step > 0 && page + 1 < total_pages) {
                let p_action = HitAction::AgentSessionPage(step);
                let ph = state.hover_t(p_action);
                let pp = state.press_t(p_action);
                let bg = if has_approval {
                    rgba(255, 184, 56, 0.16 + 0.14 * ph)
                } else {
                    lerp_color(tokens.surface_sunken, rgba(255, 255, 255, 0.14), ph)
                };
                let rim = if has_approval {
                    rgba(255, 184, 56, 0.56)
                } else {
                    lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, ph * 0.7)
                };
                renderer.with_transform(pr.x + pr.w * 0.5, pr.y + pr.h * 0.5, 1.0 - pp * 0.06, 0.0, 0.0, || -> Result<()> {
                    renderer.draw_rounded_card(pr, 6.0, bg, Some(rim))?;
                    renderer.draw_text(
                        label,
                        &renderer.font_micro,
                        pr,
                        if has_approval { rgba(255, 206, 110, 0.98) } else { lerp_color(tokens.text_secondary, tokens.text_primary, ph) },
                        TextAlign::Center,
                    )
                })?;
                state.hit_regions.push(HitRegion {
                    rect: pr,
                    action: p_action,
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

        let card_gap = 6.0;
        let page_dx = state.agent_page_slide.value * 28.0;
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        for (slot, act_idx) in shown_active.into_iter().enumerate() {
            let act = state.live_activities[act_idx].clone();
            let enter = state
                .live_card_enter_spring
                .entry(act.id.clone())
                .or_insert(crate::state::Spring::new(0.0))
                .value;
            let alpha = enter.clamp(0.0, 1.0);
            let scale = (0.97 + 0.03 * enter).clamp(0.95, 1.02);
            let dy = (1.0 - alpha) * 12.0;

            let telemetry = &act.telemetry;
            let usage = state
                .live
                .agents
                .usage
                .iter()
                .find(|u| crate::sys::ipc::parse_source(Some(&u.source)) == act.source);
            let mut limits: Vec<LimitDisplay> = Vec::new();
            for (snapshot, reported, fallback) in [
                (usage.and_then(|u| u.primary_limit.as_ref()), telemetry.limit_percent, "5h"),
                (usage.and_then(|u| u.secondary_limit.as_ref()), telemetry.secondary_limit_percent, "7d"),
            ] {
                if let Some(pct) = snapshot.map(|p| p.used_percent).or(reported).filter(|p| p.is_finite()) {
                    let label = snapshot.map_or(fallback, |p| p.label.as_str()).to_string();
                    let reset = snapshot
                        .and_then(|p| p.resets_at_unix)
                        .map(|at| crate::sys::agents::format_reset_countdown(at, now_unix));
                    limits.push(LimitDisplay { label, reset, pct });
                }
            }
            let card_h = act.working_card_height(!limits.is_empty());
            let target_rel_y = y - area.y;
            state.live_card_y_targets.insert(act.id.clone(), target_rel_y);
            let draw_rel_y = state
                .live_card_y_spring
                .entry(act.id.clone())
                .or_insert_with(|| crate::state::Spring::new(target_rel_y))
                .value;
            let draw_y = if state.agent_page_slide.value.abs() > 0.02 {
                y
            } else {
                area.y + draw_rel_y
            };
            let card = RectF::new(main_x, draw_y, main_w, card_h);
            renderer.fade(card, alpha, || -> Result<()> {
                renderer.with_transform(card.x + card.w * 0.5, card.y + card.h * 0.5, scale, page_dx, dy, || {
                    draw_working_agent_card(renderer, state, tokens, act_idx, &act, &limits, card, slot, now)
                })
            })?;
            y += card_h + card_gap;
        }
        y += 2.0;
    }

    // ── ZONE 2C: Compact Recent Events Ticker (when room allows) ──
    if !state.recent_live_events.is_empty() && y + 41.0 <= area.y + area.h {
        renderer.draw_text(
            "RECENT",
            &renderer.font_micro,
            RectF::new(main_x + 2.0, y, 100.0, 15.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
        let clear_action = HitAction::ClearRecentLiveEvents;
        let clear_rect = RectF::new(main_x + main_w - 48.0, y, 46.0, 15.0);
        let clear_hover = state.hover_t(clear_action);
        let clear_press = state.press_t(clear_action);
        renderer.with_transform(clear_rect.x + clear_rect.w * 0.5, clear_rect.y + clear_rect.h * 0.5, 1.0 - clear_press * 0.08, 0.0, 0.0, || {
            renderer.draw_text(
                "Clear",
                &renderer.font_micro,
                clear_rect,
                lerp_color(tokens.text_muted, tokens.text_primary, clear_hover),
                TextAlign::RightCenter,
            )
        })?;
        state.hit_regions.push(HitRegion {
            rect: clear_rect,
            action: clear_action,
        });
        y += 18.0;

        for (ri, ev) in state.recent_live_events.iter().take(3).cloned().enumerate().collect::<Vec<_>>() {
            let row_h = 23.0;
            if y + row_h > area.y + area.h {
                break;
            }
            let r_alpha = *state.live_recent_alpha.entry(ev.id.clone()).or_insert(0.0);
            let r_dy = (1.0 - r_alpha) * 6.0;
            let row = RectF::new(main_x, y, main_w, row_h);
            renderer.fade(row, r_alpha, || -> Result<()> {
                renderer.with_transform(row.x + row.w * 0.5, row.y + row.h * 0.5, 1.0, 0.0, r_dy, || -> Result<()> {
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
                                let act_id = HitAction::TriggerLiveActivityAction(crate::state::live_activity_action_key(&activity.id, id));
                                let button = RectF::new(row.x + row.w - offset, row.y + 2.0, 52.0, 19.0);
                                let hovered = state.hover_t(act_id);
                                let pressed = state.press_t(act_id);
                                let mut fill = ink;
                                fill.a = 0.16 + 0.22 * hovered;
                                renderer.with_transform(button.x + button.w * 0.5, button.y + button.h * 0.5, 1.0 - pressed * 0.08, 0.0, 0.0, || -> Result<()> {
                                    renderer.draw_rounded_card(button, 6.0, fill, Some(ink))?;
                                    renderer.draw_text(label, &renderer.font_micro, button, tokens.text_primary, TextAlign::Center)
                                })?;
                                state.hit_regions.push(HitRegion { rect: button, action: act_id });
                            }
                        }
                    }
                    let _ = ri;
                    Ok(())
                })
            })?;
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
    let live_press = state.press_t(HitAction::ToggleTodayActivityView);
    renderer.with_transform(
        live_card.x + live_card.w * 0.5,
        live_card.y + live_card.h * 0.5,
        1.0 - live_press * 0.025 + live_hover * 0.008,
        0.0,
        0.0,
        || -> Result<()> {
            renderer.draw_glass_card(
                live_card,
                13.0,
                lerp_color(tokens.card_top, tokens.card_hover_top, live_hover),
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, live_hover),
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, live_hover * 0.25),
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

            let blob_scale = 1.0 + live_hover * 0.14;
            if let Some(act) = featured {
                let mut glow_in = act.source.mascot_color(tokens.accent);
                glow_in.a = 0.24 + live_hover * 0.12;
                let mut glow_out = glow_in;
                glow_out.a = 0.0;
                renderer.draw_radial_glow(blob_cx, blob_cy, 34.0 * blob_scale, 24.0 * blob_scale, glow_in, glow_out)?;
                renderer.with_transform(blob_cx, blob_cy, blob_scale, 0.0, -live_hover * 1.5, || {
                    icons::draw_agent_blob(
                        renderer,
                        blob_cx,
                        blob_cy,
                        12.0,
                        act.source,
                        act.state,
                        state.live_anim_phase,
                        tokens.accent,
                    )
                })?;
            } else {
                let mut glow_in = tokens.accent;
                glow_in.a = 0.14 + live_hover * 0.10;
                let mut glow_out = glow_in;
                glow_out.a = 0.0;
                renderer.draw_radial_glow(blob_cx, blob_cy, 30.0 * blob_scale, 22.0 * blob_scale, glow_in, glow_out)?;
                renderer.with_transform(blob_cx, blob_cy, blob_scale, 0.0, -live_hover * 1.5, || {
                    icons::draw_sleeping_blob(
                        renderer,
                        blob_cx,
                        blob_cy,
                        11.5,
                        state.live_anim_phase,
                        tokens.accent,
                    )
                })?;
            }
            Ok(())
        },
    )?;

    state.hit_regions.push(HitRegion {
        rect: live_card,
        action: HitAction::ToggleTodayActivityView,
    });
    Ok(())
}
