use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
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
    // Prune any stale selections if items were removed outside the UI click path.
    state
        .shelf_selected
        .retain(|id| items.iter().any(|item| item.id == *id));
    let selected_count = state.shelf_selected.len();
    let bar_h = 32.0;

    let clear_w = 58.0;
    let add_w = 66.0;
    let drag_all_w = if selected_count > 0 || items.len() > 1 {
        84.0
    } else {
        0.0
    };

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
        let hover = state.hover_t(HitAction::DragAllShelf);
        state.hit_regions.push(HitRegion {
            rect: drag_all_rect,
            action: HitAction::DragAllShelf,
        });
        renderer.draw_accent_glass_disc(
            drag_all_rect,
            9.0,
            tokens.accent_soft_top,
            tokens.accent_soft_bottom,
            tokens.accent_stroke,
            tokens.card_rim_bottom,
            tokens.accent,
            hover,
            hover,
            tokens.oled_t,
        )?;
        let drag_label = if selected_count > 0 {
            format!("Drag ({})", selected_count)
        } else {
            "Drag All".to_string()
        };
        renderer.draw_text(
            &drag_label,
            &renderer.font_small,
            drag_all_rect,
            lerp_color(tokens.accent_text, tokens.accent_text_on, hover),
            TextAlign::Center,
        )?;
    }

    state.hit_regions.push(HitRegion {
        rect: add_rect,
        action: HitAction::AddShelfFiles,
    });
    renderer.draw_interactive_card(
        state,
        add_rect,
        9.0,
        false,
        HitAction::AddShelfFiles,
        tokens,
    )?;
    renderer.draw_text(
        "+ Add",
        &renderer.font_small,
        add_rect,
        tokens.text_primary,
        TextAlign::Center,
    )?;

    let clr_hover = if !items.is_empty() {
        state.hover_t(HitAction::ClearShelf)
    } else {
        0.0
    };
    if !items.is_empty() {
        state.hit_regions.push(HitRegion {
            rect: clear_rect,
            action: HitAction::ClearShelf,
        });
    }
    renderer.draw_glass_card(
        clear_rect,
        9.0,
        lerp_color(tokens.card_top, rgba(242, 95, 92, 0.22), clr_hover),
        lerp_color(tokens.card_bottom, rgba(242, 95, 92, 0.08), clr_hover),
        lerp_color(tokens.card_rim_top, tokens.danger, clr_hover),
        tokens.card_rim_bottom,
    )?;
    renderer.draw_text(
        "Clear",
        &renderer.font_small,
        clear_rect,
        if items.is_empty() {
            tokens.text_muted
        } else {
            lerp_color(tokens.text_secondary, tokens.danger, clr_hover)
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
        let pulse = if state.shelf_drag_hover {
            0.55 + 0.45 * (state.pulse_phase.sin() * 0.5 + 0.5)
        } else {
            0.0
        };
        renderer.draw_glass_card(
            zone_rect,
            13.0,
            lerp_color(tokens.card_top, tokens.accent_soft_top, pulse),
            lerp_color(tokens.card_bottom, tokens.accent_soft_bottom, pulse),
            lerp_color(tokens.card_rim_top, tokens.accent_stroke, pulse),
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            if state.shelf_drag_hover {
                "Release to drop files onto Kaze"
            } else {
                "Drag files or folders onto Kaze (or click + Add)"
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
        let pulse = 0.55 + 0.45 * (state.pulse_phase.sin() * 0.5 + 0.5);
        renderer.draw_glass_card(
            zone_rect,
            13.0,
            lerp_color(tokens.card_top, tokens.accent_soft_top, pulse),
            lerp_color(tokens.card_bottom, tokens.accent_soft_bottom, pulse),
            lerp_color(tokens.card_rim_top, tokens.accent_stroke, pulse),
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

    let snap: Vec<(u64, String, bool, u64)> = items
        .iter()
        .map(|i| (i.id, i.name.clone(), i.is_dir, i.size_bytes))
        .collect();

    renderer.scroll_fade_v(zone_rect, scroll, max_scroll, || {
        for (idx, (id, name, is_dir, size_bytes)) in snap.iter().enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            let ty = zone_y + r as f32 * (tile_h + gap) - scroll;
            if ty + tile_h < zone_rect.y - 2.0 || ty > zone_rect.y + zone_rect.h + 2.0 {
                continue;
            }
            let tx = zone_rect.x + c as f32 * (tile_w + gap);
            let tile = RectF::new(tx, ty, tile_w, tile_h);

            let rm_rect = RectF::new(tile.x + 4.0, tile.y + 4.0, 18.0, 18.0);
            let check_rect = RectF::new(tile.x + tile.w - 22.0, tile.y + 4.0, 18.0, 18.0);
            let drag_action = HitAction::ShelfItemDrag(*id);
            let check_action = HitAction::ToggleSelectShelfItem(*id);
            let rm_action = HitAction::RemoveShelfItem(*id);
            let is_selected = state.shelf_selected.contains(id);

            if let Some(vis) = tile.intersect(zone_rect) {
                state.hit_regions.push(HitRegion {
                    rect: vis,
                    action: drag_action,
                });
            }
            if let Some(vis) = check_rect.intersect(zone_rect) {
                state.hit_regions.push(HitRegion {
                    rect: vis,
                    action: check_action,
                });
            }
            if let Some(vis) = rm_rect.intersect(zone_rect) {
                state.hit_regions.push(HitRegion {
                    rect: vis,
                    action: rm_action,
                });
            }

            let drag_t = state.hover_t(drag_action);
            let check_t = state.hover_t(check_action);
            let rm_t = state.hover_t(rm_action);
            let hovered = drag_t > 0.5;
            renderer.draw_interactive_card(state, tile, 12.0, is_selected, drag_action, tokens)?;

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
            let sub = if hovered && is_selected && selected_count > 1 {
                format!("Drag {} out", selected_count)
            } else if hovered {
                "Drag out".to_string()
            } else {
                format_size(*size_bytes, *is_dir)
            };
            renderer.draw_text(
                &sub,
                &renderer.font_small,
                RectF::new(tile.x + 8.0, tile.y + 65.0, tile.w - 16.0, 14.0),
                if is_selected {
                    tokens.accent_text
                } else {
                    lerp_color(tokens.text_muted, tokens.accent_text, drag_t)
                },
                TextAlign::Center,
            )?;

            // Top-right selection checkmark circle
            if is_selected {
                renderer.draw_accent_glass_disc(
                    check_rect,
                    9.0,
                    tokens.accent,
                    tokens.accent,
                    tokens.card_rim_top,
                    tokens.card_rim_bottom,
                    tokens.accent,
                    1.0,
                    check_t,
                    tokens.oled_t,
                )?;
            } else {
                let check_bg = lerp_color(tokens.surface_sunken, tokens.nav_pill_hover, check_t);
                let check_rim =
                    lerp_color(tokens.surface_sunken_rim, tokens.text_secondary, check_t);
                renderer.draw_rounded_card(check_rect, 9.0, check_bg, Some(check_rim))?;
            }
            if is_selected {
                icons::draw_check(
                    renderer,
                    check_rect.x + check_rect.w * 0.5,
                    check_rect.y + check_rect.h * 0.5,
                    0.72,
                    tokens.accent_text_on,
                )?;
            }

            // Top-left hover remove button (kept separate from the top-right checkmark)
            let rm_show = drag_t.max(rm_t).max(check_t);
            if rm_show > 0.01 {
                if rm_t > 0.01 {
                    let mut bg = rgba(242, 95, 92, 0.22);
                    bg.a *= rm_t;
                    renderer.draw_rounded_card(rm_rect, 6.0, bg, None)?;
                }
                let mut x_col = lerp_color(tokens.text_muted, tokens.danger, rm_t);
                x_col.a *= rm_show;
                icons::draw_close_x(
                    renderer,
                    rm_rect.x + rm_rect.w * 0.5,
                    rm_rect.y + rm_rect.h * 0.5,
                    3.2,
                    x_col,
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
        Ok(())
    })
}
