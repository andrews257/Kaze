use crate::render::{icons, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::sys::shelf::format_size;
use crate::theme::{rgba, ThemeTokens};
use windows::core::Result;

const SHELF_BITMAP_TAG: u64 = 0x6000_0000_0000_0000;

/// Renders Section 9's Shelf (Dropshelf) tab: drag files in to hold, then drag out anywhere.
pub fn draw_shelf_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let items = &state.live.shelf;
    let bar_h = 32.0;

    let clear_w = 58.0;
    let add_w = 66.0;
    let drag_all_w = if items.len() > 1 { 84.0 } else { 0.0 };

    let clear_rect = RectF::new(content.x + content.w - clear_w, content.y, clear_w, bar_h);
    let add_rect = RectF::new(clear_rect.x - add_w - 6.0, content.y, add_w, bar_h);
    let drag_all_rect = RectF::new(add_rect.x - drag_all_w - 6.0, content.y, drag_all_w, bar_h);

    let title_w = (if drag_all_w > 0.0 {
        drag_all_rect.x
    } else {
        add_rect.x
    } - content.x
        - 10.0)
        .max(160.0);

    let title = if state.shelf_drag_hover {
        "Drop files to hold on Shelf...".to_string()
    } else if items.is_empty() {
        "Dropshelf · Hold & drag files anywhere".to_string()
    } else if items.len() == 1 {
        "Dropshelf · 1 item held (drag any card out)".to_string()
    } else {
        format!("Dropshelf · {} items held (drag any card out)", items.len())
    };
    renderer.draw_text(
        &title,
        &renderer.font_label,
        RectF::new(content.x + 2.0, content.y, title_w, bar_h),
        if state.shelf_drag_hover {
            tokens.accent
        } else {
            tokens.text_primary
        },
        TextAlign::LeftCenter,
    )?;

    if drag_all_w > 0.0 {
        let hover = state.hover_action == Some(HitAction::DragAllShelf);
        state.hit_regions.push(HitRegion {
            rect: drag_all_rect,
            action: HitAction::DragAllShelf,
        });
        renderer.draw_glass_card(
            drag_all_rect,
            9.0,
            if hover {
                tokens.accent
            } else {
                tokens.accent_soft_top
            },
            if hover {
                tokens.accent
            } else {
                tokens.accent_soft_bottom
            },
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            "Drag All",
            &renderer.font_small,
            drag_all_rect,
            if hover {
                tokens.accent_text_on
            } else {
                tokens.accent
            },
            TextAlign::Center,
        )?;
    }

    let add_hover = state.hover_action == Some(HitAction::AddShelfFiles);
    state.hit_regions.push(HitRegion {
        rect: add_rect,
        action: HitAction::AddShelfFiles,
    });
    renderer.draw_glass_card(
        add_rect,
        9.0,
        if add_hover {
            tokens.card_hover_top
        } else {
            tokens.card_top
        },
        if add_hover {
            tokens.card_hover_bottom
        } else {
            tokens.card_bottom
        },
        tokens.card_rim_top,
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        "+ Add",
        &renderer.font_small,
        add_rect,
        tokens.text_primary,
        TextAlign::Center,
    )?;

    let clr_hover = !items.is_empty() && state.hover_action == Some(HitAction::ClearShelf);
    if !items.is_empty() {
        state.hit_regions.push(HitRegion {
            rect: clear_rect,
            action: HitAction::ClearShelf,
        });
    }
    renderer.draw_glass_card(
        clear_rect,
        9.0,
        if clr_hover {
            rgba(242, 95, 92, 0.22)
        } else {
            tokens.card_top
        },
        if clr_hover {
            rgba(242, 95, 92, 0.08)
        } else {
            tokens.card_bottom
        },
        if clr_hover {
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
        if items.is_empty() {
            tokens.text_muted
        } else if clr_hover {
            tokens.danger
        } else {
            tokens.text_secondary
        },
        TextAlign::Center,
    )?;

    // 2. Drop Zone / Held Files Grid
    let zone_y = content.y + bar_h + 12.0;
    let zone_rect = RectF::new(
        content.x,
        zone_y,
        content.w,
        (content.y + content.h - zone_y).max(120.0),
    );

    if items.is_empty() {
        state.shelf_max_scroll = 0.0;
        state.shelf_scroll_target = 0.0;
        state.shelf_scroll_anim = 0.0;
        renderer.draw_glass_card(
            zone_rect,
            13.0,
            if state.shelf_drag_hover {
                tokens.accent_soft_top
            } else {
                tokens.card_top
            },
            if state.shelf_drag_hover {
                tokens.accent_soft_bottom
            } else {
                tokens.card_bottom
            },
            if state.shelf_drag_hover {
                tokens.accent_stroke
            } else {
                tokens.card_rim_top
            },
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            if state.shelf_drag_hover {
                "Release to drop files onto Athena"
            } else {
                "Drag files or folders onto Athena (or click + Add)"
            },
            &renderer.font_title,
            RectF::new(zone_rect.x + 20.0, zone_rect.y + zone_rect.h * 0.5 - 24.0, zone_rect.w - 40.0, 24.0),
            if state.shelf_drag_hover {
                tokens.accent
            } else {
                tokens.text_primary
            },
            TextAlign::Center,
        )?;
        renderer.draw_text(
            "Then drag any held file out to File Explorer, browsers, Discord, or any app",
            &renderer.font_small,
            RectF::new(zone_rect.x + 20.0, zone_rect.y + zone_rect.h * 0.5 + 4.0, zone_rect.w - 40.0, 20.0),
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    if state.shelf_drag_hover {
        renderer.draw_glass_card(
            zone_rect,
            13.0,
            tokens.accent_soft_top,
            tokens.accent_soft_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
        )?;
    }

    let cols = 4usize;
    let gap = 10.0;
    let rows = (items.len() + cols - 1) / cols;
    let tile_h = 88.0;
    let total_h = rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - zone_rect.h).max(0.0);

    state.shelf_max_scroll = max_scroll;
    state.shelf_scroll_target = state.shelf_scroll_target.clamp(0.0, max_scroll);
    state.shelf_scroll_anim = state.shelf_scroll_anim.clamp(0.0, max_scroll);

    let scroll = state.shelf_scroll_anim;
    let usable_w = zone_rect.w - if max_scroll > 0.5 { 10.0 } else { 0.0 };
    let tile_w = (usable_w - gap * (cols as f32 - 1.0)) / cols as f32;

    renderer.push_clip(zone_rect);

    let snap: Vec<(u64, String, bool, u64)> = items
        .iter()
        .map(|i| (i.id, i.name.clone(), i.is_dir, i.size_bytes))
        .collect();

    for (idx, (id, name, is_dir, size_bytes)) in snap.iter().enumerate() {
        let r = idx / cols;
        let c = idx % cols;
        let ty = zone_y + r as f32 * (tile_h + gap) - scroll;
        if ty + tile_h < zone_rect.y - 2.0 || ty > zone_rect.y + zone_rect.h + 2.0 {
            continue;
        }
        let tx = zone_rect.x + c as f32 * (tile_w + gap);
        let tile = RectF::new(tx, ty, tile_w, tile_h);

        let rm_rect = RectF::new(tile.x + tile.w - 24.0, tile.y + 4.0, 20.0, 20.0);
        let drag_action = HitAction::ShelfItemDrag(*id);
        let rm_action = HitAction::RemoveShelfItem(*id);

        if let Some(vis) = tile.intersect(zone_rect) {
            state.hit_regions.push(HitRegion {
                rect: vis,
                action: drag_action,
            });
        }
        if let Some(vis) = rm_rect.intersect(zone_rect) {
            state.hit_regions.push(HitRegion {
                rect: vis,
                action: rm_action,
            });
        }

        let hovered = state.hover_action == Some(drag_action);
        let rm_hover = state.hover_action == Some(rm_action);

        renderer.draw_glass_card(
            tile,
            12.0,
            if hovered {
                tokens.card_hover_top
            } else {
                tokens.card_top
            },
            if hovered {
                tokens.card_hover_bottom
            } else {
                tokens.card_bottom
            },
            if hovered {
                tokens.accent_stroke
            } else {
                tokens.card_rim_top
            },
            tokens.card_rim_bottom,
        )?;

        let icon_rect = RectF::new(tile.x + (tile.w - 34.0) * 0.5, tile.y + 10.0, 34.0, 34.0);
        let drawn = state.live.shelf[idx]
            .icon
            .as_ref()
            .and_then(|ic| {
                renderer
                    .draw_decoded_thumb(SHELF_BITMAP_TAG | *id, ic, icon_rect, 7.0)
                    .ok()
            })
            .unwrap_or(false);
        if !drawn {
            renderer.draw_rounded_card(icon_rect, 8.0, tokens.nav_pill_hover, None)?;
            renderer.draw_text(
                if *is_dir { "DIR" } else { "FILE" },
                &renderer.font_small,
                icon_rect,
                tokens.accent,
                TextAlign::Center,
            )?;
        }

        renderer.draw_text(
            name,
            &renderer.font_small,
            RectF::new(tile.x + 8.0, tile.y + 48.0, tile.w - 16.0, 17.0),
            tokens.text_primary,
            TextAlign::Center,
        )?;
        let sub = if hovered {
            "Drag out".to_string()
        } else {
            format_size(*size_bytes, *is_dir)
        };
        renderer.draw_text(
            &sub,
            &renderer.font_small,
            RectF::new(tile.x + 8.0, tile.y + 65.0, tile.w - 16.0, 14.0),
            if hovered {
                tokens.accent
            } else {
                tokens.text_muted
            },
            TextAlign::Center,
        )?;

        if hovered || rm_hover {
            if rm_hover {
                renderer.draw_rounded_card(rm_rect, 6.0, rgba(242, 95, 92, 0.22), None)?;
            }
            icons::draw_close_x(
                renderer,
                rm_rect.x + rm_rect.w * 0.5,
                rm_rect.y + rm_rect.h * 0.5,
                3.2,
                if rm_hover {
                    tokens.danger
                } else {
                    tokens.text_muted
                },
            )?;
        }
    }

    if max_scroll > 0.5 {
        let track_x = zone_rect.x + zone_rect.w - 4.0;
        let thumb_h = ((zone_rect.h / total_h) * zone_rect.h).clamp(24.0, zone_rect.h * 0.8);
        let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_y = zone_rect.y + ratio * (zone_rect.h - thumb_h);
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
