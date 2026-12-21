use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::sys::clipboard::{ClipboardFilter, ClipboardKind};
use crate::theme::{rgba, ThemeTokens};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::Result;

const CARD_HEIGHT: f32 = 94.0;
const CARD_ROW_GAP: f32 = 9.0;
const CARD_COL_GAP: f32 = 10.0;
const CARD_RADIUS: f32 = 12.0;

/// Renders Section 5's Clipboard tab: unified toolbar + 2-column adaptive history grid.
pub fn draw_clipboard_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    // 1. Top Toolbar: Search Box + Unified Segmented Filter Dock + Clear Button
    let bar_h = 34.0;
    let clear_w = 78.0;
    let filter_dock_w = 290.0;
    let gap = 10.0;
    let search_w = (content.w - filter_dock_w - clear_w - gap * 2.0).max(160.0);

    let search_rect = RectF::new(content.x, content.y, search_w, bar_h);
    draw_search_box(renderer, state, tokens, search_rect)?;

    let filter_dock_rect = RectF::new(
        search_rect.x + search_rect.w + gap,
        content.y,
        filter_dock_w,
        bar_h,
    );
    draw_filter_dock(renderer, state, tokens, filter_dock_rect)?;

    let clear_rect = RectF::new(content.x + content.w - clear_w, content.y, clear_w, bar_h);
    let has_unpinned = state.live.clipboard.iter().any(|e| !e.pinned);
    draw_clear_button(renderer, state, tokens, clear_rect, has_unpinned)?;

    // 2. Content Area below Toolbar
    let list_y = content.y + bar_h + 10.0;
    let list_rect = RectF::new(
        content.x,
        list_y,
        content.w,
        (content.y + content.h - list_y).max(60.0),
    );

    if !state.config.clipboard_enabled {
        reset_scroll(state);
        draw_disabled_prompt(renderer, state, tokens, list_rect)?;
        return Ok(());
    }

    let q_lower = state.clip_search.trim().to_ascii_lowercase();
    let filtered: Vec<usize> = state
        .live
        .clipboard
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let kind_ok = match state.clip_filter {
                ClipboardFilter::All => true,
                ClipboardFilter::Text => e.kind == ClipboardKind::Text,
                ClipboardFilter::Links => e.kind == ClipboardKind::Link,
                ClipboardFilter::Images => e.kind == ClipboardKind::Image,
            };
            if !kind_ok {
                return false;
            }
            if q_lower.is_empty() {
                return true;
            }
            e.preview.to_ascii_lowercase().contains(&q_lower)
                || e.text.to_ascii_lowercase().contains(&q_lower)
        })
        .map(|(idx, _)| idx)
        .collect();

    if filtered.is_empty() {
        reset_scroll(state);
        draw_empty_state(renderer, state, tokens, list_rect)?;
        return Ok(());
    }

    let total_rows = filtered.len().div_ceil(2);
    let total_h =
        total_rows as f32 * CARD_HEIGHT + (total_rows.saturating_sub(1) as f32) * CARD_ROW_GAP;
    let max_scroll = (total_h - list_rect.h).max(0.0);
    state.clip_max_scroll = max_scroll;
    state.clip_scroll_target = state.clip_scroll_target.clamp(0.0, max_scroll);
    state.clip_scroll_anim = state.clip_scroll_anim.clamp(0.0, max_scroll);

    let scroll = state.clip_scroll_anim;
    let gutter = if max_scroll > 0.5 { 10.0 } else { 0.0 };
    let card_w = ((list_rect.w - gutter - CARD_COL_GAP) * 0.5).max(160.0);
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    renderer.scroll_fade_v(list_rect, scroll, max_scroll, || {
        for (vis_idx, &entry_idx) in filtered.iter().enumerate() {
            let row_idx = vis_idx / 2;
            let col_idx = vis_idx % 2;
            let cy = list_y + row_idx as f32 * (CARD_HEIGHT + CARD_ROW_GAP) - scroll;
            if cy + CARD_HEIGHT < list_rect.y - 2.0 || cy > list_rect.y + list_rect.h + 2.0 {
                continue;
            }
            let cx = list_rect.x + col_idx as f32 * (card_w + CARD_COL_GAP);
            let card = RectF::new(cx, cy, card_w, CARD_HEIGHT);
            draw_clip_card(renderer, state, tokens, list_rect, card, entry_idx, now_unix)?;
        }

        if max_scroll > 0.5 {
            let track_x = list_rect.x + list_rect.w - 4.0;
            let thumb_h = ((list_rect.h / total_h) * list_rect.h).clamp(24.0, list_rect.h * 0.8);
            let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
            let thumb_y = list_rect.y + ratio * (list_rect.h - thumb_h);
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

fn reset_scroll(state: &mut AppState) {
    state.clip_max_scroll = 0.0;
    state.clip_scroll_target = 0.0;
    state.clip_scroll_anim = 0.0;
}

fn draw_search_box(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
) -> Result<()> {
    let search_hover = state.hover_t(HitAction::FocusClipSearch);
    state.hit_regions.push(HitRegion {
        rect,
        action: HitAction::FocusClipSearch,
    });

    if state.clip_search_active {
        let active_bg_top = lerp_color(tokens.nav_pill_active_top, tokens.surface_sunken, tokens.oled_t);
        let active_bg_bot = lerp_color(
            tokens.nav_pill_active_bottom,
            tokens.surface_sunken,
            tokens.oled_t,
        );
        renderer.draw_glass_card(
            rect,
            10.5,
            active_bg_top,
            active_bg_bot,
            tokens.accent_stroke,
            lerp_color(tokens.card_rim_bottom, tokens.accent_stroke, tokens.oled_t),
        )?;
    } else if search_hover > 0.01 {
        let hover_rim = lerp_color(tokens.card_rim_top, rgba(255, 255, 255, 0.22), tokens.oled_t);
        renderer.draw_rounded_card(
            rect,
            10.5,
            lerp_color(tokens.surface_sunken, tokens.card_hover_top, search_hover * 0.45),
            Some(lerp_color(tokens.surface_sunken_rim, hover_rim, search_hover)),
        )?;
    } else {
        renderer.draw_sunken_field(rect, 10.5, tokens)?;
    }

    icons::draw_search(
        renderer,
        rect.x + 15.0,
        rect.y + rect.h * 0.5,
        if state.clip_search_active {
            tokens.accent
        } else {
            tokens.text_muted
        },
    )?;

    let has_query = !state.clip_search.is_empty();
    let query_w = (rect.w - if has_query { 56.0 } else { 38.0 }).max(40.0);
    let placeholder = if state.clip_search_active {
        "Type to filter..."
    } else {
        "Search clipboard history..."
    };
    let clip_len = state.clip_search.chars().count();
    let (cursor, sel) = if state.clip_search_active && state.text_edit_field == 5 {
        (state.text_edit.cursor.min(clip_len), state.text_edit.selection())
    } else {
        (clip_len, None)
    };
    renderer.draw_text_input_edited(
        &state.clip_search,
        placeholder,
        state.clip_search_active,
        state.caret_visible(),
        cursor,
        sel,
        RectF::new(rect.x + 29.0, rect.y, query_w, rect.h),
        tokens,
    )?;

    if has_query {
        let x_rect = RectF::new(rect.x + rect.w - 27.0, rect.y + 5.0, 22.0, 24.0);
        let x_hover = state.hover_action == Some(HitAction::ClearClipSearch);
        state.hit_regions.push(HitRegion {
            rect: x_rect,
            action: HitAction::ClearClipSearch,
        });
        if x_hover {
            renderer.draw_rounded_card(x_rect, 6.0, tokens.nav_pill_hover, None)?;
        }
        icons::draw_close_x(
            renderer,
            x_rect.x + x_rect.w * 0.5,
            x_rect.y + x_rect.h * 0.5,
            3.4,
            if x_hover {
                tokens.text_primary
            } else {
                tokens.text_muted
            },
        )?;
    }

    Ok(())
}

fn draw_filter_dock(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    dock_rect: RectF,
) -> Result<()> {
    let dock_bg = lerp_color(tokens.nav_dock_bg, tokens.surface_sunken, tokens.oled_t);
    let dock_rim = lerp_color(tokens.nav_dock_rim, tokens.surface_sunken_rim, tokens.oled_t);
    renderer.draw_rounded_card(dock_rect, 10.5, dock_bg, Some(dock_rim))?;

    let pad = 3.0;
    let seg_gap = 2.0;
    let count = ClipboardFilter::ALL.len() as f32;
    let seg_w = (dock_rect.w - pad * 2.0 - seg_gap * (count - 1.0)) / count;
    let seg_h = dock_rect.h - pad * 2.0;
    let mut sx = dock_rect.x + pad;

    for filter in ClipboardFilter::ALL {
        let seg_rect = RectF::new(sx, dock_rect.y + pad, seg_w, seg_h);
        sx += seg_w + seg_gap;

        let action = HitAction::SetClipFilter(filter);
        let active = state.clip_filter == filter;
        let hover = state.hover_t(action);
        state.hit_regions.push(HitRegion {
            rect: seg_rect,
            action,
        });

        if active {
            let ft = lerp_color(tokens.nav_pill_active_top, rgba(255, 255, 255, 0.11), tokens.oled_t);
            let fb = lerp_color(tokens.nav_pill_active_bottom, rgba(255, 255, 255, 0.11), tokens.oled_t);
            let rt = lerp_color(tokens.card_rim_top, rgba(255, 255, 255, 0.17), tokens.oled_t);
            let rb = lerp_color(tokens.card_rim_bottom, rgba(255, 255, 255, 0.17), tokens.oled_t);
            renderer.draw_glass_card(seg_rect, 8.0, ft, fb, rt, rb)?;
            let ind_w = 16.0;
            let ind_rect = RectF::new(
                seg_rect.x + (seg_rect.w - ind_w) * 0.5,
                seg_rect.y + seg_rect.h - 2.2,
                ind_w,
                2.0,
            );
            renderer.draw_rounded_card(ind_rect, 1.0, tokens.accent, None)?;
        } else if hover > 0.01 {
            let mut hc = tokens.nav_pill_hover;
            hc.a *= hover;
            renderer.draw_rounded_card(seg_rect, 8.0, hc, None)?;
        }

        let label_color = if active {
            tokens.text_primary
        } else {
            lerp_color(tokens.text_secondary, tokens.text_primary, hover)
        };
        renderer.draw_text(
            filter.label(),
            &renderer.font_small,
            seg_rect,
            label_color,
            TextAlign::Center,
        )?;
    }

    Ok(())
}

fn draw_clear_button(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    rect: RectF,
    has_unpinned: bool,
) -> Result<()> {
    let clear_hover = if has_unpinned {
        state.hover_t(HitAction::ClearUnpinnedClips)
    } else {
        0.0
    };
    if has_unpinned {
        state.hit_regions.push(HitRegion {
            rect,
            action: HitAction::ClearUnpinnedClips,
        });
    }

    let oled_fill = lerp_color(
        rgba(255, 255, 255, 0.04),
        rgba(242, 95, 92, 0.16),
        clear_hover,
    );
    let glass_ft = lerp_color(tokens.card_top, rgba(242, 95, 92, 0.22), clear_hover);
    let glass_fb = lerp_color(tokens.card_bottom, rgba(242, 95, 92, 0.08), clear_hover);
    let oled_rim = lerp_color(rgba(255, 255, 255, 0.10), tokens.danger, clear_hover);
    let glass_rt = lerp_color(tokens.card_rim_top, tokens.danger, clear_hover);
    renderer.draw_glass_card(
        rect,
        10.5,
        lerp_color(glass_ft, oled_fill, tokens.oled_t),
        lerp_color(glass_fb, oled_fill, tokens.oled_t),
        lerp_color(glass_rt, oled_rim, tokens.oled_t),
        lerp_color(tokens.card_rim_bottom, oled_rim, tokens.oled_t),
    )?;

    let fg = if !has_unpinned {
        let mut c = tokens.text_muted;
        c.a *= 0.45;
        c
    } else {
        lerp_color(tokens.text_secondary, tokens.danger, clear_hover)
    };
    icons::draw_trash(renderer, rect.x + 21.0, rect.y + rect.h * 0.5, fg)?;
    renderer.draw_text(
        "Clear",
        &renderer.font_small,
        RectF::new(rect.x + 28.0, rect.y, rect.w - 32.0, rect.h),
        fg,
        TextAlign::LeftCenter,
    )?;
    Ok(())
}

fn draw_panel_frame(
    renderer: &GlassRenderer,
    tokens: &ThemeTokens,
    rect: RectF,
    radius: f32,
) -> Result<()> {
    let oled_rim = rgba(255, 255, 255, 0.11);
    renderer.draw_glass_card(
        rect,
        radius,
        tokens.card_top,
        tokens.card_bottom,
        lerp_color(tokens.card_rim_top, oled_rim, tokens.oled_t),
        lerp_color(tokens.card_rim_bottom, oled_rim, tokens.oled_t),
    )
}

fn draw_disabled_prompt(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    list_rect: RectF,
) -> Result<()> {
    draw_panel_frame(renderer, tokens, list_rect, 13.0)?;

    let icon_box = RectF::new(
        list_rect.x + (list_rect.w - 36.0) * 0.5,
        list_rect.y + 24.0,
        36.0,
        36.0,
    );
    renderer.draw_rounded_card(
        icon_box,
        10.0,
        tokens.accent_soft_bottom,
        Some(tokens.accent_stroke),
    )?;
    icons::draw_clipboard_icon(
        renderer,
        icon_box.x + icon_box.w * 0.5,
        icon_box.y + icon_box.h * 0.5,
        tokens.accent,
    )?;

    let first_run = !state.config.clipboard_prompt_dismissed;
    let title = if first_run {
        "Enable Clipboard History?"
    } else {
        "Clipboard History is Off"
    };
    let body = if first_run {
        "When enabled, Kaze stores copied text, links, and images locally on this computer (%APPDATA%\\Kaze\\clipboard) so you can search and reuse them. Nothing is uploaded."
    } else {
        "Kaze is not capturing copied text, links, or images. Enable it below or in Settings to save clipboard items locally."
    };

    renderer.draw_text(
        title,
        &renderer.font_title,
        RectF::new(list_rect.x + 28.0, list_rect.y + 70.0, list_rect.w - 56.0, 26.0),
        tokens.text_primary,
        TextAlign::Center,
    )?;
    renderer.draw_text(
        body,
        &renderer.font_body,
        RectF::new(list_rect.x + 72.0, list_rect.y + 102.0, list_rect.w - 144.0, 62.0),
        tokens.text_secondary,
        TextAlign::Center,
    )?;

    let btn_y = list_rect.y + 178.0;
    let btn_h = 34.0;
    let en_w = 188.0;
    if first_run {
        let off_w = 104.0;
        let gap = 12.0;
        let start_x = list_rect.x + (list_rect.w - (en_w + gap + off_w)) * 0.5;
        let en_rect = RectF::new(start_x, btn_y, en_w, btn_h);
        let off_rect = RectF::new(start_x + en_w + gap, btn_y, off_w, btn_h);

        let en_hover = state.hover_t(HitAction::EnableClipboardFromPrompt);
        state.hit_regions.push(HitRegion {
            rect: en_rect,
            action: HitAction::EnableClipboardFromPrompt,
        });
        renderer.draw_rounded_card(
            en_rect,
            10.0,
            lerp_color(tokens.accent, tokens.text_primary, en_hover * 0.2),
            None,
        )?;
        renderer.draw_text(
            "Enable Clipboard History",
            &renderer.font_small,
            en_rect,
            tokens.accent_text_on,
            TextAlign::Center,
        )?;

        state.hit_regions.push(HitRegion {
            rect: off_rect,
            action: HitAction::DismissClipboardPrompt,
        });
        let h = state.hover_t(HitAction::DismissClipboardPrompt);
        let oled_fill = rgba(255, 255, 255, 0.04 + 0.05 * h);
        let oled_rim = rgba(255, 255, 255, 0.12 + 0.10 * h);
        if tokens.oled_t > 0.995 {
            renderer.draw_rounded_card(off_rect, 10.0, oled_fill, Some(oled_rim))?;
        } else if tokens.oled_t < 0.005 {
            renderer.draw_interactive_card(
                state,
                off_rect,
                10.0,
                false,
                HitAction::DismissClipboardPrompt,
                tokens,
            )?;
        } else {
            let glass_fill_t = lerp_color(tokens.card_top, tokens.card_hover_top, h);
            let glass_fill_b = lerp_color(tokens.card_bottom, tokens.card_hover_bottom, h);
            renderer.draw_glass_card(
                off_rect,
                10.0,
                lerp_color(glass_fill_t, oled_fill, tokens.oled_t),
                lerp_color(glass_fill_b, oled_fill, tokens.oled_t),
                lerp_color(tokens.card_rim_top, oled_rim, tokens.oled_t),
                lerp_color(tokens.card_rim_bottom, oled_rim, tokens.oled_t),
            )?;
        }
        renderer.draw_text(
            "Keep Off",
            &renderer.font_small,
            off_rect,
            tokens.text_secondary,
            TextAlign::Center,
        )?;
    } else {
        let en_rect = RectF::new(list_rect.x + (list_rect.w - en_w) * 0.5, btn_y, en_w, btn_h);
        let en_hover = state.hover_t(HitAction::EnableClipboardFromPrompt);
        state.hit_regions.push(HitRegion {
            rect: en_rect,
            action: HitAction::EnableClipboardFromPrompt,
        });
        renderer.draw_rounded_card(
            en_rect,
            10.0,
            lerp_color(tokens.accent, tokens.text_primary, en_hover * 0.2),
            None,
        )?;
        renderer.draw_text(
            "Enable Clipboard History",
            &renderer.font_small,
            en_rect,
            tokens.accent_text_on,
            TextAlign::Center,
        )?;
    }

    if !state.live.clipboard.is_empty() {
        renderer.draw_text(
            &format!(
                "{} saved item(s) on disk — use Clear above to remove unpinned items",
                state.live.clipboard.len()
            ),
            &renderer.font_micro,
            RectF::new(list_rect.x + 28.0, btn_y + 46.0, list_rect.w - 56.0, 18.0),
            tokens.text_muted,
            TextAlign::Center,
        )?;
    }

    Ok(())
}

fn draw_empty_state(
    renderer: &GlassRenderer,
    state: &AppState,
    tokens: &ThemeTokens,
    list_rect: RectF,
) -> Result<()> {
    draw_panel_frame(renderer, tokens, list_rect, 13.0)?;

    let cy = list_rect.y + list_rect.h * 0.5 - 14.0;
    let icon_box = RectF::new(list_rect.x + (list_rect.w - 34.0) * 0.5, cy - 17.0, 34.0, 34.0);
    renderer.draw_rounded_card(
        icon_box,
        9.5,
        tokens.surface_sunken,
        Some(tokens.surface_sunken_rim),
    )?;
    icons::draw_clipboard_icon(
        renderer,
        icon_box.x + icon_box.w * 0.5,
        icon_box.y + icon_box.h * 0.5,
        tokens.text_muted,
    )?;

    let msg = if state.live.clipboard.is_empty() {
        "Clipboard history is empty — copy text, links, or images anywhere"
    } else {
        match state.clip_filter {
            ClipboardFilter::All => "No matching clipboard items",
            ClipboardFilter::Text => "No matching text snippets",
            ClipboardFilter::Links => "No matching links",
            ClipboardFilter::Images => "No matching images",
        }
    };
    renderer.draw_text(
        msg,
        &renderer.font_body,
        RectF::new(list_rect.x + 24.0, cy + 26.0, list_rect.w - 48.0, 22.0),
        tokens.text_muted,
        TextAlign::Center,
    )?;
    Ok(())
}

fn draw_clip_card(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    list_rect: RectF,
    card: RectF,
    entry_idx: usize,
    now_unix: u64,
) -> Result<()> {
    let id = state.live.clipboard[entry_idx].id;
    let pin_rect = RectF::new(card.x + card.w - 56.0, card.y + card.h - 27.0, 22.0, 22.0);
    let del_rect = RectF::new(card.x + card.w - 30.0, card.y + card.h - 27.0, 22.0, 22.0);

    // Push full card hit region first, then footer buttons last (hit_regions searches in reverse).
    if let Some(vis) = card.intersect(list_rect) {
        state.hit_regions.push(HitRegion {
            rect: vis,
            action: HitAction::CopyClip(id),
        });
    }
    if let Some(vis) = pin_rect.intersect(list_rect) {
        state.hit_regions.push(HitRegion {
            rect: vis,
            action: HitAction::TogglePinClip(id),
        });
    }
    if let Some(vis) = del_rect.intersect(list_rect) {
        state.hit_regions.push(HitRegion {
            rect: vis,
            action: HitAction::DeleteClip(id),
        });
    }

    let copy_flash = state
        .clip_copied_flash
        .and_then(|(cid, t)| {
            if cid == id {
                let e = t.elapsed().as_secs_f32();
                if e < 1.25 {
                    Some((1.0 - (e / 1.25)).clamp(0.0, 1.0))
                } else {
                    None
                }
            } else {
                None
            }
        })
        .unwrap_or(0.0);

    let row_hover = state
        .hover_t(HitAction::CopyClip(id))
        .max(state.hover_t(HitAction::TogglePinClip(id)))
        .max(state.hover_t(HitAction::DeleteClip(id)));
    let pin_hover = state.hover_t(HitAction::TogglePinClip(id));
    let del_hover = state.hover_t(HitAction::DeleteClip(id));

    let entry = &state.live.clipboard[entry_idx];

    // Card Background & Border (smoothly interpolated between Glass and OLED Black)
    let o = tokens.oled_t.clamp(0.0, 1.0);
    let mut glass_ft = tokens.card_top;
    let mut glass_fb = tokens.card_bottom;
    let mut glass_rt = tokens.card_rim_top;
    if entry.pinned {
        glass_ft = lerp_color(glass_ft, tokens.accent_soft_top, 0.24);
        glass_fb = lerp_color(glass_fb, tokens.accent_soft_bottom, 0.20);
        glass_rt = lerp_color(glass_rt, tokens.accent_stroke, 0.55);
    }
    let g_ft = lerp_color(
        lerp_color(glass_ft, tokens.card_hover_top, row_hover),
        tokens.accent_soft_top,
        copy_flash,
    );
    let g_fb = lerp_color(
        lerp_color(glass_fb, tokens.card_hover_bottom, row_hover),
        tokens.accent_soft_bottom,
        copy_flash,
    );
    let g_rt = lerp_color(
        lerp_color(glass_rt, tokens.accent_stroke, row_hover * 0.35),
        tokens.accent_stroke,
        copy_flash,
    );

    let oled_hover_fill = if entry.pinned {
        lerp_color(rgba(255, 255, 255, 0.045), tokens.accent_soft_top, 0.32)
    } else {
        rgba(255, 255, 255, 0.05)
    };
    let o_fill = lerp_color(
        lerp_color(rgba(0, 0, 0, 0.0), oled_hover_fill, row_hover),
        tokens.accent_soft_top,
        copy_flash,
    );
    let o_rim = lerp_color(
        lerp_color(
            if entry.pinned {
                tokens.accent_stroke
            } else {
                rgba(255, 255, 255, 0.105)
            },
            if entry.pinned {
                tokens.accent
            } else {
                rgba(255, 255, 255, 0.23)
            },
            row_hover,
        ),
        tokens.accent,
        copy_flash,
    );

    renderer.draw_glass_card(
        card,
        CARD_RADIUS,
        lerp_color(g_ft, o_fill, o),
        lerp_color(g_fb, o_fill, o),
        lerp_color(g_rt, o_rim, o),
        lerp_color(tokens.card_rim_bottom, o_rim, o),
    )?;

    // Main Content Area (top 54px of card)
    let pad_x = 12.0;
    let inner_w = card.w - pad_x * 2.0;
    let content_top = card.y + 10.0;

    match entry.kind {
        ClipboardKind::Text => {
            let snippet = normalize_text_snippet(&entry.text, &entry.preview);
            let font = if looks_like_code(&snippet) {
                &renderer.font_mono
            } else {
                &renderer.font_body
            };
            renderer.draw_text_wrapped(
                &snippet,
                font,
                RectF::new(card.x + pad_x, content_top, inner_w, 50.0),
                tokens.text_primary,
            )?;
        }
        ClipboardKind::Link => {
            let trimmed = entry.text.trim();
            let (host, rest) = split_link_parts(trimmed);
            renderer.draw_text(
                host,
                &renderer.font_label,
                RectF::new(card.x + pad_x, content_top, inner_w, 17.0),
                tokens.accent,
                TextAlign::LeftCenter,
            )?;
            let url_body = if rest.is_empty() { trimmed } else { rest };
            renderer.draw_text_wrapped(
                url_body,
                &renderer.font_small,
                RectF::new(card.x + pad_x, content_top + 19.0, inner_w, 32.0),
                tokens.text_secondary,
            )?;
        }
        ClipboardKind::Image => {
            let stage_rect = RectF::new(card.x + 11.0, card.y + 9.0, 114.0, 54.0);
            let stage_rim = lerp_color(tokens.surface_sunken_rim, rgba(255, 255, 255, 0.13), o);
            renderer.draw_rounded_card(stage_rect, 8.0, tokens.surface_sunken, Some(stage_rim))?;

            let inner_thumb = RectF::new(
                stage_rect.x + 2.0,
                stage_rect.y + 2.0,
                stage_rect.w - 4.0,
                stage_rect.h - 4.0,
            );
            let drawn = entry
                .thumb
                .as_ref()
                .and_then(|t| renderer.draw_decoded_thumb_fit(id, t, inner_thumb, 6.0).ok())
                .unwrap_or(false);
            if !drawn {
                icons::draw_image_icon(
                    renderer,
                    stage_rect.x + stage_rect.w * 0.5,
                    stage_rect.y + stage_rect.h * 0.5,
                    tokens.text_secondary,
                )?;
            }

            let info_x = stage_rect.x + stage_rect.w + 11.0;
            let info_w = (card.x + card.w - pad_x - info_x).max(60.0);
            renderer.draw_text(
                "Image",
                &renderer.font_label,
                RectF::new(info_x, card.y + 12.0, info_w, 17.0),
                tokens.text_primary,
                TextAlign::LeftCenter,
            )?;
            renderer.draw_text(
                &format!("{} × {} px", entry.image_w, entry.image_h),
                &renderer.font_small,
                RectF::new(info_x, card.y + 30.0, info_w, 15.0),
                tokens.text_secondary,
                TextAlign::LeftCenter,
            )?;
            renderer.draw_text(
                image_orientation_label(entry.image_w, entry.image_h),
                &renderer.font_micro,
                RectF::new(info_x, card.y + 46.0, info_w, 14.0),
                tokens.text_muted,
                TextAlign::LeftCenter,
            )?;
        }
    }

    // Bottom Footer Strip: Type Icon + Metadata/Time on Left, Progressive Pin & Delete on Right
    let foot_y = card.y + card.h - 24.0;
    let foot_h = 16.0;
    let foot_cy = foot_y + foot_h * 0.5;
    let icon_cx = card.x + pad_x + 5.0;

    if copy_flash > 0.05 {
        icons::draw_check(renderer, icon_cx, foot_cy, 0.9, tokens.accent)?;
        renderer.draw_text(
            "Copied to clipboard",
            &renderer.font_micro,
            RectF::new(card.x + pad_x + 15.0, foot_y, pin_rect.x - card.x - pad_x - 20.0, foot_h),
            tokens.accent,
            TextAlign::LeftCenter,
        )?;
    } else {
        let icon_color = if entry.pinned {
            tokens.accent
        } else {
            tokens.text_muted
        };
        match entry.kind {
            ClipboardKind::Text => icons::draw_doc_text(renderer, icon_cx, foot_cy, icon_color)?,
            ClipboardKind::Link => icons::draw_link(renderer, icon_cx, foot_cy, icon_color)?,
            ClipboardKind::Image => icons::draw_image_icon(renderer, icon_cx, foot_cy, icon_color)?,
        }

        let rel = format_relative_time(entry.timestamp_unix, now_unix);
        let detail = match entry.kind {
            ClipboardKind::Text => {
                let chars = entry.text.chars().count();
                format!("{} · {}", format_char_count(chars), rel)
            }
            ClipboardKind::Link => format!("Link · {}", rel),
            ClipboardKind::Image => format!("{}×{} · {}", entry.image_w, entry.image_h, rel),
        };
        let actions_left = if entry.pinned || row_hover > 0.05 {
            pin_rect.x - 6.0
        } else {
            card.x + card.w - pad_x
        };
        renderer.draw_text(
            &detail,
            &renderer.font_micro,
            RectF::new(
                card.x + pad_x + 16.0,
                foot_y,
                (actions_left - (card.x + pad_x + 16.0)).max(40.0),
                foot_h,
            ),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
    }

    // Progressive-disclosure Pin & Delete controls
    let pin_vis = if entry.pinned { 1.0 } else { row_hover };
    if pin_vis > 0.02 {
        if entry.pinned {
            let mut bg = tokens.accent_soft_top;
            bg.a = (bg.a + 0.10 * pin_hover).clamp(0.0, 1.0);
            renderer.draw_rounded_card(pin_rect, 6.5, bg, None)?;
        } else if pin_hover > 0.01 {
            let mut bg = tokens.nav_pill_hover;
            bg.a *= pin_hover * pin_vis;
            renderer.draw_rounded_card(pin_rect, 6.5, bg, None)?;
        }
        let mut pin_fg = if entry.pinned {
            tokens.accent
        } else {
            lerp_color(tokens.text_muted, tokens.text_primary, pin_hover)
        };
        pin_fg.a *= pin_vis;
        icons::draw_pin(
            renderer,
            pin_rect.x + pin_rect.w * 0.5,
            pin_rect.y + pin_rect.h * 0.5,
            entry.pinned,
            pin_fg,
        )?;
    }

    if row_hover > 0.02 {
        if del_hover > 0.01 {
            renderer.draw_rounded_card(
                del_rect,
                6.5,
                rgba(242, 95, 92, 0.22 * del_hover * row_hover),
                None,
            )?;
        }
        let mut del_fg = lerp_color(tokens.text_muted, tokens.danger, del_hover);
        del_fg.a *= row_hover;
        icons::draw_close_x(
            renderer,
            del_rect.x + del_rect.w * 0.5,
            del_rect.y + del_rect.h * 0.5,
            3.5,
            del_fg,
        )?;
    }

    Ok(())
}

fn normalize_text_snippet(text: &str, fallback: &str) -> String {
    let source = if text.trim().is_empty() { fallback } else { text };
    let mut out = String::with_capacity(source.len().min(280));
    let mut last_was_newline = false;
    for line in source.trim().lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !last_was_newline && !out.is_empty() {
                out.push('\n');
                last_was_newline = true;
            }
            continue;
        }
        if !out.is_empty() && !last_was_newline {
            out.push('\n');
        }
        out.push_str(trimmed);
        last_was_newline = false;
        if out.len() >= 260 {
            break;
        }
    }
    if out.chars().count() > 260 {
        let mut truncated: String = out.chars().take(259).collect();
        truncated.push('…');
        truncated
    } else {
        out
    }
}

fn looks_like_code(s: &str) -> bool {
    let t = s.trim();
    if t.starts_with('#') && t.len() <= 9 && t[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    t.contains("=>")
        || t.contains("::")
        || t.contains("</")
        || t.starts_with("fn ")
        || t.starts_with("const ")
        || t.starts_with("let ")
        || t.starts_with("SELECT ")
        || t.starts_with("git ")
        || t.starts_with("cargo ")
        || t.starts_with("npm ")
        || (t.contains('{') && t.contains('}'))
}

fn split_link_parts(url: &str) -> (&str, &str) {
    let no_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let no_www = no_scheme.strip_prefix("www.").unwrap_or(no_scheme);
    match no_www.find('/') {
        Some(idx) => {
            let host = &no_www[..idx];
            let rest = &no_www[idx..];
            if rest == "/" {
                (host, "")
            } else {
                (host, rest)
            }
        }
        None => (no_www, ""),
    }
}

fn image_orientation_label(w: u32, h: u32) -> &'static str {
    let wu = w as u64;
    let hu = h as u64;
    if wu * 4 > hu * 5 {
        "Landscape"
    } else if hu * 4 > wu * 5 {
        "Portrait"
    } else {
        "Square"
    }
}

fn format_char_count(n: usize) -> String {
    if n >= 1000 {
        format!("{:.1}k chars", n as f32 / 1000.0)
    } else if n == 1 {
        "1 char".to_string()
    } else {
        format!("{} chars", n)
    }
}

fn format_relative_time(ts_unix: u64, now_unix: u64) -> String {
    if ts_unix == 0 || now_unix == 0 || ts_unix > now_unix {
        return "now".to_string();
    }
    let diff = now_unix - ts_unix;
    if diff < 45 {
        "now".to_string()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86_400 {
        format!("{}h", diff / 3600)
    } else if diff < 604_800 {
        format!("{}d", diff / 86_400)
    } else {
        format!("{}w", diff / 604_800)
    }
}
