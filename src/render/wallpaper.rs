use crate::render::{icons, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::theme::ThemeTokens;
use windows::core::Result;

const WP_BITMAP_TAG: u64 = 0x2000_0000_0000_0000;

/// Renders Section 8's Wallpaper tab: horizontal thumbnail carousel to preview & switch wallpapers.
pub fn draw_wallpaper_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let items = &state.live.wallpapers;
    let selected_id = state
        .wp_selected_id
        .filter(|id| items.iter().any(|w| w.id == *id))
        .or_else(|| items.iter().find(|w| w.is_active).map(|w| w.id))
        .or_else(|| items.first().map(|w| w.id));
    let selected = selected_id.and_then(|id| items.iter().find(|w| w.id == id));

    // 1. Top Control Bar
    let bar_h = 32.0;
    let scan_w = 60.0;
    let folder_w = 68.0;
    let apply_w = 78.0;
    let nav_btn_w = 26.0;

    let scan_rect = RectF::new(content.x + content.w - scan_w, content.y, scan_w, bar_h);
    let folder_rect = RectF::new(scan_rect.x - folder_w - 6.0, content.y, folder_w, bar_h);
    let apply_rect = RectF::new(folder_rect.x - apply_w - 6.0, content.y, apply_w, bar_h);
    let next_rect = RectF::new(apply_rect.x - nav_btn_w - 8.0, content.y, nav_btn_w, bar_h);
    let prev_rect = RectF::new(next_rect.x - nav_btn_w - 4.0, content.y, nav_btn_w, bar_h);

    let info_w = (prev_rect.x - content.x - 10.0).max(120.0);
    let info_text = match selected {
        Some(wp) => {
            let res = if wp.orig_w > 0 && wp.orig_h > 0 {
                format!(" · {}×{}", wp.orig_w, wp.orig_h)
            } else {
                String::new()
            };
            let prefix = if wp.is_active { "Active" } else { "Preview" };
            format!("{}: {}{}", prefix, wp.name, res)
        }
        None => "Wallpapers".to_string(),
    };
    renderer.draw_text(
        &info_text,
        &renderer.font_label,
        RectF::new(content.x + 2.0, content.y, info_w, bar_h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    // Carousel < > Buttons
    for (rect, is_right, step) in [(prev_rect, false, -1), (next_rect, true, 1)] {
        let action = HitAction::ScrollWallpapers(step);
        let hovered = state.hover_action == Some(action);
        state.hit_regions.push(HitRegion { rect, action });
        renderer.draw_glass_card(
            rect,
            9.0,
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
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        icons::draw_chevron_h(
            renderer,
            rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5,
            is_right,
            4.0,
            if hovered {
                tokens.text_primary
            } else {
                tokens.text_secondary
            },
        )?;
    }

    // Apply Button
    let can_apply = selected.map(|w| !w.is_active).unwrap_or(false);
    let apply_hover = can_apply && state.hover_action == Some(HitAction::ApplyWallpaper);
    if can_apply {
        state.hit_regions.push(HitRegion {
            rect: apply_rect,
            action: HitAction::ApplyWallpaper,
        });
        renderer.draw_rounded_card(
            apply_rect,
            9.0,
            if apply_hover {
                tokens.text_primary
            } else {
                tokens.accent
            },
            None,
        )?;
        renderer.draw_text(
            "Apply",
            &renderer.font_small,
            apply_rect,
            tokens.accent_text_on,
            TextAlign::Center,
        )?;
    } else {
        renderer.draw_glass_card(
            apply_rect,
            9.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            if selected.is_some() { "Active" } else { "Apply" },
            &renderer.font_small,
            apply_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
    }

    // Folder & Scan Buttons
    for (rect, action, label) in [
        (folder_rect, HitAction::PickWallpaperFolder, "Folder"),
        (scan_rect, HitAction::RefreshWallpapers, "Scan"),
    ] {
        let hovered = state.hover_action == Some(action);
        state.hit_regions.push(HitRegion { rect, action });
        renderer.draw_glass_card(
            rect,
            9.0,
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
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            label,
            &renderer.font_small,
            rect,
            if hovered {
                tokens.text_primary
            } else {
                tokens.text_secondary
            },
            TextAlign::Center,
        )?;
    }

    // 2. Horizontal Thumbnail Carousel
    let car_y = content.y + bar_h + 12.0;
    let car_rect = RectF::new(
        content.x,
        car_y,
        content.w,
        (content.y + content.h - car_y).max(120.0),
    );

    if items.is_empty() {
        state.wp_max_scroll = 0.0;
        state.wp_scroll_target = 0.0;
        state.wp_scroll_anim = 0.0;
        renderer.draw_glass_card(
            car_rect,
            12.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            "No wallpapers found — click Folder to choose a directory",
            &renderer.font_body,
            car_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    let card_w = 196.0;
    let card_h = (car_rect.h - 12.0).clamp(124.0, 152.0);
    let gap = 10.0;
    let total_w = items.len() as f32 * card_w + (items.len().saturating_sub(1) as f32) * gap;
    let max_scroll = (total_w - car_rect.w).max(0.0);

    state.wp_max_scroll = max_scroll;
    state.wp_scroll_target = state.wp_scroll_target.clamp(0.0, max_scroll);
    state.wp_scroll_anim = state.wp_scroll_anim.clamp(0.0, max_scroll);
    let scroll = state.wp_scroll_anim;

    renderer.push_clip(car_rect);

    let snapshot: Vec<(u64, String, bool, u32, u32)> = items
        .iter()
        .map(|w| (w.id, w.name.clone(), w.is_active, w.orig_w, w.orig_h))
        .collect();

    for (idx, (id, name, is_active, ow, oh)) in snapshot.iter().enumerate() {
        let cx = car_rect.x + idx as f32 * (card_w + gap) - scroll;
        if cx + card_w < car_rect.x - 2.0 || cx > car_rect.x + car_rect.w + 2.0 {
            continue;
        }
        let card = RectF::new(cx, car_rect.y, card_w, card_h);
        let action = HitAction::SelectWallpaper(*id);
        let is_selected = selected_id == Some(*id);
        let hovered = state.hover_action == Some(action);

        if let Some(vis) = card.intersect(car_rect) {
            state.hit_regions.push(HitRegion { rect: vis, action });
        }

        let (ft, fb, rt, rb) = if *is_active || is_selected {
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
        renderer.draw_glass_card(card, 12.0, ft, fb, rt, rb)?;

        let thumb_rect = RectF::new(card.x + 6.0, card.y + 6.0, card.w - 12.0, card_h - 46.0);
        let drawn = state.live.wallpapers[idx]
            .thumb
            .as_ref()
            .and_then(|t| renderer.draw_decoded_thumb(WP_BITMAP_TAG | *id, t, thumb_rect, 8.0).ok())
            .unwrap_or(false);
        if !drawn {
            renderer.draw_rounded_card(thumb_rect, 8.0, tokens.nav_pill_hover, None)?;
            renderer.draw_text(
                "Loading...",
                &renderer.font_small,
                thumb_rect,
                tokens.text_muted,
                TextAlign::Center,
            )?;
        }

        let meta_y = thumb_rect.y + thumb_rect.h + 4.0;
        renderer.draw_text(
            name,
            &renderer.font_small,
            RectF::new(card.x + 8.0, meta_y, card.w - 64.0, 16.0),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let badge_text = if *is_active {
            "Active".to_string()
        } else if is_selected {
            "Selected".to_string()
        } else if *ow > 0 && *oh > 0 {
            format!("{}p", oh)
        } else {
            String::new()
        };
        if !badge_text.is_empty() {
            renderer.draw_text(
                &badge_text,
                &renderer.font_small,
                RectF::new(card.x + card.w - 58.0, meta_y, 50.0, 16.0),
                if *is_active || is_selected {
                    tokens.accent
                } else {
                    tokens.text_muted
                },
                TextAlign::RightCenter,
            )?;
        }

        let hint = if *is_active {
            "Current wallpaper"
        } else if is_selected {
            "Click again or Apply"
        } else {
            "Click to preview"
        };
        renderer.draw_text(
            hint,
            &renderer.font_small,
            RectF::new(card.x + 8.0, meta_y + 16.0, card.w - 16.0, 14.0),
            tokens.text_muted,
            TextAlign::LeftCenter,
        )?;
    }

    if max_scroll > 0.5 {
        let track_y = car_rect.y + car_rect.h - 4.0;
        let thumb_w = ((car_rect.w / total_w) * car_rect.w).clamp(32.0, car_rect.w * 0.8);
        let ratio = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_x = car_rect.x + ratio * (car_rect.w - thumb_w);
        renderer.draw_rounded_card(
            RectF::new(thumb_x, track_y, thumb_w, 3.5),
            1.75,
            tokens.text_muted,
            None,
        )?;
    }

    renderer.pop_clip();
    Ok(())
}
