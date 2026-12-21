use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::theme::ThemeTokens;
use windows::core::Result;

const APP_BITMAP_TAG: u64 = 0x4000_0000_0000_0000;

/// Renders Section 7's Apps tab: instant Start Menu search + lazy-icon dark-glass grid.
pub fn draw_apps_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    // 1. Top Search & Refresh Bar
    let bar_h = 32.0;
    let scan_w = 68.0;
    let count_w = 72.0;
    let search_w = (content.w - scan_w - count_w - 16.0).max(200.0);

    let search_rect = RectF::new(content.x, content.y, search_w, bar_h);
    let search_hover = state.hover_t(HitAction::FocusAppsSearch);
    state.hit_regions.push(HitRegion {
        rect: search_rect,
        action: HitAction::FocusAppsSearch,
    });

    if state.apps_search_active {
        renderer.draw_glass_card(
            search_rect,
            10.0,
            tokens.nav_pill_active_top,
            tokens.nav_pill_active_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    } else if search_hover > 0.01 {
        renderer.draw_rounded_card(
            search_rect,
            10.0,
            lerp_color(tokens.surface_sunken, tokens.card_hover_top, search_hover * 0.45),
            Some(lerp_color(tokens.surface_sunken_rim, tokens.card_rim_top, search_hover)),
        )?;
    } else {
        renderer.draw_sunken_field(search_rect, 10.0, tokens)?;
    }

    icons::draw_search(
        renderer,
        search_rect.x + 15.0,
        search_rect.y + bar_h * 0.5,
        if state.apps_search_active {
            tokens.accent
        } else {
            tokens.text_muted
        },
    )?;

    let has_query = !state.apps_search.is_empty();
    let query_w = search_rect.w - if has_query { 54.0 } else { 36.0 };
    let placeholder = if state.apps_search_active {
        "Type app name (Enter to launch)..."
    } else {
        "Search installed apps..."
    };
    let apps_len = state.apps_search.chars().count();
    let (cursor, sel) = if state.apps_search_active && state.text_edit_field == 7 {
        (state.text_edit.cursor.min(apps_len), state.text_edit.selection())
    } else {
        (apps_len, None)
    };
    renderer.draw_text_input_edited(
        &state.apps_search,
        placeholder,
        state.apps_search_active,
        state.caret_visible(),
        cursor,
        sel,
        RectF::new(search_rect.x + 28.0, search_rect.y, query_w, bar_h),
        tokens,
    )?;

    if has_query {
        let x_rect = RectF::new(search_rect.x + search_rect.w - 26.0, search_rect.y + 4.0, 22.0, 24.0);
        let x_hover = state.hover_action == Some(HitAction::ClearAppsSearch);
        state.hit_regions.push(HitRegion {
            rect: x_rect,
            action: HitAction::ClearAppsSearch,
        });
        if x_hover {
            renderer.draw_rounded_card(x_rect, 6.0, tokens.nav_pill_hover, None)?;
        }
        icons::draw_close_x(
            renderer,
            x_rect.x + x_rect.w * 0.5,
            x_rect.y + x_rect.h * 0.5,
            3.5,
            if x_hover {
                tokens.text_primary
            } else {
                tokens.text_muted
            },
        )?;
    }

    let q_lower = state.apps_search.trim().to_ascii_lowercase();
    let filtered: Vec<usize> = state
        .live
        .apps
        .iter()
        .enumerate()
        .filter(|(_, a)| q_lower.is_empty() || a.name_lower.contains(&q_lower))
        .map(|(i, _)| i)
        .collect();

    renderer.draw_text(
        &format!("{} apps", filtered.len()),
        &renderer.font_small,
        RectF::new(search_rect.x + search_rect.w + 8.0, content.y, count_w, bar_h),
        tokens.text_muted,
        TextAlign::Center,
    )?;

    let scan_rect = RectF::new(content.x + content.w - scan_w, content.y, scan_w, bar_h);
    state.hit_regions.push(HitRegion {
        rect: scan_rect,
        action: HitAction::RefreshApps,
    });
    renderer.draw_interactive_card(state, scan_rect, 10.0, false, HitAction::RefreshApps, tokens)?;
    renderer.draw_text(
        "Scan",
        &renderer.font_small,
        scan_rect,
        tokens.text_secondary,
        TextAlign::Center,
    )?;

    // 2. Smooth-Scrolled 4-Column App Grid
    let grid_y = content.y + bar_h + 12.0;
    let grid_rect = RectF::new(
        content.x,
        grid_y,
        content.w,
        (content.y + content.h - grid_y).max(80.0),
    );

    if filtered.is_empty() {
        state.apps_max_scroll = 0.0;
        state.apps_scroll_target = 0.0;
        state.apps_scroll_anim = 0.0;
        renderer.draw_glass_card(
            grid_rect,
            12.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        let msg = if state.live.apps.is_empty() {
            "Scanning Start Menu shortcuts..."
        } else {
            "No matching apps found"
        };
        renderer.draw_text(msg, &renderer.font_body, grid_rect, tokens.text_muted, TextAlign::Center)?;
        return Ok(());
    }

    let cols = 4usize;
    let gap = 10.0;
    let rows = (filtered.len() + cols - 1) / cols;
    let tile_h = 84.0;
    let total_h = rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - grid_rect.h).max(0.0);

    state.apps_max_scroll = max_scroll;
    state.apps_scroll_target = state.apps_scroll_target.clamp(0.0, max_scroll);
    state.apps_scroll_anim = state.apps_scroll_anim.clamp(0.0, max_scroll);

    let scroll = state.apps_scroll_anim;
    let usable_w = grid_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };
    let tile_w = (usable_w - gap * (cols as f32 - 1.0)) / cols as f32;

    renderer.scroll_fade_v(grid_rect, scroll, max_scroll, || {
        for (vis_idx, &app_idx) in filtered.iter().enumerate() {
            let r = vis_idx / cols;
            let c = vis_idx % cols;
            let ty = grid_y + r as f32 * (tile_h + gap) - scroll;
            if ty + tile_h < grid_rect.y - 2.0 || ty > grid_rect.y + grid_rect.h + 2.0 {
                continue;
            }
            let tx = grid_rect.x + c as f32 * (tile_w + gap);
            let tile = RectF::new(tx, ty, tile_w, tile_h);

            let app = &state.live.apps[app_idx];
            let id = app.id;
            let action = HitAction::LaunchApp(id);
            let hover_t = state.hover_t(action);
            let is_top_search_hit = has_query && vis_idx == 0;

            if let Some(vis) = tile.intersect(grid_rect) {
                state.hit_regions.push(HitRegion { rect: vis, action });
            }

            renderer.draw_interactive_card(state, tile, 12.0, is_top_search_hit, action, tokens)?;

            let icon_rect = RectF::new(tile.x + (tile.w - 38.0) * 0.5, tile.y + 11.0, 38.0, 38.0);
            let drawn = app
                .icon
                .as_ref()
                .and_then(|ic| renderer.draw_decoded_thumb(APP_BITMAP_TAG | id, ic, icon_rect, 8.0).ok())
                .unwrap_or(false);
            if !drawn {
                renderer.draw_rounded_card(icon_rect, 10.0, tokens.nav_pill_hover, None)?;
                let initial = app
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .unwrap_or_else(|| "A".to_string());
                renderer.draw_text(
                    &initial,
                    &renderer.font_title,
                    icon_rect,
                    tokens.accent,
                    TextAlign::Center,
                )?;
            }

            renderer.draw_text(
                &app.name,
                &renderer.font_small,
                RectF::new(tile.x + 8.0, tile.y + 55.0, tile.w - 16.0, 20.0),
                if is_top_search_hit {
                    tokens.text_primary
                } else {
                    lerp_color(tokens.text_secondary, tokens.text_primary, hover_t)
                },
                TextAlign::Center,
            )?;
        }

        if max_scroll > 0.5 {
            let track_x = grid_rect.x + grid_rect.w - 4.0;
            let thumb_h = ((grid_rect.h / total_h) * grid_rect.h).clamp(24.0, grid_rect.h * 0.8);
            let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
            let thumb_y = grid_rect.y + ratio * (grid_rect.h - thumb_h);
            renderer.draw_rounded_card(
                RectF::new(track_x, thumb_y, 3.5, thumb_h),
                1.75,
                tokens.text_muted,
                None,
            )?;
        }
        Ok(())
    })
}
