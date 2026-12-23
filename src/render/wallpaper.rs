use crate::render::{icons, lerp_color, to_d2d_rect, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::theme::ThemeTokens;
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_DASH, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_1_0,
    D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES,
};

const WP_BITMAP_TAG: u64 = 0x2000_0000_0000_0000;

/// Smoothly maps `value` from `[edge0, edge1]` into `[0, 1]`.
fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if (edge1 - edge0).abs() < f32::EPSILON {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Visual geometry of a card at `abs_rel` slots from center along a convex cylinder.
#[derive(Clone, Copy)]
struct CardProfile {
    width: f32,
    height_inner: f32,
    height_outer: f32,
}

fn card_profile(abs_rel: f32, base_w: f32, base_h: f32) -> CardProfile {
    let angle_step = 0.54_f32; // ~30.9° per slot
    let theta = (abs_rel * angle_step).min(1.42);
    let cos_t = theta.cos().max(0.0);
    let sin_t = theta.sin();

    let depth_scale = 0.68 + 0.32 * cos_t;
    let width = base_w * cos_t * (0.78 + 0.22 * depth_scale);

    // Symmetric vertical taper around the level horizon: inner edge closer, outer edge bending back.
    let height_inner = (base_h * depth_scale * (1.0 + 0.03 * sin_t)).min(base_h);
    let height_outer = (base_h * depth_scale * (1.0 - 0.20 * sin_t)).max(base_h * 0.42);

    CardProfile {
        width: width.max(24.0),
        height_inner,
        height_outer,
    }
}

/// Positive gap between adjacent cards around midpoint `mid_abs_rel`.
fn card_gap(mid_abs_rel: f32) -> f32 {
    let theta = (mid_abs_rel * 0.54_f32).min(1.42);
    let cos_t = theta.cos().max(0.0);
    9.0 + 4.0 * cos_t
}

/// Integrates `(card_width + gap)` from `0` to `abs_rel` so adjacent cards
/// are mathematically guaranteed never to overlap at any resting or mid-flight frame.
fn card_center_offset_x(abs_rel: f32, base_w: f32, base_h: f32) -> f32 {
    if abs_rel <= 0.0001 {
        return 0.0;
    }
    let steps = 24_usize;
    let ds = abs_rel / steps as f32;
    let mut sum = 0.0_f32;
    for i in 0..steps {
        let s = (i as f32 + 0.5) * ds;
        let p = card_profile(s, base_w, base_h);
        sum += (p.width + card_gap(s)) * ds;
    }
    sum
}

/// Renders the full-page Add Wallpaper drag-and-drop overlay.
fn draw_add_mode(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let bar_h = 32.0;
    let cancel_w = 64.0;
    let cancel_rect = RectF::new(content.x + content.w - cancel_w, content.y, cancel_w, bar_h);

    renderer.draw_text(
        "Add Wallpapers",
        &renderer.font_label,
        RectF::new(content.x + 2.0, content.y, content.w - cancel_w - 12.0, bar_h),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;

    let cancel_hover = state.hover_t(HitAction::ToggleWallpaperAddMode);
    state.hit_regions.push(HitRegion {
        rect: cancel_rect,
        action: HitAction::ToggleWallpaperAddMode,
    });
    renderer.draw_interactive_card(
        state,
        cancel_rect,
        9.0,
        false,
        HitAction::ToggleWallpaperAddMode,
        tokens,
    )?;
    renderer.draw_text(
        "Cancel",
        &renderer.font_small,
        cancel_rect,
        lerp_color(tokens.text_secondary, tokens.text_primary, cancel_hover),
        TextAlign::Center,
    )?;

    let drop_y = content.y + bar_h + 10.0;
    let drop_rect = RectF::new(
        content.x,
        drop_y,
        content.w,
        (content.y + content.h - drop_y).max(120.0),
    );
    state.wp_carousel_rect = Some(drop_rect);

    let drag_hi = if state.wp_add_drag_hover { 1.0 } else { 0.0 };
    // Deep black dropzone canvas
    renderer.draw_rounded_card(
        drop_rect,
        14.0,
        D2D1_COLOR_F {
            r: 0.02 + 0.02 * drag_hi,
            g: 0.02 + 0.02 * drag_hi,
            b: 0.025 + 0.03 * drag_hi,
            a: 0.94,
        },
        None,
    )?;

    // Dotted/dashed border
    let border_col = if state.wp_add_drag_hover {
        tokens.accent
    } else {
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.30,
        }
    };
    let dashes = [3.5_f32, 4.5_f32];
    let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 2.0,
        dashStyle: D2D1_DASH_STYLE_DASH,
        dashOffset: 0.0,
    };
    unsafe {
        if let (Ok(style), Ok(brush)) = (
            renderer
                .d2d_factory
                .CreateStrokeStyle(&stroke_props, Some(&dashes)),
            renderer.solid_brush(border_col),
        ) {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(RectF::new(
                    drop_rect.x + 1.5,
                    drop_rect.y + 1.5,
                    drop_rect.w - 3.0,
                    drop_rect.h - 3.0,
                )),
                radiusX: 13.0,
                radiusY: 13.0,
            };
            renderer.rt.DrawRoundedRectangle(
                &rr,
                &brush,
                if state.wp_add_drag_hover { 1.8 } else { 1.25 },
                &style,
            );
        }
    }

    // Minimalist upload/plus icon centered above copy
    let cx = drop_rect.x + drop_rect.w * 0.5;
    let icon_y = drop_rect.y + drop_rect.h * 0.28;
    let icon_r = 16.0;
    let icon_col = if state.wp_add_drag_hover {
        tokens.accent_text
    } else {
        tokens.text_secondary
    };
    renderer.draw_rounded_card(
        RectF::new(cx - icon_r, icon_y - icon_r, icon_r * 2.0, icon_r * 2.0),
        icon_r,
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: if state.wp_add_drag_hover { 0.14 } else { 0.07 },
        },
        None,
    )?;
    unsafe {
        if let Ok(pen) = renderer.solid_brush(icon_col) {
            let arm = 6.5_f32;
            renderer.rt.DrawLine(
                windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx - arm, y: icon_y },
                windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx + arm, y: icon_y },
                &pen,
                1.8,
                None,
            );
            renderer.rt.DrawLine(
                windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx, y: icon_y - arm },
                windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F { x: cx, y: icon_y + arm },
                &pen,
                1.8,
                None,
            );
        }
    }

    let heading = if state.wp_add_drag_hover {
        "Drop wallpapers to add"
    } else {
        "Drag wallpapers here or select from device"
    };
    renderer.draw_text(
        heading,
        &renderer.font_label,
        RectF::new(drop_rect.x + 24.0, icon_y + 22.0, drop_rect.w - 48.0, 22.0),
        tokens.text_primary,
        TextAlign::Center,
    )?;

    renderer.draw_text(
        "Supports JPG, PNG, BMP, WEBP",
        &renderer.font_small,
        RectF::new(drop_rect.x + 24.0, icon_y + 44.0, drop_rect.w - 48.0, 16.0),
        tokens.text_muted,
        TextAlign::Center,
    )?;

    // "Select from device" button
    let btn_w = 148.0;
    let btn_h = 30.0;
    let btn_rect = RectF::new(cx - btn_w * 0.5, icon_y + 68.0, btn_w, btn_h);
    let pick_action = HitAction::PickWallpaperFiles;
    let pick_hover = state.hover_t(pick_action);
    state.hit_regions.push(HitRegion {
        rect: btn_rect,
        action: pick_action,
    });
    renderer.draw_rounded_card(
        btn_rect,
        9.0,
        lerp_color(tokens.accent, tokens.text_primary, pick_hover * 0.16),
        None,
    )?;
    renderer.draw_text(
        "Select from device",
        &renderer.font_small,
        btn_rect,
        tokens.accent_text_on,
        TextAlign::Center,
    )?;

    Ok(())
}

