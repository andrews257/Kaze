use crate::render::{icons, lerp_color, GlassRenderer, TextAlign};
use crate::state::{AppState, HitAction, HitRegion, RectF};
use crate::sys::power::PowerAction;
use crate::theme::{rgba, ThemeTokens};
use windows::core::Result;

/// Renders Section 3's Power tab: Lock, Sleep, Restart, Shut down with inline safety confirmation.
pub fn draw_power_tab(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
) -> Result<()> {
    let gap = 10.0;
    let cols = PowerAction::ALL.len() as f32;
    let card_w = (content.w - gap * (cols - 1.0)) / cols;
    let card_h = 92.0;

    for (idx, action) in PowerAction::ALL.iter().enumerate() {
        let card = RectF::new(
            content.x + idx as f32 * (card_w + gap),
            content.y,
            card_w,
            card_h,
        );
        let hit_action = HitAction::RequestPower(*action);
        let selected = state.pending_power == Some(*action);
        let h_t = state.hover_t(hit_action);
        let p_t = state.press_t(hit_action);
        let inset = p_t * 1.2;
        let draw_card = RectF::new(
            card.x + inset,
            card.y + inset,
            card.w - inset * 2.0,
            card.h - inset * 2.0,
        );

        state.hit_regions.push(HitRegion {
            rect: card,
            action: hit_action,
        });

        let (ft, fb, rt, rb) = if selected {
            if action.is_destructive() {
                (
                    rgba(242, 95, 92, 0.22),
                    rgba(242, 95, 92, 0.09),
                    tokens.danger,
                    tokens.card_rim_bottom,
                )
            } else {
                (
                    tokens.accent_soft_top,
                    tokens.accent_soft_bottom,
                    tokens.accent_stroke,
                    tokens.card_rim_bottom,
                )
            }
        } else {
            (
                lerp_color(tokens.card_top, tokens.card_hover_top, h_t),
                lerp_color(tokens.card_bottom, tokens.card_hover_bottom, h_t),
                lerp_color(tokens.card_rim_top, tokens.accent_stroke, h_t * 0.3),
                tokens.card_rim_bottom,
            )
        };
        renderer.draw_glass_card(draw_card, 13.0, ft, fb, rt, rb)?;

        let sel_t = state.toggle_t(hit_action, selected);
        let badge = RectF::new(card.x + (card.w - 36.0) * 0.5, card.y + 13.0, 36.0, 36.0);
        let base_badge = if *action == PowerAction::Shutdown {
            rgba(242, 95, 92, 0.16)
        } else {
            tokens.nav_pill_hover
        };
        let sel_badge = if action.is_destructive() {
            tokens.danger
        } else {
            tokens.accent
        };
        renderer.draw_rounded_card(
            badge,
            11.0,
            lerp_color(base_badge, sel_badge, sel_t),
            None,
        )?;

        let base_icon = if *action == PowerAction::Shutdown {
            tokens.danger
        } else {
            tokens.text_primary
        };
        let icon_color = lerp_color(base_icon, tokens.accent_text_on, sel_t);
        let icx = badge.x + badge.w * 0.5;
        let icy = badge.y + badge.h * 0.5;
        match action {
            PowerAction::Lock => icons::draw_lock(renderer, icx, icy, icon_color)?,
            PowerAction::Sleep => icons::draw_moon(renderer, icx, icy, icon_color)?,
            PowerAction::Restart => icons::draw_restart(renderer, icx, icy, icon_color)?,
            PowerAction::Shutdown => icons::draw_power_symbol(renderer, icx, icy, icon_color)?,
        }

        renderer.draw_text(
            action.label(),
            &renderer.font_label,
            RectF::new(card.x + 8.0, card.y + 54.0, card.w - 16.0, 18.0),
            tokens.text_primary,
            TextAlign::Center,
        )?;
        let sel_sub = if action.is_destructive() {
            tokens.danger
        } else {
            tokens.accent
        };
        renderer.draw_text(
            action.subtitle(),
            &renderer.font_small,
            RectF::new(card.x + 8.0, card.y + 71.0, card.w - 16.0, 14.0),
            lerp_color(tokens.text_muted, sel_sub, sel_t),
            TextAlign::Center,
        )?;
    }

    // Bottom Safety Confirmation / Status Strip
    let bar_y = content.y + card_h + 12.0;
    let bar_h = (content.y + content.h - bar_y).max(40.0);
    let bar = RectF::new(content.x, bar_y, content.w, bar_h);

    if let Some(pending) = state.pending_power {
        let confirm_t = state.spring_power_confirm.value.clamp(0.0, 1.0);
        let ease = confirm_t * confirm_t * (3.0 - 2.0 * confirm_t);
        let anim_bar = bar.offset(0.0, (1.0 - ease) * 8.0);
        let bt = tokens.with_alpha(ease.max(0.05));
        let destructive = pending.is_destructive();
        renderer.draw_glass_card(
            anim_bar,
            12.0,
            if destructive {
                rgba(242, 95, 92, 0.16 * ease)
            } else {
                bt.accent_soft_top
            },
            if destructive {
                rgba(242, 95, 92, 0.06 * ease)
            } else {
                bt.accent_soft_bottom
            },
            if destructive {
                bt.danger
            } else {
                bt.accent_stroke
            },
            bt.card_rim_bottom,
        )?;

        let confirm_w = 112.0;
        let cancel_w = 78.0;
        let btn_h = 30.0;
        let btn_y = anim_bar.y + (anim_bar.h - btn_h) * 0.5;
        let confirm_rect = RectF::new(anim_bar.x + anim_bar.w - confirm_w - 10.0, btn_y, confirm_w, btn_h);
        let cancel_rect = RectF::new(confirm_rect.x - cancel_w - 8.0, btn_y, cancel_w, btn_h);

        let text_w = (cancel_rect.x - (anim_bar.x + 14.0) - 10.0).max(120.0);
        renderer.draw_text(
            pending.confirm_prompt(),
            &renderer.font_small,
            RectF::new(anim_bar.x + 14.0, anim_bar.y, text_w, anim_bar.h),
            bt.text_primary,
            TextAlign::LeftCenter,
        )?;

        state.hit_regions.push(HitRegion {
            rect: cancel_rect,
            action: HitAction::CancelPower,
        });
        renderer.draw_interactive_card(state, cancel_rect, 9.0, false, HitAction::CancelPower, &bt)?;
        renderer.draw_text(
            "Cancel",
            &renderer.font_small,
            cancel_rect,
            bt.text_secondary,
            TextAlign::Center,
        )?;

        state.hit_regions.push(HitRegion {
            rect: confirm_rect,
            action: HitAction::ConfirmPower,
        });
        let confirm_hover = state.hover_t(HitAction::ConfirmPower);
        let confirm_fill = if destructive {
            lerp_color(bt.danger, rgba(255, 112, 108, 0.98 * ease), confirm_hover)
        } else {
            lerp_color(bt.accent, bt.text_primary, confirm_hover)
        };
        renderer.draw_rounded_card(confirm_rect, 9.0, confirm_fill, None)?;
        renderer.draw_text(
            pending.confirm_button(),
            &renderer.font_small,
            confirm_rect,
            bt.accent_text_on,
            TextAlign::Center,
        )?;
    } else {
        renderer.draw_glass_card(
            bar,
            12.0,
            tokens.card_top,
            tokens.card_bottom,
            tokens.card_rim_top,
            tokens.card_rim_bottom,
        )?;

        let status = if state.live.power.summary.is_empty() {
            "Power ready"
        } else {
            state.live.power.summary.as_str()
        };
        renderer.draw_text(
            status,
            &renderer.font_small,
            RectF::new(bar.x + 14.0, bar.y, bar.w * 0.55, bar.h),
            if state.live.power.on_battery {
                tokens.accent
            } else {
                tokens.text_secondary
            },
            TextAlign::LeftCenter,
        )?;
        renderer.draw_text(
            "Safety confirmation enabled",
            &renderer.font_small,
            RectF::new(bar.x + bar.w * 0.55, bar.y, bar.w * 0.45 - 14.0, bar.h),
            tokens.text_muted,
            TextAlign::RightCenter,
        )?;
    }

    Ok(())
}
