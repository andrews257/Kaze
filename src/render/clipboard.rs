use crate::render::{icons, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::sys::clipboard::{ClipboardFilter, ClipboardKind};
use crate::theme::{rgba, ThemeTokens};
use windows::core::Result;

/// Renders Section 5's Clipboard tab: search bar, type filters, and disk-backed history list.
pub fn draw_clipboard_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    // 1. Top Toolbar: Search Box + Filter Pills + Clear Unpinned Button
    let bar_h = 32.0;
    let clear_w = 56.0;
    let filter_w = 46.0;
    let filter_gap = 4.0;
    let filters_total =
        ClipboardFilter::ALL.len() as f32 * filter_w + (ClipboardFilter::ALL.len() - 1) as f32 * filter_gap;
    let search_w = (content.w - filters_total - clear_w - 20.0).max(160.0);

    let search_rect = RectF::new(content.x, content.y, search_w, bar_h);
    let search_hover = state.hover_action == Some(HitAction::FocusClipSearch);
    state.hit_regions.push(HitRegion {
        rect: search_rect,
        action: HitAction::FocusClipSearch,
    });

    renderer.draw_glass_card(
        search_rect,
        10.0,
        if state.clip_search_active {
            tokens.nav_pill_active_top
        } else if search_hover {
            tokens.card_hover_top
        } else {
            tokens.card_top
        },
        if state.clip_search_active {
            tokens.nav_pill_active_bottom
        } else if search_hover {
            tokens.card_hover_bottom
        } else {
            tokens.card_bottom
        },
        if state.clip_search_active {
            tokens.accent_stroke
        } else {
            tokens.card_rim_top
        },
        tokens.card_rim_bottom,
    )?;

    icons::draw_search(
        renderer,
        search_rect.x + 15.0,
        search_rect.y + bar_h * 0.5,
        if state.clip_search_active {
            tokens.accent
        } else {
            tokens.text_muted
        },
    )?;

    let has_query = !state.clip_search.is_empty();
    let query_w = search_rect.w - if has_query { 54.0 } else { 36.0 };
    let search_label = if state.clip_search_active {
        if has_query {
            format!("{}|", state.clip_search)
        } else {
            "Type to filter...".to_string()
        }
    } else if has_query {
        state.clip_search.clone()
    } else {
        "Search clipboard history...".to_string()
    };

    renderer.draw_text(
        &search_label,
        &renderer.font_small,
        RectF::new(search_rect.x + 28.0, search_rect.y, query_w, bar_h),
        if has_query {
            tokens.text_primary
        } else {
            tokens.text_muted
        },
        TextAlign::LeftCenter,
    )?;

    if has_query {
        let x_rect = RectF::new(search_rect.x + search_rect.w - 26.0, search_rect.y + 4.0, 22.0, 24.0);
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
            3.5,
            if x_hover {
                tokens.text_primary
            } else {
                tokens.text_muted
            },
        )?;
    }

    // Filter Pills (All / Text / Links / Images)
    let mut fx = search_rect.x + search_rect.w + 10.0;
    for filter in ClipboardFilter::ALL {
        let pill = RectF::new(fx, content.y, filter_w, bar_h);
        fx += filter_w + filter_gap;
        let action = HitAction::SetClipFilter(filter);
        let active = state.clip_filter == filter;
        let hovered = state.hover_action == Some(action);
        state.hit_regions.push(HitRegion { rect: pill, action });

        if active {
            renderer.draw_glass_card(
                pill,
                9.0,
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )?;
        } else if hovered {
            renderer.draw_glass_card(
                pill,
                9.0,
                tokens.card_hover_top,
                tokens.card_hover_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
        } else {
            renderer.draw_glass_card(
                pill,
                9.0,
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
        }
        renderer.draw_text(
            filter.label(),
            &renderer.font_small,
            pill,
            if active {
                tokens.accent
            } else if hovered {
                tokens.text_primary
            } else {
                tokens.text_secondary
            },
            TextAlign::Center,
        )?;
    }

    // Clear Unpinned Button
    let clear_rect = RectF::new(content.x + content.w - clear_w, content.y, clear_w, bar_h);
    let clear_hover = state.hover_action == Some(HitAction::ClearUnpinnedClips);
    state.hit_regions.push(HitRegion {
        rect: clear_rect,
        action: HitAction::ClearUnpinnedClips,
    });
    renderer.draw_glass_card(
        clear_rect,
        9.0,
        if clear_hover {
            rgba(242, 95, 92, 0.22)
        } else {
            tokens.card_top
        },
        if clear_hover {
            rgba(242, 95, 92, 0.08)
        } else {
            tokens.card_bottom
        },
        if clear_hover {
            tokens.danger
        } else {
            tokens.card_rim_top
        },
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        "Clear",
        &renderer.font_small,
        clear_rect,
        if clear_hover {
            tokens.danger
        } else {
            tokens.text_secondary
        },
        TextAlign::Center,
    )?;

    // 2. Scrollable Clipboard History List
    let list_y = content.y + bar_h + 10.0;
    let list_rect = RectF::new(
        content.x,
        list_y,
        content.w,
        (content.y + content.h - list_y).max(60.0),
    );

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
        state.clip_max_scroll = 0.0;
        state.clip_scroll_target = 0.0;
        state.clip_scroll_anim = 0.0;
        renderer.draw_glass_card(
            list_rect,
            12.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        let msg = if state.live.clipboard.is_empty() {
            "Clipboard history is empty — copy text, links, or images anywhere"
        } else {
            "No matching clipboard items"
        };
        renderer.draw_text(msg, &renderer.font_body, list_rect, tokens.text_muted, TextAlign::Center)?;
        return Ok(());
    }

    let row_h = 54.0;
    let gap = 7.0;
    let total_h = filtered.len() as f32 * row_h + (filtered.len().saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - list_rect.h).max(0.0);
    state.clip_max_scroll = max_scroll;
    state.clip_scroll_target = state.clip_scroll_target.clamp(0.0, max_scroll);
    state.clip_scroll_anim = state.clip_scroll_anim.clamp(0.0, max_scroll);

    let scroll = state.clip_scroll_anim;
    let row_w = list_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };

    renderer.push_clip(list_rect);

    for (vis_idx, &entry_idx) in filtered.iter().enumerate() {
        let ry = list_y + vis_idx as f32 * (row_h + gap) - scroll;
        if ry + row_h < list_rect.y - 2.0 || ry > list_rect.y + list_rect.h + 2.0 {
            continue;
        }

        let entry = &state.live.clipboard[entry_idx];
        let id = entry.id;
        let row = RectF::new(list_rect.x, ry, row_w, row_h);

        let pin_rect = RectF::new(row.x + row.w - 64.0, row.y + 13.0, 26.0, 28.0);
        let del_rect = RectF::new(row.x + row.w - 34.0, row.y + 13.0, 26.0, 28.0);
        let copy_rect = RectF::new(row.x, row.y, row.w - 68.0, row.h);

        if let Some(vis) = copy_rect.intersect(list_rect) {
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

        let copied_recently = state
            .clip_copied_flash
            .map(|(cid, t)| cid == id && t.elapsed().as_secs_f32() < 1.2)
            .unwrap_or(false);
        let row_hover = state.hover_action == Some(HitAction::CopyClip(id))
            || state.hover_action == Some(HitAction::TogglePinClip(id))
            || state.hover_action == Some(HitAction::DeleteClip(id));

        let (ft, fb, rt, rb) = if copied_recently {
            (
                tokens.accent_soft_top,
                tokens.accent_soft_bottom,
                tokens.accent_stroke,
                tokens.card_rim_bottom,
            )
        } else if row_hover {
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

        // Left Badge / Image Thumbnail
        let thumb_rect = RectF::new(row.x + 10.0, row.y + 8.0, 38.0, 38.0);
        match entry.kind {
            ClipboardKind::Image => {
                let drawn = entry
                    .thumb
                    .as_ref()
                    .and_then(|t| renderer.draw_decoded_thumb(id, t, thumb_rect, 8.0).ok())
                    .unwrap_or(false);
                if !drawn {
                    renderer.draw_rounded_card(thumb_rect, 8.0, tokens.nav_pill_hover, None)?;
                    renderer.draw_text(
                        "IMG",
                        &renderer.font_small,
                        thumb_rect,
                        tokens.text_secondary,
                        TextAlign::Center,
                    )?;
                }
            }
            ClipboardKind::Link => {
                renderer.draw_rounded_card(thumb_rect, 8.0, tokens.accent_soft_bottom, None)?;
                icons::draw_link(
                    renderer,
                    thumb_rect.x + thumb_rect.w * 0.5,
                    thumb_rect.y + thumb_rect.h * 0.5,
                    tokens.accent,
                )?;
            }
            ClipboardKind::Text => {
                renderer.draw_rounded_card(thumb_rect, 8.0, tokens.nav_pill_hover, None)?;
                icons::draw_doc_text(
                    renderer,
                    thumb_rect.x + thumb_rect.w * 0.5,
                    thumb_rect.y + thumb_rect.h * 0.5,
                    tokens.text_secondary,
                )?;
            }
        }

        // Entry Preview & Metadata
        let text_x = thumb_rect.x + thumb_rect.w + 12.0;
        let text_w = (pin_rect.x - 10.0 - text_x).max(80.0);
        renderer.draw_text(
            &entry.preview,
            &renderer.font_label,
            RectF::new(text_x, row.y + 8.0, text_w, 19.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let meta = if copied_recently {
            "Copied to clipboard!".to_string()
        } else {
            let kind_str = match entry.kind {
                ClipboardKind::Link => "Link".to_string(),
                ClipboardKind::Image => format!("Image · {}×{}", entry.image_w, entry.image_h),
                ClipboardKind::Text => format!("Text · {} chars", entry.text.chars().count()),
            };
            if entry.pinned {
                format!("{} · Pinned", kind_str)
            } else {
                kind_str
            }
        };
        renderer.draw_text(
            &meta,
            &renderer.font_small,
            RectF::new(text_x, row.y + 28.0, text_w, 16.0),
            if copied_recently || entry.pinned {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::LeftCenter,
        )?;

        // Pin & Delete action buttons
        let pin_hover = state.hover_action == Some(HitAction::TogglePinClip(id));
        if entry.pinned || pin_hover {
            renderer.draw_rounded_card(
                pin_rect,
                7.0,
                if entry.pinned {
                    tokens.accent_soft_top
                } else {
                    tokens.nav_pill_hover
                },
                None,
            )?;
        }
        icons::draw_pin(
            renderer,
            pin_rect.x + pin_rect.w * 0.5,
            pin_rect.y + pin_rect.h * 0.5,
            entry.pinned,
            if entry.pinned {
                tokens.accent
            } else if pin_hover {
                tokens.text_primary
            } else {
                tokens.text_muted
            },
        )?;

        let del_hover = state.hover_action == Some(HitAction::DeleteClip(id));
        if del_hover {
            renderer.draw_rounded_card(del_rect, 7.0, rgba(242, 95, 92, 0.20), None)?;
        }
        icons::draw_close_x(
            renderer,
            del_rect.x + del_rect.w * 0.5,
            del_rect.y + del_rect.h * 0.5,
            3.8,
            if del_hover {
                tokens.danger
            } else {
                tokens.text_muted
            },
        )?;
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

    renderer.pop_clip();
    Ok(())
}