/// Draws a clockwise shiny gradient border tracing the rounded trapezoid starting at top center.
fn draw_clockwise_gradient_border(
    renderer: &GlassRenderer,
    x_left: f32,
    x_right: f32,
    center_y: f32,
    left_h: f32,
    right_h: f32,
    radius: f32,
    progress: f32,
) -> Result<()> {
    let t_raw = progress.clamp(0.0, 1.0);
    if t_raw <= 0.005 {
        return Ok(());
    }
    // Smooth ease-out-cubic so the trace accelerates cleanly from top center and settles gently.
    let inv = 1.0 - t_raw;
    let t = 1.0 - inv * inv * inv;

    let w = (x_right - x_left).max(1.0);
    let r = radius.min(w * 0.4).min(left_h.min(right_h) * 0.4).max(0.0);
    let lt = center_y - left_h * 0.5;
    let lb = center_y + left_h * 0.5;
    let rt_y = center_y - right_h * 0.5;
    let rb_y = center_y + right_h * 0.5;
    let st = (rt_y - lt) / w;
    let sb = (rb_y - lb) / w;
    let k = 0.552_284_8_f32;

    let pt = |x: f32, y: f32| D2D_POINT_2F { x, y };
    let sample_cubic = |out: &mut Vec<D2D_POINT_2F>,
                        p0: D2D_POINT_2F,
                        c: D2D_POINT_2F,
                        p3: D2D_POINT_2F| {
        let p1 = pt(p0.x + (c.x - p0.x) * k, p0.y + (c.y - p0.y) * k);
        let p2 = pt(p3.x + (c.x - p3.x) * k, p3.y + (c.y - p3.y) * k);
        let segs = 6usize;
        for i in 1..=segs {
            let u = i as f32 / segs as f32;
            let om = 1.0 - u;
            let x = om * om * om * p0.x
                + 3.0 * om * om * u * p1.x
                + 3.0 * om * u * u * p2.x
                + u * u * u * p3.x;
            let y = om * om * om * p0.y
                + 3.0 * om * om * u * p1.y
                + 3.0 * om * u * u * p2.y
                + u * u * u * p3.y;
            out.push(pt(x, y));
        }
    };

    // Build clockwise perimeter starting and ending at top-center.
    let top_mid = pt((x_left + x_right) * 0.5, (lt + rt_y) * 0.5);
    let tr_s = pt(x_right - r, rt_y - st * r);
    let tr_c = pt(x_right, rt_y);
    let tr_e = pt(x_right, rt_y + r);
    let br_s = pt(x_right, rb_y - r);
    let br_c = pt(x_right, rb_y);
    let br_e = pt(x_right - r, rb_y - sb * r);
    let bl_s = pt(x_left + r, lb + sb * r);
    let bl_c = pt(x_left, lb);
    let bl_e = pt(x_left, lb - r);
    let tl_s = pt(x_left, lt + r);
    let tl_c = pt(x_left, lt);
    let tl_e = pt(x_left + r, lt + st * r);

    let mut pts = Vec::with_capacity(40);
    pts.push(top_mid);
    pts.push(tr_s);
    sample_cubic(&mut pts, tr_s, tr_c, tr_e);
    pts.push(br_s);
    sample_cubic(&mut pts, br_s, br_c, br_e);
    pts.push(bl_s);
    sample_cubic(&mut pts, bl_s, bl_c, bl_e);
    pts.push(tl_s);
    sample_cubic(&mut pts, tl_s, tl_c, tl_e);
    pts.push(top_mid);

    let mut total_len = 0.0_f32;
    for pair in pts.windows(2) {
        let dx = pair[1].x - pair[0].x;
        let dy = pair[1].y - pair[0].y;
        total_len += (dx * dx + dy * dy).sqrt();
    }
    let target_len = total_len * t;

    let geom = unsafe { renderer.d2d_factory.CreatePathGeometry()? };
    let sink = unsafe { geom.Open()? };
    unsafe {
        sink.BeginFigure(
            pts[0],
            windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
        );
        let mut acc = 0.0_f32;
        for pair in pts.windows(2) {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            let seg = (dx * dx + dy * dy).sqrt();
            if acc + seg <= target_len {
                sink.AddLine(pair[1]);
                acc += seg;
            } else {
                let frac = if seg > 0.0001 {
                    ((target_len - acc) / seg).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                sink.AddLine(pt(pair[0].x + dx * frac, pair[0].y + dy * frac));
                break;
            }
        }
        sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
        sink.Close()?;
    }

    // Shiny diagonal metallic-coral gradient with a bright specular highlight.
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F { r: 1.0, g: 0.36, b: 0.42, a: 0.96 },
        },
        D2D1_GRADIENT_STOP {
            position: 0.28,
            color: D2D1_COLOR_F { r: 1.0, g: 0.78, b: 0.80, a: 1.0 },
        },
        D2D1_GRADIENT_STOP {
            position: 0.52,
            color: D2D1_COLOR_F { r: 0.94, g: 0.22, b: 0.30, a: 0.98 },
        },
        D2D1_GRADIENT_STOP {
            position: 0.78,
            color: D2D1_COLOR_F { r: 1.0, g: 0.68, b: 0.72, a: 1.0 },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F { r: 1.0, g: 0.36, b: 0.42, a: 0.96 },
        },
    ];
    let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 2.0,
        dashStyle: windows::Win32::Graphics::Direct2D::D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };

    unsafe {
        if let (Ok(col), Ok(style)) = (
            renderer.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_1_0, D2D1_EXTEND_MODE_CLAMP),
            renderer.d2d_factory.CreateStrokeStyle(&stroke_props, None),
        ) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(x_left, center_y - left_h * 0.5),
                endPoint: pt(x_right, center_y + right_h * 0.5),
            };
            if let Ok(brush) = renderer.rt.CreateLinearGradientBrush(&props, None, &col) {
                // Soft outer sheen
                if let Ok(sheen) = renderer.solid_brush(D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.42,
                    b: 0.48,
                    a: 0.24 * t_raw,
                }) {
                    renderer.rt.DrawGeometry(&geom, &sheen, 4.2, &style);
                }
                // Crisp shiny gradient trace
                renderer.rt.DrawGeometry(&geom, &brush, 2.0, &style);
            }
        }
    }
    Ok(())
}

/// Renders Section 8's Wallpaper tab: non-overlapping convex 3D horizontal scroll wheel.
/// Fewer than 5 wallpapers have hard ends; 5 or more loop endlessly.
/// The centered wallpaper is automatically selected so Apply acts on it directly.
pub fn draw_wallpaper_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let add_t = state.wp_add_anim.clamp(0.0, 1.0);
    if add_t >= 0.995 {
        return draw_add_mode(renderer, state, tokens, content);
    }
    if add_t > 0.005 {
        // Cross-fade the carousel underneath while the Add page fades smoothly in/out.
        let car_alpha = 1.0 - smoothstep(0.0, 1.0, add_t);
        let add_alpha = smoothstep(0.0, 1.0, add_t);
        if state.wp_add_mode {
            let saved_hits = std::mem::take(&mut state.hit_regions);
            renderer.fade(content, car_alpha, || {
                draw_wallpaper_carousel_content(renderer, state, tokens, content)
            })?;
            state.hit_regions = saved_hits;
            renderer.fade(content, add_alpha, || {
                draw_add_mode(renderer, state, tokens, content)
            })?;
        } else {
            renderer.fade(content, car_alpha, || {
                draw_wallpaper_carousel_content(renderer, state, tokens, content)
            })?;
            let saved_hits = std::mem::take(&mut state.hit_regions);
            renderer.fade(content, add_alpha, || {
                draw_add_mode(renderer, state, tokens, content)
            })?;
            state.hit_regions = saved_hits;
        }
        return Ok(());
    }
    draw_wallpaper_carousel_content(renderer, state, tokens, content)
}

fn draw_wallpaper_carousel_content(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {

    let len = state.live.wallpapers.len();
    if !state.wp_carousel_init && len > 0 {
        let init_idx = state
            .wp_selected_id
            .and_then(|id| state.live.wallpapers.iter().position(|w| w.id == id))
            .or_else(|| state.live.wallpapers.iter().position(|w| w.is_active))
            .unwrap_or(0) as f32;
        state.wp_scroll_anim = init_idx;
        state.wp_scroll_target = init_idx;
        state.wp_scroll_vel = 0.0;
        state.wp_carousel_init = true;
    }
    state.sync_wallpaper_bounds();

    // Auto-select whichever wallpaper sits in the center of the wheel.
    let centered_idx = state.wp_centered_index();
    let selected_id = centered_idx
        .and_then(|idx| state.live.wallpapers.get(idx).map(|w| w.id));
    state.wp_selected_id = selected_id;

    let items = &state.live.wallpapers;
    let selected = selected_id.and_then(|id| items.iter().find(|w| w.id == id));

    // 1. Top Control Bar
    let bar_h = 32.0;
    if state.wp_delete_mode {
        let count = state.wp_selected_for_delete.len();
        let cancel_w = 62.0;
        let del_w = if count > 0 { 96.0 } else { 72.0 };
        let cancel_rect = RectF::new(content.x + content.w - cancel_w, content.y, cancel_w, bar_h);
        let del_rect = RectF::new(cancel_rect.x - del_w - 6.0, content.y, del_w, bar_h);
        let info_w = (del_rect.x - content.x - 10.0).max(120.0);

        let info_text = if count == 0 {
            "Select wallpapers to remove".to_string()
        } else {
            format!("{} selected", count)
        };
        renderer.draw_text(
            &info_text,
            &renderer.font_label,
            RectF::new(content.x + 2.0, content.y, info_w, bar_h),
            tokens.text_primary,
            TextAlign::LeftCenter,
        )?;

        let del_label = if count > 0 {
            format!("Remove ({})", count)
        } else {
            "Remove".to_string()
        };
        if count > 0 {
            let hover_t = state.hover_t(HitAction::DeleteSelectedWallpapers);
            state.hit_regions.push(HitRegion {
                rect: del_rect,
                action: HitAction::DeleteSelectedWallpapers,
            });
            let danger = D2D1_COLOR_F {
                r: 0.88,
                g: 0.28,
                b: 0.30,
                a: 1.0,
            };
            renderer.draw_rounded_card(
                del_rect,
                9.0,
                lerp_color(danger, tokens.text_primary, hover_t * 0.14),
                None,
            )?;
            renderer.draw_text(
                &del_label,
                &renderer.font_small,
                del_rect,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                TextAlign::Center,
            )?;
        } else {
            renderer.draw_glass_card(
                del_rect,
                9.0,
                tokens.card_top,
                tokens.card_bottom,
                tokens.card_rim_top,
                tokens.card_rim_bottom,
            )?;
            renderer.draw_text(
                &del_label,
                &renderer.font_small,
                del_rect,
                tokens.text_muted,
                TextAlign::Center,
            )?;
        }

        let cancel_hover = state.hover_t(HitAction::ToggleWallpaperDeleteMode);
        state.hit_regions.push(HitRegion {
            rect: cancel_rect,
            action: HitAction::ToggleWallpaperDeleteMode,
        });
        renderer.draw_interactive_card(
            state,
            cancel_rect,
            9.0,
            false,
            HitAction::ToggleWallpaperDeleteMode,
            tokens,
        )?;
        renderer.draw_text(
            "Cancel",
            &renderer.font_small,
            cancel_rect,
            lerp_color(tokens.text_secondary, tokens.text_primary, cancel_hover),
            TextAlign::Center,
        )?;
    } else {
        let scan_w = 48.0;
        let folder_w = 54.0;
        let select_w = 54.0;
        let add_w = 46.0;
        let apply_w = 64.0;
        let nav_btn_w = 24.0;

        let scan_rect = RectF::new(content.x + content.w - scan_w, content.y, scan_w, bar_h);
        let folder_rect = RectF::new(scan_rect.x - folder_w - 5.0, content.y, folder_w, bar_h);
        let select_rect = RectF::new(folder_rect.x - select_w - 5.0, content.y, select_w, bar_h);
        let add_rect = RectF::new(select_rect.x - add_w - 5.0, content.y, add_w, bar_h);
        let apply_rect = RectF::new(add_rect.x - apply_w - 5.0, content.y, apply_w, bar_h);
        let next_rect = RectF::new(apply_rect.x - nav_btn_w - 6.0, content.y, nav_btn_w, bar_h);
        let prev_rect = RectF::new(next_rect.x - nav_btn_w - 4.0, content.y, nav_btn_w, bar_h);

        let info_w = (prev_rect.x - content.x - 10.0).max(100.0);
        let info_text = match selected {
            Some(wp) => {
                let res = if wp.orig_w > 0 && wp.orig_h > 0 {
                    format!(" · {}×{}", wp.orig_w, wp.orig_h)
                } else {
                    String::new()
                };
                let prefix = if wp.is_active { "Active" } else { "Selected" };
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
        let endless = state.wallpaper_is_endless();
        let can_prev = endless || (len > 1 && state.wp_scroll_target > 0.01);
        let can_next =
            endless || (len > 1 && state.wp_scroll_target < (len.saturating_sub(1) as f32) - 0.01);
        for (rect, is_right, step, enabled) in [
            (prev_rect, false, -1, can_prev),
            (next_rect, true, 1, can_next),
        ] {
            let action = HitAction::ScrollWallpapers(step);
            if enabled {
                let hover_t = state.hover_t(action);
                state.hit_regions.push(HitRegion { rect, action });
                renderer.draw_interactive_card(state, rect, 9.0, false, action, tokens)?;
                icons::draw_chevron_h(
                    renderer,
                    rect.x + rect.w * 0.5,
                    rect.y + rect.h * 0.5,
                    is_right,
                    4.0,
                    lerp_color(tokens.text_secondary, tokens.text_primary, hover_t),
                )?;
            } else {
                renderer.draw_glass_card(
                    rect,
                    9.0,
                    tokens.card_top,
                    tokens.card_bottom,
                    tokens.card_rim_top,
                    tokens.card_rim_bottom,
                )?;
                let mut muted = tokens.text_muted;
                muted.a *= 0.45;
                icons::draw_chevron_h(
                    renderer,
                    rect.x + rect.w * 0.5,
                    rect.y + rect.h * 0.5,
                    is_right,
                    4.0,
                    muted,
                )?;
            }
        }

        // Apply Button
        let can_apply = selected.map(|w| !w.is_active).unwrap_or(false);
        let apply_hover = if can_apply {
            state.hover_t(HitAction::ApplyWallpaper)
        } else {
            0.0
        };
        if can_apply {
            state.hit_regions.push(HitRegion {
                rect: apply_rect,
                action: HitAction::ApplyWallpaper,
            });
            renderer.draw_rounded_card(
                apply_rect,
                9.0,
                lerp_color(tokens.accent, tokens.text_primary, apply_hover * 0.16),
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

        // Add, Select, Folder & Scan Buttons
        for (rect, action, label) in [
            (add_rect, HitAction::ToggleWallpaperAddMode, "Add"),
            (select_rect, HitAction::ToggleWallpaperDeleteMode, "Select"),
            (folder_rect, HitAction::PickWallpaperFolder, "Folder"),
            (scan_rect, HitAction::RefreshWallpapers, "Scan"),
        ] {
            let hover_t = state.hover_t(action);
            state.hit_regions.push(HitRegion { rect, action });
            renderer.draw_interactive_card(state, rect, 9.0, false, action, tokens)?;
            renderer.draw_text(
                label,
                &renderer.font_small,
                rect,
                lerp_color(tokens.text_secondary, tokens.text_primary, hover_t),
                TextAlign::Center,
            )?;
        }
    }

    // 2. Non-overlapping Convex 3D Curved Carousel
    let car_y = content.y + bar_h + 10.0;
    let car_rect = RectF::new(
        content.x,
        car_y,
        content.w,
        (content.y + content.h - car_y).max(120.0),
    );
    state.wp_carousel_rect = Some(car_rect);

    if items.is_empty() {
        renderer.draw_glass_card(
            car_rect,
            12.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;
        renderer.draw_text(
            "No wallpapers found — click Add or Folder to choose wallpapers",
            &renderer.font_body,
            car_rect,
            tokens.text_muted,
            TextAlign::Center,
        )?;
        return Ok(());
    }

    let endless = state.wallpaper_is_endless();
    let scroll = state.wp_scroll_anim;
    let base_w = 188.0_f32;
    let base_h = (car_rect.h - 22.0).clamp(132.0, 148.0);
    let unbent_thumb_w = base_w - 12.0;
    let unbent_thumb_h = base_h - 32.0;
    let thumb_aspect = unbent_thumb_w / unbent_thumb_h.max(1.0);

    let center_x = car_rect.x + car_rect.w * 0.5;
    let center_y = car_rect.y + (car_rect.h - 12.0) * 0.5;
    let max_visible_rel = 2.65_f32;

    struct CardDraw {
        idx: usize,
        id: u64,
        name: String,
        is_active: bool,
        ow: u32,
        oh: u32,
        rel: f32,
        cx: f32,
        w: f32,
        left_h: f32,
        right_h: f32,
        opacity: f32,
        focus_t: f32,
    }

    let mut visible: Vec<CardDraw> = Vec::with_capacity(len.min(7));
    for (idx, w) in items.iter().enumerate() {
        let rel = if endless {
            let n = len as f32;
            let raw = (idx as f32 - scroll).rem_euclid(n);
            if raw >= n * 0.5 {
                raw - n
            } else {
                raw
            }
        } else {
            idx as f32 - scroll
        };

        if rel.abs() > max_visible_rel {
            continue;
        }

        let abs_rel = rel.abs();
        let prof = card_profile(abs_rel, base_w, base_h);
        let sign = if rel < 0.0 { -1.0 } else { 1.0 };
        let cx = center_x + sign * card_center_offset_x(abs_rel, base_w, base_h);

        let (left_h, right_h) = if rel < 0.0 {
            (prof.height_outer, prof.height_inner)
        } else {
            (prof.height_inner, prof.height_outer)
        };

        let opacity = smoothstep(2.65, 1.55, abs_rel);
        if opacity <= 0.02 {
            continue;
        }
        let focus_t = (1.0 - (abs_rel / 1.05)).clamp(0.0, 1.0);

        visible.push(CardDraw {
            idx,
            id: w.id,
            name: w.name.clone(),
            is_active: w.is_active,
            ow: w.orig_w,
            oh: w.orig_h,
            rel,
            cx,
            w: prof.width,
            left_h,
            right_h,
            opacity,
            focus_t,
        });
    }

    visible.sort_by(|a, b| {
        b.rel
            .abs()
            .partial_cmp(&a.rel.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let (fade_scroll, fade_max) = if endless {
        (24.0_f32, 48.0_f32)
    } else {
        let max_s = (len.saturating_sub(1) as f32) * 180.0;
        (scroll * 180.0, max_s)
    };

    let delete_mode = state.wp_delete_mode;

    renderer.scroll_fade_h(car_rect, fade_scroll, fade_max, || {
        // Dynamic glow strictly behind the centered resting card:
        // fades out fast while scrolling, blooms in slowly once stopped.
        let glow_t = if delete_mode {
            0.0
        } else {
            state.wp_glow_t.clamp(0.0, 1.0)
        };
        if glow_t > 0.01 {
            if let Some(hero) = visible.iter().rev().next() {
                let hx_left = hero.cx - hero.w * 0.5;
                let hx_right = hero.cx + hero.w * 0.5;
                let bloom = 0.86 + 0.14 * glow_t;
                let glow_rx = hero.w * 0.82 * bloom;
                let glow_ry = hero.left_h.max(hero.right_h) * 0.68 * bloom;

                let mut glow_inner = tokens.accent;
                glow_inner.a = 0.22 * glow_t;
                let glow_outer = D2D1_COLOR_F {
                    r: glow_inner.r,
                    g: glow_inner.g,
                    b: glow_inner.b,
                    a: 0.0,
                };

                let mask_geom = (|| -> Result<windows::Win32::Graphics::Direct2D::ID2D1Geometry> {
                    let outer_geom: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
                        windows::core::Interface::cast(&unsafe {
                            renderer.d2d_factory.CreateRectangleGeometry(
                                &to_d2d_rect(car_rect),
                            )?
                        })?;
                    let hole_geom: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
                        windows::core::Interface::cast(&renderer.build_rounded_quad_geometry(
                            hx_left + 1.0,
                            hx_right - 1.0,
                            center_y,
                            (hero.left_h - 2.0).max(4.0),
                            (hero.right_h - 2.0).max(4.0),
                            10.0,
                        )?)?;
                    let group = unsafe {
                        renderer.d2d_factory.CreateGeometryGroup(
                            windows::Win32::Graphics::Direct2D::Common::D2D1_FILL_MODE_ALTERNATE,
                            &[Some(outer_geom), Some(hole_geom)],
                        )?
                    };
                    Ok(windows::core::Interface::cast(&group)?)
                })();

                if let Ok(mask) = mask_geom {
                    let layer_params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                        contentBounds: to_d2d_rect(car_rect),
                        geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
                        maskAntialiasMode:
                            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions:
                            windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                    };
                    unsafe {
                        let layer = renderer.rt.CreateLayer(None)?;
                        renderer.rt.PushLayer(&layer_params, &layer);
                        let res = renderer.draw_radial_glow(
                            hero.cx,
                            center_y,
                            glow_rx,
                            glow_ry,
                            glow_inner,
                            glow_outer,
                        );
                        renderer.rt.PopLayer();
                        std::mem::ManuallyDrop::into_inner(layer_params.geometricMask);
                        std::mem::ManuallyDrop::into_inner(layer_params.opacityBrush);
                        res?;
                    }
                }
            }
        }

        for card_d in &visible {
            let action = HitAction::SelectWallpaper(card_d.id);
            let is_selected = selected_id == Some(card_d.id);
            let is_del_sel = delete_mode && state.wp_selected_for_delete.contains(&card_d.id);
            let del_border_t = state
                .wp_del_border_anim
                .get(&card_d.id)
                .copied()
                .unwrap_or(0.0);
            let hover_t = state.hover_t(action);

            let x_left = card_d.cx - card_d.w * 0.5;
            let x_right = card_d.cx + card_d.w * 0.5;
            let max_h = card_d.left_h.max(card_d.right_h);

            let hit_rect = RectF::new(x_left, center_y - max_h * 0.5, card_d.w, max_h);
            if let Some(vis) = hit_rect.intersect(car_rect) {
                state.hit_regions.push(HitRegion { rect: vis, action });
            }

            let card_bounds = RectF::new(
                x_left - 2.0,
                center_y - max_h * 0.5 - 2.0,
                card_d.w + 4.0,
                max_h + 6.0,
            );

            renderer.fade(card_bounds, card_d.opacity, || {
                let geom = renderer.build_rounded_quad_geometry(
                    x_left,
                    x_right,
                    center_y,
                    card_d.left_h,
                    card_d.right_h,
                    11.0,
                )?;

                // Proper frosted glass fill across every card
                let fill_top = lerp_color(
                    tokens.card_top,
                    tokens.nav_pill_hover,
                    hover_t * 0.40 + if is_selected && !delete_mode { 0.12 } else { 0.0 },
                );
                let fill_bot = lerp_color(
                    tokens.card_bottom,
                    tokens.nav_pill_hover,
                    hover_t * 0.28 + if is_selected && !delete_mode { 0.08 } else { 0.0 },
                );
                let fill_brush = renderer.vertical_gradient_brush(
                    center_y - max_h * 0.5,
                    center_y + max_h * 0.5,
                    fill_top,
                    fill_bot,
                )?;
                unsafe {
                    renderer.rt.FillGeometry(&geom, &fill_brush, None);
                }

                // Specular glass rim across every card
                let rim_lift = hover_t * 0.22 + if is_selected && !delete_mode { 0.18 } else { 0.0 };
                let rim_top = lerp_color(tokens.card_rim_top, tokens.text_primary, rim_lift);
                let rim_bot = lerp_color(tokens.card_rim_bottom, tokens.card_rim_top, rim_lift * 0.4);
                let rim_w = if is_selected && !delete_mode { 1.15 } else { 0.95 };
                let rim_brush = renderer.vertical_gradient_brush(
                    center_y - max_h * 0.5,
                    center_y + max_h * 0.5,
                    rim_top,
                    rim_bot,
                )?;
                unsafe {
                    renderer.rt.DrawGeometry(&geom, &rim_brush, rim_w, None);
                }

                // Animated clockwise shiny gradient border trace (starts & ends at top center).
                if del_border_t > 0.005 {
                    draw_clockwise_gradient_border(
                        renderer,
                        x_left,
                        x_right,
                        center_y,
                        card_d.left_h,
                        card_d.right_h,
                        11.0,
                        del_border_t,
                    )?;
                }

                // Perspective thumbnail inset
                let pad_x = (6.0 * (card_d.w / base_w).max(0.45)).max(3.5);
                let pad_top = 6.0 * (max_h / base_h);
                let t_left = x_left + pad_x;
                let t_right = x_right - pad_x;
                let t_left_h = (card_d.left_h * (unbent_thumb_h / base_h)).max(18.0);
                let t_right_h = (card_d.right_h * (unbent_thumb_h / base_h)).max(18.0);
                let t_max_h = t_left_h.max(t_right_h);
                let thumb_center_y = center_y - max_h * 0.5 + pad_top + t_max_h * 0.5;
                let depth_dim = (1.0 - card_d.focus_t) * 0.28 + if is_del_sel { 0.18 } else { 0.0 };

                let drawn = state.live.wallpapers[card_d.idx]
                    .thumb
                    .as_ref()
                    .and_then(|t| {
                        renderer
                            .draw_decoded_thumb_cover_perspective(
                                WP_BITMAP_TAG | card_d.id,
                                t,
                                t_left,
                                t_right,
                                thumb_center_y,
                                t_left_h,
                                t_right_h,
                                thumb_aspect,
                                7.0,
                                depth_dim,
                            )
                            .ok()
                    })
                    .unwrap_or(false);
                if !drawn {
                    if let Ok(ph_geom) = renderer.build_rounded_quad_geometry(
                        t_left,
                        t_right,
                        thumb_center_y,
                        t_left_h,
                        t_right_h,
                        7.0,
                    ) {
                        if let Ok(pb) = renderer.solid_brush(tokens.nav_pill_hover) {
                            unsafe {
                                renderer.rt.FillGeometry(&ph_geom, &pb, None);
                            }
                        }
                    }
                    if card_d.w > 96.0 {
                        let placeholder = if state.live.wallpapers[card_d.idx].thumb_tried {
                            "Preview unavailable"
                        } else {
                            "Loading..."
                        };
                        renderer.draw_text(
                            placeholder,
                            &renderer.font_small,
                            RectF::new(
                                t_left,
                                thumb_center_y - t_max_h * 0.5,
                                (t_right - t_left).max(1.0),
                                t_max_h,
                            ),
                            tokens.text_muted,
                            TextAlign::Center,
                        )?;
                    }
                }

                // Staggered center-out selection badge in delete-select mode
                let del_anim = state.wp_del_mode_anim;
                if del_anim > 0.01 && card_d.w > 64.0 {
                    // Center card (abs_rel == 0) starts first; side cards follow quickly outward.
                    let delay = (card_d.rel.abs() * 0.22).min(0.55);
                    let local_t = ((del_anim - delay) / 0.42).clamp(0.0, 1.0);
                    let pop_t = smoothstep(0.0, 1.0, local_t);
                    if pop_t > 0.01 {
                        let b_r = 9.0 * (0.45 + 0.55 * pop_t);
                        let bx = t_right - 9.0 - 5.0;
                        let by = thumb_center_y - t_right_h * 0.5 + 9.0 + 5.0;
                        let badge_bg = if is_del_sel {
                            D2D1_COLOR_F {
                                r: 0.90,
                                g: 0.28,
                                b: 0.32,
                                a: 0.96 * pop_t,
                            }
                        } else {
                            D2D1_COLOR_F {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 0.48 * pop_t,
                            }
                        };
                        renderer.draw_rounded_card(
                            RectF::new(bx - b_r, by - b_r, b_r * 2.0, b_r * 2.0),
                            b_r,
                            badge_bg,
                            Some(D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: (if is_del_sel { 0.92 } else { 0.65 }) * pop_t,
                            }),
                        )?;
                        if is_del_sel {
                            let s = pop_t;
                            unsafe {
                                if let Ok(pen) = renderer.solid_brush(D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: pop_t,
                                }) {
                                    renderer.rt.DrawLine(
                                        D2D_POINT_2F {
                                            x: bx - 3.5 * s,
                                            y: by + 0.2 * s,
                                        },
                                        D2D_POINT_2F {
                                            x: bx - 1.0 * s,
                                            y: by + 2.8 * s,
                                        },
                                        &pen,
                                        1.8,
                                        None,
                                    );
                                    renderer.rt.DrawLine(
                                        D2D_POINT_2F {
                                            x: bx - 1.0 * s,
                                            y: by + 2.8 * s,
                                        },
                                        D2D_POINT_2F {
                                            x: bx + 3.8 * s,
                                            y: by - 2.6 * s,
                                        },
                                        &pen,
                                        1.8,
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }

                // Single-line metadata (name + optional Active/resolution badge);
                // vertically sheared and foreshortened to follow the card's 3D bottom slope,
                // and masked to the card's rounded-quad geometry so text never protrudes.
                let text_alpha = smoothstep(1.35, 0.55, card_d.rel.abs());
                if text_alpha > 0.04 && card_d.w > 110.0 {
                    let mid_h = (card_d.left_h + card_d.right_h) * 0.5;
                    let scale_x = card_d.w / base_w.max(1.0);
                    let scale_y = mid_h / base_h.max(1.0);
                    let bot_y_left = center_y + card_d.left_h * 0.5;
                    let bot_y_right = center_y + card_d.right_h * 0.5;
                    let bot_slope = (bot_y_right - bot_y_left) / card_d.w.max(1.0);
                    let card_bot_mid = (bot_y_left + bot_y_right) * 0.5;
                    let meta_bottom_offset = 14.0_f32;
                    let meta_mid_y = card_bot_mid - meta_bottom_offset * scale_y;
                    let meta_local_cy = center_y + base_h * 0.5 - meta_bottom_offset;
                    let meta_local_y = meta_local_cy - 9.0;
                    let local_left = card_d.cx - base_w * 0.5;
                    let local_right = card_d.cx + base_w * 0.5;

                    let local_to_card = windows::Foundation::Numerics::Matrix3x2 {
                        M11: scale_x,
                        M12: scale_x * bot_slope,
                        M21: 0.0,
                        M22: scale_y,
                        M31: card_d.cx - card_d.cx * scale_x,
                        M32: meta_mid_y
                            - card_d.cx * scale_x * bot_slope
                            - meta_local_cy * scale_y,
                    };

                    let mask: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
                        windows::core::Interface::cast(&geom)?;
                    let layer = unsafe { renderer.rt.CreateLayer(None)? };
                    let layer_params = windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS {
                        contentBounds: to_d2d_rect(card_bounds),
                        geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
                        maskAntialiasMode:
                            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                        opacity: text_alpha,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions:
                            windows::Win32::Graphics::Direct2D::D2D1_LAYER_OPTIONS_NONE,
                    };

                    let badge_text = if card_d.is_active {
                        "Active".to_string()
                    } else if card_d.ow > 0 && card_d.oh > 0 {
                        format!("{}p", card_d.oh)
                    } else {
                        String::new()
                    };
                    let badge_w = if badge_text.is_empty() { 0.0 } else { 48.0 };

                    let mut prev = windows::Foundation::Numerics::Matrix3x2::default();
                    unsafe {
                        renderer.rt.PushLayer(&layer_params, &layer);
                        renderer.rt.GetTransform(&mut prev);
                        let combined = local_to_card * prev;
                        renderer.rt.SetTransform(&combined);
                    }
                    let draw_res = (|| -> Result<()> {
                        renderer.draw_text(
                            &card_d.name,
                            &renderer.font_small,
                            RectF::new(
                                local_left + 8.0,
                                meta_local_y,
                                (base_w - 16.0 - badge_w).max(20.0),
                                18.0,
                            ),
                            lerp_color(tokens.text_secondary, tokens.text_primary, card_d.focus_t),
                            TextAlign::LeftCenter,
                        )?;

                        if !badge_text.is_empty() {
                            renderer.draw_text(
                                &badge_text,
                                &renderer.font_small,
                                RectF::new(local_right - 52.0, meta_local_y, 44.0, 18.0),
                                if card_d.is_active {
                                    tokens.accent_text
                                } else {
                                    tokens.text_muted
                                },
                                TextAlign::RightCenter,
                            )?;
                        }
                        Ok(())
                    })();
                    unsafe {
                        renderer.rt.SetTransform(&prev);
                        renderer.rt.PopLayer();
                        std::mem::ManuallyDrop::into_inner(layer_params.geometricMask);
                        std::mem::ManuallyDrop::into_inner(layer_params.opacityBrush);
                    }
                    draw_res?;
                }
                Ok(())
            })?;
        }

        // 3. Minimal bottom position indicator
        let ind_y = car_rect.y + car_rect.h - 6.0;
        if endless {
            if len <= 12 {
                let dot_gap = 10.0_f32;
                let total_dots_w = (len.saturating_sub(1) as f32) * dot_gap;
                let start_x = center_x - total_dots_w * 0.5;
                for i in 0..len {
                    let is_center = centered_idx == Some(i);
                    let dot_r = if is_center { 3.0 } else { 2.0 };
                    let color = if is_center {
                        tokens.text_primary
                    } else if state.live.wallpapers[i].is_active {
                        tokens.text_secondary
                    } else {
                        let mut c = tokens.text_muted;
                        c.a *= 0.45;
                        c
                    };
                    let dx = start_x + i as f32 * dot_gap;
                    renderer.draw_rounded_card(
                        RectF::new(dx - dot_r, ind_y - dot_r, dot_r * 2.0, dot_r * 2.0),
                        dot_r,
                        color,
                        None,
                    )?;
                }
            } else if let Some(ci) = centered_idx {
                let label = format!("{} / {}", ci + 1, len);
                renderer.draw_text(
                    &label,
                    &renderer.font_small,
                    RectF::new(center_x - 36.0, ind_y - 7.0, 72.0, 14.0),
                    tokens.text_muted,
                    TextAlign::Center,
                )?;
            }
        } else if len > 1 {
            let max_s = (len - 1) as f32;
            let track_w = (car_rect.w * 0.28).clamp(84.0, 160.0);
            let track_x = center_x - track_w * 0.5;
            let mut track_col = tokens.text_muted;
            track_col.a *= 0.22;
            renderer.draw_rounded_card(
                RectF::new(track_x, ind_y - 1.5, track_w, 3.0),
                1.5,
                track_col,
                None,
            )?;
            let thumb_w = (track_w / len as f32).clamp(24.0, track_w * 0.55);
            let ratio = (scroll / max_s).clamp(0.0, 1.0);
            let thumb_x = track_x + ratio * (track_w - thumb_w);
            renderer.draw_rounded_card(
                RectF::new(thumb_x, ind_y - 1.75, thumb_w, 3.5),
                1.75,
                tokens.text_secondary,
                None,
            )?;
        }

        Ok(())
    })
}
