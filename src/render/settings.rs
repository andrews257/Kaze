use crate::config::{AdjustmentHotkeys, AppearanceMode, LyricsBackdrop, Posture, ToggleHotkey, VisibilityMode, ACCENT_PRESETS};
use crate::render::{draw_gear_icon, icons, lerp_color, GlassRenderer, SelectionIndicator, TextAlign};
use crate::state::{
    ActiveDrag, AppState, FeedbackKind, HitAction, HitRegion, RectF, SettingsChoice, SettingsSection,
    FEEDBACK_LIMIT,
};
use crate::sys::updater::UpdateStatus;
use crate::sys::feedback::{self, FeedbackStatus};
use crate::theme::{rgb_with_alpha, rgba, ThemeTokens};
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;

const RAIL_WIDTH: f32 = 136.0;
const GAP: f32 = 14.0;
const INSET: f32 = 14.0;
const RADIUS: f32 = 12.0;

fn selection_rect(
    first: RectF,
    (dx, dy): (f32, f32),
    count: usize,
    (start, end): (f32, f32),
) -> RectF {
    let limit = count as f32;
    let start = start.clamp(0.0, limit);
    let stretch = (end.clamp(start, limit) - start - 1.0).max(0.0);
    RectF::new(
        first.x + dx * start,
        first.y + dy * start,
        first.w + dx * stretch,
        first.h + dy * stretch,
    )
}

pub fn draw_settings_view(
    renderer: &GlassRenderer,
    state: &mut AppState,
    tokens: &ThemeTokens,
    content: RectF,
    section: SettingsSection,
) -> Result<()> {
    let view = SettingsView { renderer, tokens };
    let rail = RectF::new(content.x, content.y, RAIL_WIDTH, content.h);
    view.navigation(state, rail, section)?;

    let x = rail.x + rail.w + GAP;
    let w = content.w - rail.w - GAP;
    renderer.draw_text(
        section.label(),
        &renderer.font_big,
        RectF::new(x, content.y, w - 104.0, 29.0),
        tokens.text_primary,
        TextAlign::LeftCenter,
    )?;
    if section == SettingsSection::Feedback {
        let sponsor_btn = RectF::new(x + w - 92.0, content.y + 0.5, 92.0, 28.0);
        view.button(state, sponsor_btn, HitAction::OpenSponsor, "Sponsor", false)?;
    }
    let page = RectF::new(x, content.y + 48.0, w, content.h - 48.0);
    match section {
        SettingsSection::Appearance => view.appearance(state, page),
        SettingsSection::Behavior => view.behavior(state, page),
        SettingsSection::Integrations => view.integrations(state, page),
        SettingsSection::Privacy => view.privacy(state, page),
        SettingsSection::Updates => view.updates(state, page),
        SettingsSection::Feedback => view.feedback(state, page),
    }
}

struct SettingsView<'a> {
    renderer: &'a GlassRenderer,
    tokens: &'a ThemeTokens,
}

impl SettingsView<'_> {
    fn navigation(
        &self,
        state: &mut AppState,
        rail: RectF,
        selected: SettingsSection,
    ) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        r.draw_sunken_field(rail, RADIUS, t)?;
        self.label(
            "Settings",
            RectF::new(rail.x + INSET, rail.y + 9.0, rail.w - 2.0 * INSET, 28.0),
        )?;
        let first = RectF::new(rail.x + 6.0, rail.y + 44.0, rail.w - 12.0, 36.0);
        let row_step = 40.0;
        let rows = SettingsSection::ALL
            .map(|section| first.offset(0.0, section as usize as f32 * row_step));
        for (section, row) in SettingsSection::ALL.into_iter().zip(rows) {
            let action = HitAction::SelectSettingsSection(section);
            state.hit_regions.push(HitRegion { rect: row, action });
            let hover = state.hover_t(action).max(state.press_t(action));
            if section != selected && hover > 0.01 {
                let mut fill = t.nav_pill_hover;
                fill.a *= hover;
                r.draw_rounded_card(row, 8.0, fill, None)?;
            }
        }

        let span = state.settings_section_span();
        let pill = selection_rect(first, (0.0, row_step), rows.len(), span);
        r.draw_selection_pill_with_indicator(pill, t, SelectionIndicator::Right)?;

        let center = (span.0 + span.1 - 1.0) * 0.5;
        for (index, (section, row)) in SettingsSection::ALL.into_iter().zip(rows).enumerate() {
            let proximity = (1.0 - (center - index as f32).abs()).clamp(0.0, 1.0);
            let color = lerp_color(t.text_secondary, t.text_primary, proximity);
            let cx = row.x + 17.0;
            let cy = row.y + row.h * 0.5;
            match section {
                SettingsSection::Appearance => draw_gear_icon(r, cx, cy, 6.0, color)?,
                SettingsSection::Behavior => icons::draw_eye(r, cx, cy, color, false)?,
                SettingsSection::Integrations => icons::draw_link(r, cx, cy, color)?,
                SettingsSection::Privacy => icons::draw_lock(r, cx, cy, color)?,
                SettingsSection::Updates => icons::draw_restart(r, cx, cy, color)?,
                SettingsSection::Feedback => icons::draw_lyrics(r, cx, cy, color)?,
            }
            r.draw_text(
                section.label(),
                &r.font_label,
                RectF::new(row.x + 32.0, row.y, row.w - 49.0, row.h),
                color,
                TextAlign::LeftCenter,
            )?;
            if section == SettingsSection::Updates
                && matches!(state.update_status, UpdateStatus::Available(_))
            {
                self.disc(row.x + row.w - 11.0, cy, 3.5, t.text_primary, None)?;
            } else if section == SettingsSection::Feedback
                && state.feedback_store.has_unread_reply()
            {
                self.disc(row.x + row.w - 11.0, cy, 3.5, t.danger, None)?;
            }
        }
        Ok(())
    }

    fn appearance(&self, state: &mut AppState, page: RectF) -> Result<()> {
        let group_w = (page.w - GAP) * 0.5;
        let theme_x = page.x + group_w + GAP;
        self.label("Posture", RectF::new(page.x, page.y, group_w, 20.0))?;
        self.label("Theme", RectF::new(theme_x, page.y, group_w, 20.0))?;

        let choice_w = (group_w - 10.0) * 0.5;
        let y = page.y + 25.0;
        let first = RectF::new(page.x + 3.0, y + 3.0, choice_w, 83.0);
        let stride = (choice_w + 4.0, 0.0);
        let postures = [Posture::Notch, Posture::FloatingPill];
        let slots = self.selection_group(
            state,
            SettingsChoice::Posture,
            first,
            stride,
            postures.map(HitAction::SetPosture),
        )?;
        for (index, (posture, slot)) in postures.into_iter().zip(slots).enumerate() {
            let color = self.selection_text(state, SettingsChoice::Posture, index);
            self.appearance_label(slot, posture.label(), color)?;
            let screen = RectF::new(slot.x + (slot.w - 62.0) * 0.5, slot.y + 11.0, 62.0, 42.0);
            let r = self.renderer;
            let t = self.tokens;
            r.draw_sunken_field(screen, 6.0, t)?;
            let top = screen.y + if posture == Posture::Notch { 0.0 } else { 6.0 };
            let radius = if posture == Posture::Notch { 2.5 } else { 5.0 };
            let body = RectF::new(screen.x + 12.0, top, 38.0, 10.0);
            r.draw_rounded_card(body, radius, t.text_secondary, None)?;
            r.draw_rounded_card(
                RectF::new(body.x + 14.0, body.y + 4.0, 10.0, 2.0),
                1.0,
                t.surface_sunken,
                None,
            )?;
        }

        let modes = [AppearanceMode::LiquidGlass, AppearanceMode::OledBlack];
        let slots = self.selection_group(
            state,
            SettingsChoice::Theme,
            first.offset(theme_x - page.x, 0.0),
            stride,
            modes.map(HitAction::SetAppearanceMode),
        )?;
        for (index, (mode, slot)) in modes.into_iter().zip(slots).enumerate() {
            let color = self.selection_text(state, SettingsChoice::Theme, index);
            self.appearance_label(slot, mode.label(), color)?;
            let sample = RectF::new(slot.x + (slot.w - 62.0) * 0.5, slot.y + 11.0, 62.0, 42.0);
            self.theme_preview(sample, mode, state.frost_anim)?;
        }

        let mut next_y = y + 89.0 + GAP;
        if state.config.appearance_mode == AppearanceMode::LiquidGlass {
            self.frost(state, RectF::new(page.x, next_y, page.w, 60.0))?;
            next_y += 60.0 + GAP;
        }
        self.lyrics_backdrop(state, RectF::new(page.x, next_y, page.w, 58.0))?;
        next_y += 58.0 + GAP;
        self.accent(state, RectF::new(page.x, next_y, page.w, 154.0))
    }

    fn lyrics_backdrop(&self, state: &mut AppState, panel: RectF) -> Result<()> {
        let r = self.renderer;
        self.panel(panel)?;
        let x = panel.x + INSET;
        let desc = match state.config.lyrics_backdrop {
            LyricsBackdrop::Aura => "Soft drifting color pools",
            LyricsBackdrop::Silk => "Continuous fluid silk waves",
        };
        self.label("Lyrics backdrop", RectF::new(x, panel.y + 8.0, 180.0, 22.0))?;
        self.detail(desc, RectF::new(x, panel.y + 30.0, 200.0, 19.0))?;

        let seg_w = 82.0;
        let seg_gap = 4.0;
        let group_w = seg_w * 2.0 + seg_gap + 6.0;
        let group_x = panel.x + panel.w - INSET - group_w;
        let slots = self.selection_group(
            state,
            SettingsChoice::LyricsBackdrop,
            RectF::new(group_x + 3.0, panel.y + 12.0, seg_w, 34.0),
            (seg_w + seg_gap, 0.0),
            LyricsBackdrop::ALL.map(HitAction::SetLyricsBackdrop),
        )?;
        for (index, (style, slot)) in LyricsBackdrop::ALL.into_iter().zip(slots).enumerate() {
            r.draw_text(
                style.label(),
                &r.font_label,
                slot,
                self.selection_text(state, SettingsChoice::LyricsBackdrop, index),
                TextAlign::Center,
            )?;
        }
        Ok(())
    }

    fn appearance_label(&self, slot: RectF, label: &str, color: D2D1_COLOR_F) -> Result<()> {
        self.renderer.draw_text(
            label,
            &self.renderer.font_label,
            RectF::new(slot.x + 4.0, slot.y + 55.0, slot.w - 8.0, 23.0),
            color,
            TextAlign::Center,
        )
    }

    fn theme_preview(&self, rect: RectF, mode: AppearanceMode, frost: f32) -> Result<()> {
        let r = self.renderer;
        let border = rgba(168, 181, 201, 0.55);
        if mode == AppearanceMode::LiquidGlass {
            r.draw_glass_card(
                rect,
                6.0,
                rgba(81, 107, 126, 1.0),
                rgba(30, 37, 54, 1.0),
                border,
                rgba(141, 168, 190, 0.42),
            )?;
            let inset = RectF::new(rect.x + 9.0, rect.y + 8.0, rect.w - 18.0, rect.h - 16.0);
            r.draw_glass_card(
                inset,
                4.0,
                rgba(31, 44, 57, 0.35 + frost * 0.55),
                rgba(12, 18, 30, 0.62 + frost * 0.35),
                border,
                rgba(82, 104, 130, 0.55),
            )?;
        } else {
            r.draw_rounded_card(
                rect,
                6.0,
                rgba(0, 0, 0, 1.0),
                Some(rgba(138, 147, 164, 0.38)),
            )?;
        }
        r.draw_rounded_card(
            RectF::new(rect.x + 20.0, rect.y + 15.0, 22.0, 2.0),
            1.0,
            rgba(242, 244, 250, 0.85),
            None,
        )?;
        r.draw_rounded_card(
            RectF::new(rect.x + 20.0, rect.y + 22.0, 15.0, 2.0),
            1.0,
            rgba(186, 199, 221, 0.64),
            None,
        )
    }

    fn frost(&self, state: &mut AppState, panel: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        self.panel(panel)?;
        self.label(
            "Glass Frost",
            RectF::new(panel.x + INSET, panel.y + 9.0, 152.0, 20.0),
        )?;
        self.detail(
            "Backdrop opacity",
            RectF::new(panel.x + INSET, panel.y + 30.0, 152.0, 19.0),
        )?;

        let frost = state.frost_anim.clamp(0.0, 1.0);
        let value = format!("{:.0}%", frost * 100.0);
        let end = panel.x + panel.w - INSET;
        r.draw_text(
            &value,
            &r.font_mono,
            RectF::new(end - 44.0, panel.y, 44.0, panel.h),
            t.text_primary,
            TextAlign::RightCenter,
        )?;
        let track_x = panel.x + 164.0;
        let track = RectF::new(track_x, panel.y + 27.0, end - 60.0 - track_x, 6.0);
        let action = HitAction::FrostSlider;
        state.frost_slider_rect = Some(track);
        state.hit_regions.push(HitRegion {
            rect: RectF::new(track.x - 8.0, track.y - 12.0, track.w + 16.0, 30.0),
            action,
        });
        r.draw_sunken_field(track, 3.0, t)?;
        let fill = track.w * frost;
        if fill > 0.0 {
            r.draw_rounded_card(
                RectF::new(track.x, track.y, fill, track.h),
                3.0,
                t.accent,
                None,
            )?;
        }
        let emphasis = if state.active_drag == Some(ActiveDrag::Frost) {
            1.0
        } else {
            state.hover_t(action)
        };
        self.disc(
            track.x + fill,
            track.y + 3.0,
            6.0 + emphasis * 1.5,
            t.text_primary,
            None,
        )
    }

    fn accent(&self, state: &mut AppState, panel: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        self.panel(panel)?;
        let x = panel.x + INSET;
        let w = panel.w - 2.0 * INSET;
        self.label("Accent color", RectF::new(x, panel.y + 8.0, 112.0, 23.0))?;
        let (mut source, mut color) = if state.config.accent_from_wallpaper {
            let label = if state.live.active_wallpaper_accent.is_some() {
                "Wallpaper"
            } else {
                "Wallpaper unavailable"
            };
            (label, state.default_accent_rgb())
        } else {
            let name = ACCENT_PRESETS
                .iter()
                .find(|(_, color)| *color == state.config.accent)
                .map_or("Custom", |(name, _)| *name);
            (name, state.config.accent)
        };
        for (index, &(name, preset)) in ACCENT_PRESETS.iter().enumerate() {
            let hit = RectF::new(x + index as f32 * 35.0, panel.y + 34.0, 32.0, 34.0);
            let action = HitAction::SelectAccent(preset);
            let selected = !state.config.accent_from_wallpaper && state.config.accent == preset;
            let hovered = state.hover_t(action);
            state.hit_regions.push(HitRegion { rect: hit, action });
            if hovered > 0.5 {
                (source, color) = (name, preset);
            }
            let ring_t = if selected { 1.0 } else { hovered };
            let ring = if ring_t > 0.01 {
                let mut rc = t.text_primary;
                rc.a *= ring_t;
                Some(rc)
            } else {
                None
            };
            self.disc(
                hit.x + 16.0,
                hit.y + 17.0,
                10.0 + hovered * 0.8,
                rgb_with_alpha(preset, 1.0),
                ring,
            )?;
        }
        r.draw_text(
            &format!("{}  ·  {}", source, color.to_hex()),
            &r.font_small,
            RectF::new(x + 115.0, panel.y + 8.0, w - 115.0, 23.0),
            t.text_secondary,
            TextAlign::RightCenter,
        )?;

        let wallpaper = RectF::new(x + w - 128.0, panel.y + 34.0, 128.0, 34.0);
        let wallpaper_on = state.config.accent_from_wallpaper;
        self.control(
            state,
            wallpaper,
            HitAction::UseWallpaperAccent,
            wallpaper_on,
        )?;
        let dot = state
            .live
            .active_wallpaper_accent
            .unwrap_or(state.config.accent);
        self.disc(
            wallpaper.x + 16.0,
            wallpaper.y + 17.0,
            4.5,
            rgb_with_alpha(dot, 1.0),
            Some(t.card_rim_top),
        )?;
        self.label(
            "Wallpaper",
            RectF::new(wallpaper.x + 29.0, wallpaper.y, 75.0, wallpaper.h),
        )?;
        if wallpaper_on {
            icons::draw_check(
                r,
                wallpaper.x + wallpaper.w - 13.0,
                wallpaper.y + 17.0,
                0.85,
                t.text_primary,
            )?;
        }

        let editing = state.hex_input_active;
        let hex = if editing {
            format!("#{}|", state.hex_buffer)
        } else {
            state.default_accent_rgb().to_hex()
        };
        let field = RectF::new(x + w - 138.0, panel.y + 77.0, 138.0, 32.0);
        self.field(
            state,
            field,
            HitAction::OpenCustomHexPrompt,
            editing,
            editing && state.hex_error,
        )?;
        r.draw_text(&hex, &r.font_mono, field, t.text_primary, TextAlign::Center)?;
        self.label("Custom hex", RectF::new(x, field.y, 114.0, field.h))?;
        if editing {
            let (hint, color) = if state.hex_error {
                ("Enter six hexadecimal digits.", t.danger)
            } else {
                ("Enter to apply  ·  Esc to cancel", t.text_secondary)
            };
            r.draw_text(
                hint,
                &r.font_small,
                RectF::new(x, panel.y + 118.0, w, 20.0),
                color,
                TextAlign::LeftCenter,
            )
        } else {
            let hint = if state.live.media.active && state.media_avg_accent.is_some() {
                "Album art is supplying the current accent. This choice applies when media closes."
            } else {
                "Album art takes priority while a media session is active."
            };
            self.detail(hint, RectF::new(x, panel.y + 118.0, w, 20.0))
        }
    }

    fn integrations(&self, state: &mut AppState, page: RectF) -> Result<()> {
        use crate::sys::integrations;

        let r = self.renderer;
        let t = self.tokens;
        let x = page.x + INSET;
        let w = page.w - 2.0 * INSET;

        // 0. Master toggle for coding agent features (keeps normal users' Today & CPU quiet)
        let enable_h = 54.0;
        let enable_card = RectF::new(page.x, page.y, page.w, enable_h);
        self.panel(enable_card)?;
        self.toggle(
            state,
            RectF::new(x, page.y + 4.0, w, 46.0),
            HitAction::ToggleLiveAgentsEnabled,
            "Live coding agents",
            Some("Show agent status on Today and check local sessions."),
            state.config.live_agents_enabled,
        )?;

        // 1. Agent selector grid (2 rows x 4 columns) with live Fluid Kaze-Blobs
        let grid_y = page.y + enable_h + GAP;
        let grid_h = 148.0;
        let grid_card = RectF::new(page.x, grid_y, page.w, grid_h);
        self.panel(grid_card)?;
        self.label("Choose an agent", RectF::new(x, grid_y + 8.0, w, 20.0))?;

        let cols = 4;
        let chip_gap = 8.0;
        let chip_w = (w - chip_gap * (cols - 1) as f32) / cols as f32;
        let chip_h = 50.0;
        let start_y = grid_y + 34.0;
        let selected = state.selected_integration_agent;

        for (i, &agent) in integrations::INTEGRATIONS_AGENTS.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let chip = RectF::new(
                x + col * (chip_w + chip_gap),
                start_y + row * (chip_h + chip_gap),
                chip_w,
                chip_h,
            );
            let action = HitAction::SelectIntegrationAgent(agent);
            let is_sel = agent == selected;
            let hovered = state.hover_t(action);
            let pressed = state.press_t(action);
            let chip_scale = 1.0 - pressed * 0.048 + if !is_sel { hovered * 0.018 } else { 0.0 };
            let bg = if is_sel {
                lerp_color(t.accent_soft_top, t.card_hover_top, hovered * 0.16)
            } else {
                lerp_color(t.surface_sunken, t.card_hover_top, hovered)
            };
            let rim = if is_sel {
                t.accent_stroke
            } else {
                lerp_color(t.surface_sunken_rim, t.card_rim_top, hovered)
            };
            let cx = chip.x + chip.w * 0.5;
            let cy = chip.y + chip.h * 0.5;
            r.with_transform(cx, cy, chip_scale, 0.0, 0.0, || -> Result<()> {
                r.draw_rounded_card(chip, 10.0, bg, Some(rim))?;

                let connected = state.is_integration_connected(agent);
                let bx = chip.x + chip.w * 0.5;
                let by = chip.y + 20.0;
                let blob_scale = 1.0 + hovered * 0.14 + if is_sel { 0.08 } else { 0.0 };
                r.with_transform(bx, by, blob_scale, 0.0, -hovered * 1.2, || -> Result<()> {
                    icons::draw_agent_blob(
                        r,
                        bx,
                        by,
                        7.8,
                        agent,
                        if connected {
                            crate::state::LiveItemState::Done
                        } else {
                            crate::state::LiveItemState::Info
                        },
                        if is_sel { state.live_anim_phase * 0.65 } else { 0.0 },
                        t.accent,
                    )
                })?;
                r.draw_text(
                    agent.label(),
                    &r.font_micro,
                    RectF::new(chip.x + 4.0, chip.y + 32.0, chip.w - 8.0, 14.0),
                    if is_sel {
                        t.text_primary
                    } else {
                        lerp_color(t.text_secondary, t.text_primary, hovered * 0.7)
                    },
                    TextAlign::Center,
                )?;
                let stale_exe = connected && integrations::has_stale_hook_exe(agent);
                let persisted_verified = state
                    .live
                    .agents
                    .verified_sources
                    .contains(&crate::sys::agents::source_key(agent).to_string());
                let verified = connected
                    && !stale_exe
                    && (state.last_agent_hook.contains_key(&agent) || persisted_verified);
                if verified {
                    self.disc(chip.x + chip.w - 9.0, chip.y + 9.0, 3.0, rgba(68, 219, 138, 0.96), None)?;
                }
                Ok(())
            })?;
            state.hit_regions.push(HitRegion { rect: chip, action });
        }

        // 2. Selected agent setup card (spring fade + lift on switch)
        let detail_y = grid_y + grid_h + GAP;
        let detail_h = (page.y + page.h - detail_y).max(190.0);
        let detail_card = RectF::new(page.x, detail_y, page.w, detail_h);
        self.panel(detail_card)?;

        let detail_t = state.integration_detail_spring.value.clamp(0.0, 1.0);
        let blob_t = state.integration_blob_spring.value;
        let detail_dy = (1.0 - detail_t) * 8.0;
        let blob_pop = (0.80 + 0.20 * blob_t).clamp(0.75, 1.12);

        let connected = state.is_integration_connected(selected);
        let mode = integrations::integration_mode(selected);
        let accent = selected.mascot_color(t.accent);

        r.fade(detail_card, detail_t, || -> Result<()> {
            r.with_transform(
                detail_card.x + detail_card.w * 0.5,
                detail_card.y + detail_card.h * 0.5,
                0.985 + 0.015 * detail_t,
                0.0,
                detail_dy,
                || -> Result<()> {
                    // Mascot + glow + title + status badge
                    let mx = x + 22.0;
                    let my = detail_y + 36.0;
                    let mut glow_in = accent;
                    glow_in.a = 0.24;
                    let mut glow_out = glow_in;
                    glow_out.a = 0.0;
                    r.draw_radial_glow(mx, my, 34.0 * blob_pop, 26.0 * blob_pop, glow_in, glow_out)?;
                    r.with_transform(mx, my, blob_pop, 0.0, 0.0, || -> Result<()> {
                        icons::draw_agent_blob(
                            r,
                            mx,
                            my,
                            13.0,
                            selected,
                            if connected {
                                crate::state::LiveItemState::Done
                            } else {
                                crate::state::LiveItemState::Working
                            },
                            state.live_anim_phase,
                            t.accent,
                        )
                    })?;

                    r.draw_text(
                        selected.label(),
                        &r.font_title,
                        RectF::new(x + 50.0, detail_y + 14.0, w - 160.0, 22.0),
                        t.text_primary,
                        TextAlign::LeftCenter,
                    )?;
                    let stale_exe = connected && integrations::has_stale_hook_exe(selected);
                    let persisted_verified = state.live.agents.verified_sources.contains(
                        &crate::sys::agents::source_key(selected).to_string(),
                    );
                    let verified = connected && !stale_exe && (state.last_agent_hook.contains_key(&selected) || persisted_verified);
                    let badge_text = if stale_exe {
                        "Repair"
                    } else if verified {
                        "Verified"
                    } else if connected {
                        "Finish setup"
                    } else if mode == integrations::IntegrationMode::AutoHook {
                        "1-click setup"
                    } else if selected == crate::state::LiveSource::Terminal {
                        "PowerShell"
                    } else {
                        "Copy prompt"
                    };
                    let badge_col = if stale_exe {
                        rgba(245, 92, 92, 0.96)
                    } else if verified {
                        rgba(68, 219, 138, 0.96)
                    } else if connected {
                        rgba(255, 184, 56, 0.96)
                    } else {
                        t.text_muted
                    };
                    let badge_rect = RectF::new(x + w - 96.0, detail_y + 16.0, 96.0, 20.0);
                    r.draw_rounded_card(badge_rect, 10.0, t.surface_sunken, Some(t.surface_sunken_rim))?;
                    if verified {
                        let pulse = 0.55 + 0.45 * (state.live_anim_phase * 1.4).sin();
                        self.disc(badge_rect.x + 12.0, badge_rect.y + 10.0, 2.7, rgba(68, 219, 138, pulse), None)?;
                        r.draw_text(badge_text, &r.font_micro, RectF::new(badge_rect.x + 8.0, badge_rect.y, badge_rect.w - 8.0, badge_rect.h), badge_col, TextAlign::Center)?;
                    } else {
                        r.draw_text(badge_text, &r.font_micro, badge_rect, badge_col, TextAlign::Center)?;
                    }

                    let status_help = if verified {
                        if let Some(inst) = state.last_agent_hook.get(&selected) {
                            format!("Receiving live hook events (last {}s ago).", inst.elapsed().as_secs())
                        } else {
                            "Verified from previous live hook events.".to_string()
                        }
                    } else {
                        integrations::next_step_hint(selected, connected, verified, stale_exe).to_string()
                    };
                    r.draw_text(
                        &status_help,
                        &r.font_small,
                        RectF::new(x + 50.0, detail_y + 36.0, w - 54.0, 22.0),
                        t.text_secondary,
                        TextAlign::LeftCenter,
                    )?;

                    // Capability pills showing exactly what this integration provides
                    let mut px = x + 50.0;
                    let py = detail_y + 60.0;
                    for cap in integrations::agent_capabilities(selected) {
                        let pw = (cap.len() as f32 * 5.7 + 16.0).max(46.0);
                        if px + pw > x + w {
                            break;
                        }
                        let pr = RectF::new(px, py, pw, 18.0);
                        r.draw_rounded_card(pr, 9.0, t.surface_sunken, Some(t.surface_sunken_rim))?;
                        r.draw_text(cap, &r.font_micro, pr, t.text_muted, TextAlign::Center)?;
                        px += pw + 6.0;
                    }

                    // Action buttons row (with tactile hover + press spring squish)
                    let btn_y = detail_y + 88.0;
                    let btn_h = 32.0;
                    let mut bx = x;

                    if mode == integrations::IntegrationMode::AutoHook {
                        let (label, action, is_primary) = if stale_exe {
                            ("Repair", HitAction::ConnectIntegration(selected), true)
                        } else if connected {
                            ("Disconnect", HitAction::DisconnectIntegration(selected), false)
                        } else {
                            ("Connect", HitAction::ConnectIntegration(selected), true)
                        };
                        let btn_w = 104.0;
                        let btn = RectF::new(bx, btn_y, btn_w, btn_h);
                        let hovered = state.hover_t(action);
                        let pressed = state.press_t(action);
                        let (bg, rim, fg) = if is_primary {
                            (
                                lerp_color(t.accent, t.card_hover_top, hovered * 0.22),
                                t.accent_stroke,
                                t.accent_text_on,
                            )
                        } else {
                            (
                                lerp_color(rgba(245, 92, 92, 0.18), rgba(245, 92, 92, 0.45), hovered),
                                rgba(245, 92, 92, 0.48),
                                t.text_primary,
                            )
                        };
                        r.with_transform(btn.x + btn.w * 0.5, btn.y + btn.h * 0.5, 1.0 - pressed * 0.05, 0.0, 0.0, || -> Result<()> {
                            r.draw_rounded_card(btn, 9.0, bg, Some(rim))?;
                            r.draw_text(label, &r.font_small, btn, fg, TextAlign::Center)
                        })?;
                        state.hit_regions.push(HitRegion { rect: btn, action });
                        bx += btn_w + 8.0;
                    }

                    let copy_action = HitAction::CopyIntegrationSnippet(selected);
                    let copy_label = if selected == crate::state::LiveSource::Terminal {
                        "Copy snippet"
                    } else {
                        "Copy setup prompt"
                    };
                    let copy_w = if selected == crate::state::LiveSource::Terminal { 118.0 } else { 132.0 };
                    let copy_btn = RectF::new(bx, btn_y, copy_w, btn_h);
                    let copy_h = state.hover_t(copy_action);
                    let copy_p = state.press_t(copy_action);
                    r.with_transform(copy_btn.x + copy_btn.w * 0.5, copy_btn.y + copy_btn.h * 0.5, 1.0 - copy_p * 0.05, 0.0, 0.0, || -> Result<()> {
                        r.draw_rounded_card(
                            copy_btn,
                            9.0,
                            lerp_color(t.surface_sunken, t.card_hover_top, copy_h),
                            Some(lerp_color(t.surface_sunken_rim, t.card_rim_top, copy_h.max(0.5))),
                        )?;
                        r.draw_text(copy_label, &r.font_small, copy_btn, t.text_primary, TextAlign::Center)
                    })?;
                    state.hit_regions.push(HitRegion {
                        rect: copy_btn,
                        action: copy_action,
                    });
                    bx += copy_w + 8.0;

                    let review_codex =
                        connected && selected == crate::state::LiveSource::Codex && integrations::codex_cli_available();
                    let test_action = if review_codex { HitAction::OpenCodexHookReview } else { HitAction::TestIntegrationPing(selected) };
                    let test_w = if review_codex { 116.0 } else { 96.0 };
                    let test_btn = RectF::new(bx, btn_y, test_w, btn_h);
                    let test_h = state.hover_t(test_action);
                    let test_p = state.press_t(test_action);
                    r.with_transform(test_btn.x + test_btn.w * 0.5, test_btn.y + test_btn.h * 0.5, 1.0 - test_p * 0.05, 0.0, 0.0, || -> Result<()> {
                        r.draw_rounded_card(
                            test_btn,
                            9.0,
                            lerp_color(t.surface_sunken, t.card_hover_top, test_h),
                            Some(lerp_color(t.surface_sunken_rim, t.card_rim_top, test_h.max(0.5))),
                        )?;
                        r.draw_text(if review_codex { "Open Codex CLI" } else { "Preview" }, &r.font_small, test_btn, t.text_primary, TextAlign::Center)
                    })?;
                    state.hit_regions.push(HitRegion {
                        rect: test_btn,
                        action: test_action,
                    });

                    // Accurate step-by-step setup box (raw snippet only for Terminal)
                    let snip_y = btn_y + btn_h + 12.0;
                    let snip_h = (detail_y + detail_h - snip_y - 14.0).max(52.0);
                    let snip_box = RectF::new(x, snip_y, w, snip_h);
                    r.draw_sunken_field(snip_box, 10.0, t)?;
                    let snippet = if selected == crate::state::LiveSource::Terminal {
                        integrations::snippet_for(selected)
                    } else {
                        integrations::agent_setup_steps(selected).to_string()
                    };
                    r.draw_text(
                        &snippet,
                        if review_codex { &r.font_micro } else { &r.font_mono },
                        RectF::new(snip_box.x + 12.0, snip_box.y + 8.0, snip_box.w - 24.0, snip_box.h - 16.0),
                        t.text_secondary,
                        TextAlign::LeftTop,
                    )?;
                    Ok(())
                },
            )
        })?;
        Ok(())
    }

    fn behavior(&self, state: &mut AppState, page: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        let x = page.x + INSET;
        let w = page.w - 2.0 * INSET;
        let vis_h = 212.0;
        let startup_h = 158.0;
        let hk_h = 84.0;
        let adjustments_h = 140.0;
        let mon_rows = 2 + state.monitors.len();
        let mon_row_h = 40.0;
        let mon_stride = 45.0;
        let mon_h = 40.0 + (mon_rows as f32) * mon_stride;
        let total_h = vis_h + GAP + startup_h + GAP + hk_h + GAP + adjustments_h + GAP + mon_h;

        state.behavior_scroll.max = (total_h - page.h).max(0.0);
        state.behavior_scroll.target = state
            .behavior_scroll.target
            .clamp(0.0, state.behavior_scroll.max);
        let scroll = state
            .behavior_scroll.anim
            .clamp(0.0, state.behavior_scroll.max);

        let top_y = page.y - scroll;

        let res = r.scroll_fade_v(page, scroll, state.behavior_scroll.max, || -> Result<()> {
            let visibility = RectF::new(page.x, top_y, page.w, vis_h);
            self.panel(visibility)?;
            self.label("Visibility", RectF::new(x, top_y + 6.0, w, 22.0))?;
            let options = [
                (
                    VisibilityMode::SmartFullscreenHide,
                    "Smart hide",
                    "Hides over fullscreen or maximized apps. Move to the top edge to peek.",
                ),
                (
                    VisibilityMode::AlwaysVisible,
                    "Always visible",
                    "Keeps Kaze visible, even over fullscreen apps.",
                ),
                (
                    VisibilityMode::AutoHideTopHover,
                    "Auto-hide",
                    "Shows Kaze when you move your cursor to the top edge.",
                ),
            ];
            let slots = self.selection_group(
                state,
                SettingsChoice::Visibility,
                RectF::new(x + 3.0, top_y + 34.0, w - 6.0, 44.0),
                (0.0, 49.0),
                options.map(|(mode, _, _)| HitAction::SetVisibility(mode)),
            )?;
            for (index, ((_, label, detail), row)) in options.into_iter().zip(slots).enumerate() {
                r.draw_text(
                    label,
                    &r.font_label,
                    RectF::new(row.x + 12.0, row.y + 2.0, row.w - 24.0, 20.0),
                    self.selection_text(state, SettingsChoice::Visibility, index),
                    TextAlign::LeftCenter,
                )?;
                self.detail(
                    detail,
                    RectF::new(row.x + 12.0, row.y + 21.0, row.w - 24.0, 18.0),
                )?;
            }
            self.label(
                "Fullscreen detector",
                RectF::new(x, top_y + 182.0, 150.0, 24.0),
            )?;
            let detection = if state.fullscreen_active {
                "Fullscreen or maximized app"
            } else {
                "Desktop or windowed app"
            };
            r.draw_text(
                detection,
                &r.font_small,
                RectF::new(x + 155.0, top_y + 182.0, w - 155.0, 24.0),
                t.text_secondary,
                TextAlign::RightCenter,
            )?;

            let startup = RectF::new(page.x, visibility.y + visibility.h + GAP, page.w, startup_h);
            self.panel(startup)?;
            let startup_row = RectF::new(x, startup.y + 6.0, w, 46.0);
            let enabled = state.config.launch_on_startup;
            self.toggle(
                state,
                startup_row,
                HitAction::ToggleLaunchOnStartup,
                "Launch on Windows startup",
                Some("Opens Kaze when you sign in."),
                enabled,
            )?;
            let lyrics_row = RectF::new(x, startup.y + 56.0, w, 46.0);
            let lyrics_on = state.config.lyrics_enabled;
            self.toggle(
                state,
                lyrics_row,
                HitAction::ToggleLyricsEnabled,
                "Lyric lookups",
                Some("Fetches synced lyrics from LRCLIB while media plays."),
                lyrics_on,
            )?;
            let timer_sound_row = RectF::new(x, startup.y + 106.0, w, 46.0);
            let timer_sound_on = state.config.timer_sound_enabled;
            self.toggle(
                state,
                timer_sound_row,
                HitAction::ToggleTimerSound,
                "Timer completion sound",
                Some("Plays a gentle chime when the focus timer ends."),
                timer_sound_on,
            )?;

            let hk_card = RectF::new(page.x, startup.y + startup.h + GAP, page.w, hk_h);
            self.panel(hk_card)?;
            self.label("Toggle shortcut", RectF::new(x, hk_card.y + 8.0, 160.0, 22.0))?;
            if let Some(err) = state.hotkey_error.as_deref() {
                r.draw_text(
                    err,
                    &r.font_small,
                    RectF::new(x + 160.0, hk_card.y + 8.0, w - 160.0, 22.0),
                    t.danger,
                    TextAlign::RightCenter,
                )?;
            } else {
                self.detail(
                    "Expand or collapse Kaze from anywhere",
                    RectF::new(x + 130.0, hk_card.y + 8.0, w - 130.0, 22.0),
                )?;
            }
            let seg_gap = 6.0;
            let seg_w = (w - 6.0 - seg_gap * 3.0) * 0.25;
            let hk_slots = self.selection_group(
                state,
                SettingsChoice::Hotkey,
                RectF::new(x + 3.0, hk_card.y + 38.0, seg_w, 34.0),
                (seg_w + seg_gap, 0.0),
                ToggleHotkey::ALL.map(HitAction::SetToggleHotkey),
            )?;
            for (index, (hk, slot)) in ToggleHotkey::ALL.into_iter().zip(hk_slots).enumerate() {
                r.draw_text(
                    hk.label(),
                    &r.font_small,
                    slot,
                    self.selection_text(state, SettingsChoice::Hotkey, index),
                    TextAlign::Center,
                )?;
            }

            let adjustments = RectF::new(page.x, hk_card.y + hk_card.h + GAP, page.w, adjustments_h);
            self.panel(adjustments)?;
            self.label("Brightness & volume shortcuts", RectF::new(x, adjustments.y + 6.0, w, 22.0))?;
            if let Some(message) = state.adjustment_hotkey_error {
                r.draw_text(message, &r.font_small, RectF::new(x + 186.0, adjustments.y + 6.0, w - 186.0, 22.0),
                    t.danger, TextAlign::RightCenter)?;
            }
            self.detail("↑ / ↓ Volume   ·   ← / → Brightness", RectF::new(x, adjustments.y + 26.0, w, 19.0))?;
            let adjustment_seg_w = (w - 6.0 - seg_gap * 2.0) / 3.0;
            let adjustment_slots = self.selection_group(state, SettingsChoice::AdjustmentHotkey,
                RectF::new(x + 3.0, adjustments.y + 48.0, adjustment_seg_w, 28.0),
                (adjustment_seg_w + seg_gap, 0.0), AdjustmentHotkeys::ALL.map(HitAction::SetAdjustmentHotkeys))?;
            for (index, (hotkey, slot)) in AdjustmentHotkeys::ALL.into_iter().zip(adjustment_slots).enumerate() {
                r.draw_text(hotkey.label(), &r.font_small, slot,
                    self.selection_text(state, SettingsChoice::AdjustmentHotkey, index), TextAlign::Center)?;
            }
            let trackpad_detail = if state.trackpad_registration_error { "Touchpad input is unavailable." }
                else { "Ctrl+Alt + swipe the left (brightness) or right (volume) edge." };
            let enabled = state.config.trackpad_edge_shortcuts;
            self.toggle(state, RectF::new(x, adjustments.y + 86.0, w, 46.0), HitAction::ToggleTrackpadEdgeShortcuts,
                "Trackpad edge shortcuts", Some(trackpad_detail), enabled)?;

            let mon_card = RectF::new(page.x, adjustments.y + adjustments.h + GAP, page.w, mon_h);
            self.panel(mon_card)?;
            self.label(
                "Preferred monitor",
                RectF::new(x, mon_card.y + 8.0, 160.0, 22.0),
            )?;
            let pref_unplugged = state.config.monitor_mode == crate::config::MonitorMode::Pinned
                && state
                    .config
                    .preferred_monitor
                    .as_deref()
                    .is_some_and(|pref| {
                        !state
                            .monitors
                            .iter()
                            .any(|m| m.device_name.eq_ignore_ascii_case(pref))
                    });
            if pref_unplugged {
                r.draw_text(
                    "Saved display unplugged · using Primary",
                    &r.font_small,
                    RectF::new(x + 150.0, mon_card.y + 8.0, w - 150.0, 22.0),
                    t.danger,
                    TextAlign::RightCenter,
                )?;
            } else {
                let count_note = if state.monitors.len() <= 1 {
                    "1 display detected"
                } else {
                    "Choose where Kaze appears"
                };
                self.detail(
                    count_note,
                    RectF::new(x + 150.0, mon_card.y + 8.0, w - 150.0, 22.0),
                )?;
            }

            let mon_first = RectF::new(x + 3.0, mon_card.y + 34.0, w - 6.0, mon_row_h);
            let field_h = (mon_rows as f32) * mon_stride - (mon_stride - mon_row_h) + 6.0;
            let field = RectF::new(
                mon_first.x - 3.0,
                mon_first.y - 3.0,
                mon_first.w + 6.0,
                field_h,
            );
            r.draw_sunken_field(field, 11.0, t)?;

            let selected_idx = state.preferred_monitor_slot().round() as usize;
            let pill_rect = selection_rect(
                mon_first,
                (0.0, mon_stride),
                mon_rows,
                state.monitor_pill.span(),
            );
            let mon_pos = state.monitor_pill.center_slot() - 0.5;
            for i in 0..mon_rows {
                let row = mon_first.offset(0.0, i as f32 * mon_stride);
                let action = HitAction::SetPreferredMonitor(i);
                state.hit_regions.push(HitRegion { rect: row, action });
                let hover = state.hover_t(action).max(state.press_t(action));
                if i != selected_idx && hover > 0.01 {
                    let mut fill = t.nav_pill_hover;
                    fill.a *= hover;
                    r.draw_rounded_card(row, 8.0, fill, None)?;
                }
            }
            r.draw_selection_pill_with_indicator(pill_rect, t, SelectionIndicator::Right)?;

            for i in 0..mon_rows {
                let row = mon_first.offset(0.0, i as f32 * mon_stride);
                let proximity = (1.0 - (mon_pos - i as f32).abs()).clamp(0.0, 1.0);
                let text_col = lerp_color(t.text_secondary, t.text_primary, proximity);
                let (title, detail) = if i == 0 {
                    (
                        "Follow cursor & active monitor".to_string(),
                        "Follows your active app and top-edge hover. Cycle: Ctrl+Alt+M.".to_string(),
                    )
                } else if i == 1 {
                    (
                        "Primary display".to_string(),
                        "Follows your Windows primary monitor.".to_string(),
                    )
                } else {
                    let m = &state.monitors[i - 2];
                    let detail = if m.is_primary {
                        "Pinned to this monitor (currently Primary)."
                    } else {
                        "Pinned to this monitor."
                    };
                    (m.label.clone(), detail.to_string())
                };
                r.draw_text(
                    &title,
                    &r.font_label,
                    RectF::new(row.x + 12.0, row.y + 2.0, row.w - 24.0, 19.0),
                    text_col,
                    TextAlign::LeftCenter,
                )?;
                self.detail(
                    &detail,
                    RectF::new(row.x + 12.0, row.y + 20.0, row.w - 24.0, 17.0),
                )?;
            }
            Ok(())
        });

        // Drop hit regions scrolled completely outside the visible Behavior viewport.
        let page_bottom = page.y + page.h;
        state.hit_regions.retain(|hr| {
            let cy = hr.rect.y + hr.rect.h * 0.5;
            (cy >= page.y && cy <= page_bottom)
                || !matches!(
                    hr.action,
                    HitAction::SetVisibility(_)
                        | HitAction::ToggleLaunchOnStartup
                        | HitAction::ToggleLyricsEnabled
                        | HitAction::ToggleTimerSound
                        | HitAction::SetToggleHotkey(_)
                        | HitAction::SetAdjustmentHotkeys(_)
                        | HitAction::ToggleTrackpadEdgeShortcuts
                        | HitAction::SetPreferredMonitor(_)
                )
        });
        res
    }

    fn privacy(&self, state: &mut AppState, page: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        let x = page.x + INSET;
        let w = page.w - 2.0 * INSET;
        let weather = RectF::new(page.x, page.y, page.w, 216.0);
        self.panel(weather)?;
        let weather_on = state.config.weather_enabled;
        let auto_on = state.config.weather_auto_location;
        self.toggle(
            state,
            RectF::new(x, page.y + 6.0, w, 35.0),
            HitAction::ToggleWeatherEnabled,
            "Weather and location",
            None,
            weather_on,
        )?;
        self.toggle(
            state,
            RectF::new(x, page.y + 44.0, w, 35.0),
            HitAction::ToggleWeatherAutoLocation,
            "Automatic location by IP",
            None,
            auto_on,
        )?;

        self.label("Manual city", RectF::new(x, page.y + 88.0, 105.0, 34.0))?;
        let editing = state.city_input_active;
        let has_city = !state.config.weather_city.trim().is_empty();
        let clear_space = if has_city { 66.0 } else { 0.0 };
        let field = RectF::new(x + 108.0, page.y + 88.0, w - 108.0 - clear_space, 34.0);
        self.field(state, field, HitAction::FocusCityInput, editing, false)?;
        let city = if editing {
            if state.caret_visible() {
                format!("{}|", state.city_buffer)
            } else {
                state.city_buffer.clone()
            }
        } else if has_city {
            state.config.weather_city.clone()
        } else {
            "Search city...".into()
        };
        let text_rect = RectF::new(field.x + 10.0, field.y, field.w - 20.0, field.h);
        let align = if editing && r.measure_text_width(&city, &r.font_label) > text_rect.w {
            TextAlign::RightCenter
        } else {
            TextAlign::LeftCenter
        };
        r.draw_text(
            &city,
            &r.font_label,
            text_rect,
            if editing || has_city {
                t.text_primary
            } else {
                t.text_secondary
            },
            align,
        )?;
        if has_city {
            let clear = RectF::new(x + w - 58.0, field.y, 58.0, field.h);
            self.button(state, clear, HitAction::ClearManualCity, "Clear", false)?;
        }

        let sharing = if editing {
            "Type to search Open-Meteo  ·  ↑/↓ choose  ·  Enter select  ·  Esc cancel"
        } else if !weather_on {
            "Weather is off. Kaze sends no weather or location requests."
        } else if auto_on {
            "ipwho.is receives your IP address. Open-Meteo receives your approximate coordinates."
        } else if has_city && state.config.weather_lat.is_some() && state.config.weather_lon.is_some() {
            "Open-Meteo receives your selected location’s coordinates for your forecast."
        } else if has_city {
            "Open-Meteo receives the city name you enter and its coordinates for your forecast."
        } else {
            "Search and pick a city to share its coordinates with Open-Meteo for your forecast."
        };
        r.draw_text_wrapped(
            sharing,
            &r.font_body,
            RectF::new(x, page.y + 134.0, w, 37.0),
            t.text_secondary,
        )?;
        r.draw_text(
            "Weather data by Open-Meteo.com",
            &r.font_small,
            RectF::new(x, page.y + 190.0, 185.0, 20.0),
            t.text_secondary,
            TextAlign::LeftTop,
        )?;
        if weather_on {
            if let Some(error) = &state.live.today.weather.error {
                r.draw_text_wrapped(
                    error,
                    &r.font_small,
                    RectF::new(x + 188.0, page.y + 173.0, w - 188.0, 34.0),
                    t.danger,
                )?;
            }
        }

        let clipboard = RectF::new(page.x, page.y + weather.h + GAP, page.w, 125.0);
        self.panel(clipboard)?;
        let clipboard_on = state.config.clipboard_enabled;
        self.toggle(
            state,
            RectF::new(x, clipboard.y + 6.0, w, 35.0),
            HitAction::ToggleClipboardEnabled,
            "Clipboard history",
            None,
            clipboard_on,
        )?;
        self.detail(
            "Copied text and images are stored locally in %APPDATA%\\Kaze\\clipboard.",
            RectF::new(x, clipboard.y + 43.0, w, 21.0),
        )?;
        let count = state.live.clipboard.len();
        let saved = if count == 1 {
            "1 item saved".into()
        } else {
            format!("{count} items saved")
        };
        self.detail(&saved, RectF::new(x, clipboard.y + 78.0, w - 150.0, 34.0))?;
        let clear = RectF::new(x + w - 146.0, clipboard.y + 78.0, 146.0, 34.0);
        self.button(
            state,
            clear,
            HitAction::ClearUnpinnedClips,
            "Clear unpinned history",
            false,
        )?;

        if editing {
            self.city_dropdown(state, field, page)?;
        }
        Ok(())
    }

    fn city_dropdown(&self, state: &mut AppState, field: RectF, page: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        let query = state.city_buffer.trim();
        let query_len = query.chars().count();
        let results = &state.live.city_search.results;
        let matches_query = state
            .live
            .city_search
            .query
            .eq_ignore_ascii_case(query);
        let show_results = query_len >= 2 && matches_query && !results.is_empty();
        let row_h = 40.0;
        let visible_rows = results.len().min(5);
        let pad = 6.0;
        let drop_h = if show_results {
            visible_rows as f32 * row_h + (visible_rows.saturating_sub(1) as f32) * 2.0 + pad * 2.0
        } else {
            42.0
        };
        let max_w = (page.x + page.w - INSET) - field.x;
        let drop_rect = RectF::new(
            field.x,
            field.y + field.h + 5.0,
            field.w.max(max_w.min(380.0)).min(max_w),
            drop_h,
        );

        let bg_top = if t.oled_t > 0.5 {
            rgba(10, 10, 13, 0.99)
        } else {
            rgba(22, 26, 36, 0.97)
        };
        let bg_bot = if t.oled_t > 0.5 {
            rgba(4, 4, 7, 0.99)
        } else {
            rgba(11, 14, 21, 0.98)
        };
        r.draw_glass_card(
            drop_rect,
            10.0,
            bg_top,
            bg_bot,
            t.accent_stroke,
            t.card_rim_bottom,
        )?;

        if query_len < 2 {
            return r.draw_text(
                "Type at least 2 letters to search cities…",
                &r.font_small,
                RectF::new(drop_rect.x + 12.0, drop_rect.y, drop_rect.w - 24.0, drop_rect.h),
                t.text_secondary,
                TextAlign::LeftCenter,
            );
        }
        if state.city_search_loading || (!matches_query && state.city_search_due.is_some()) {
            return r.draw_text(
                &format!("Searching “{query}”…"),
                &r.font_small,
                RectF::new(drop_rect.x + 12.0, drop_rect.y, drop_rect.w - 24.0, drop_rect.h),
                t.text_secondary,
                TextAlign::LeftCenter,
            );
        }
        if let Some(err) = state.live.city_search.error.as_ref().filter(|_| matches_query) {
            return r.draw_text(
                &format!("{err}. Press Enter to retry."),
                &r.font_small,
                RectF::new(drop_rect.x + 12.0, drop_rect.y, drop_rect.w - 24.0, drop_rect.h),
                t.danger,
                TextAlign::LeftCenter,
            );
        }
        if !show_results {
            return r.draw_text(
                if matches_query {
                    "No matching cities found."
                } else {
                    "Press Enter to search cities."
                },
                &r.font_small,
                RectF::new(drop_rect.x + 12.0, drop_rect.y, drop_rect.w - 24.0, drop_rect.h),
                t.text_secondary,
                TextAlign::LeftCenter,
            );
        }

        let highlight = state.city_highlight_idx.min(visible_rows - 1);
        for (idx, city) in results.iter().take(visible_rows).enumerate() {
            let row = RectF::new(
                drop_rect.x + pad,
                drop_rect.y + pad + idx as f32 * (row_h + 2.0),
                drop_rect.w - pad * 2.0,
                row_h,
            );
            let action = HitAction::SelectCitySuggestion(idx);
            state.hit_regions.push(HitRegion { rect: row, action });
            let hover = state.hover_t(action);
            let is_hl = idx == highlight;
            let is_current = state
                .config
                .weather_lat
                .zip(state.config.weather_lon)
                .is_some_and(|(lat, lon)| {
                    (lat - city.lat).abs() < 0.01 && (lon - city.lon).abs() < 0.01
                });

            if is_hl || hover > 0.01 {
                let mut fill = if is_hl {
                    t.nav_pill_active_top
                } else {
                    t.nav_pill_hover
                };
                if !is_hl {
                    fill.a *= hover;
                }
                let rim = if is_hl { Some(t.card_rim_top) } else { None };
                r.draw_rounded_card(row, 7.0, fill, rim)?;
            }

            let coords = city.coords_label();
            let coord_w = 104.0;
            let check_space = if is_current { 18.0 } else { 0.0 };
            let text_w = (row.w - 20.0 - coord_w - check_space).max(80.0);
            let sub = city.subtitle();
            if sub.is_empty() {
                r.draw_text(
                    &city.name,
                    &r.font_label,
                    RectF::new(row.x + 10.0, row.y, text_w, row.h),
                    t.text_primary,
                    TextAlign::LeftCenter,
                )?;
            } else {
                r.draw_text(
                    &city.name,
                    &r.font_label,
                    RectF::new(row.x + 10.0, row.y + 4.0, text_w, 17.0),
                    t.text_primary,
                    TextAlign::LeftCenter,
                )?;
                r.draw_text(
                    &sub,
                    &r.font_small,
                    RectF::new(row.x + 10.0, row.y + 21.0, text_w, 15.0),
                    t.text_secondary,
                    TextAlign::LeftCenter,
                )?;
            }
            r.draw_text(
                &coords,
                &r.font_micro,
                RectF::new(row.x + row.w - coord_w - 8.0 - check_space, row.y, coord_w, row.h),
                if is_current { t.accent_text } else { t.text_muted },
                TextAlign::RightCenter,
            )?;
            if is_current {
                icons::draw_check(
                    r,
                    row.x + row.w - 14.0,
                    row.y + row.h * 0.5,
                    0.75,
                    t.accent_text,
                )?;
            }
        }
        Ok(())
    }

    fn updates(&self, state: &mut AppState, page: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        let x = page.x + INSET;
        let w = page.w - 2.0 * INSET;
        self.panel(RectF::new(page.x, page.y, page.w, 56.0))?;
        self.label("Installed version", RectF::new(x, page.y, 160.0, 56.0))?;
        let whats_new = RectF::new(x + w - 104.0 - 94.0, page.y + 14.0, 86.0, 28.0);
        self.button(state, whats_new, HitAction::OpenReleaseNotice, "What's new", false)?;
        r.draw_text(
            concat!("v", env!("CARGO_PKG_VERSION")),
            &r.font_mono,
            RectF::new(x + w - 92.0, page.y, 92.0, 56.0),
            t.text_primary,
            TextAlign::RightCenter,
        )?;

        let y = page.y + 56.0 + GAP;
        #[cfg(feature = "store")]
        {
            self.panel(RectF::new(page.x, y, page.w, 152.0))?;
            r.draw_text(
                "Microsoft Store updates",
                &r.font_title,
                RectF::new(x, y + 14.0, w, 25.0),
                t.text_primary,
                TextAlign::LeftCenter,
            )?;
            r.draw_text_wrapped(
                "Updates are downloaded and installed automatically by the Microsoft Store.",
                &r.font_body,
                RectF::new(x, y + 46.0, w, 46.0),
                t.text_secondary,
            )?;
            self.button(
                state,
                RectF::new(x, y + 102.0, 146.0, 35.0),
                HitAction::CheckForUpdates,
                "Open in Store",
                true,
            )?;
            let support_y = y + 152.0 + GAP;
            self.panel(RectF::new(page.x, support_y, page.w, 138.0))?;
            r.draw_text(
                "Support Kaze",
                &r.font_title,
                RectF::new(x, support_y + 14.0, w, 25.0),
                t.text_primary,
                TextAlign::LeftCenter,
            )?;
            r.draw_text_wrapped(
                "Optional tip jar — Kaze is free with no features locked behind sponsoring.",
                &r.font_body,
                RectF::new(x, support_y + 44.0, w, 38.0),
                t.text_secondary,
            )?;
            self.button(
                state,
                RectF::new(x, support_y + 88.0, 154.0, 35.0),
                HitAction::OpenSponsor,
                "Support on GitHub",
                false,
            )?;
            self.button(
                state,
                RectF::new(x + 164.0, support_y + 88.0, 124.0, 35.0),
                HitAction::OpenStoreReview,
                "Rate & review",
                false,
            )?;
            return Ok(());
        }
        #[cfg(not(feature = "store"))]
        {
        self.panel(RectF::new(page.x, y, page.w, 173.0))?;
        let (title, message, color) = match &state.update_status {
            UpdateStatus::Idle => (
                "Software updates".into(),
                if state.config.auto_update_checks {
                    "Kaze checks for stable updates automatically.".into()
                } else {
                    "Automatic checks are off. Check manually whenever you like.".into()
                },
                t.text_secondary,
            ),
            UpdateStatus::Checking => (
                "Checking for updates…".into(),
                "Looking for the latest release.".into(),
                t.text_secondary,
            ),
            UpdateStatus::UpToDate => {
                ("Kaze is up to date".into(), String::new(), t.text_secondary)
            }
            UpdateStatus::Available(candidate) => {
                if state.update_confirm_open {
                    (
                        if candidate.prerelease {
                            format!("Install pre-release v{} now?", candidate.version)
                        } else {
                            format!("Install v{} now?", candidate.version)
                        },
                        "Kaze will download the installer, verify its checksum, close, and reopen."
                            .into(),
                        t.text_primary,
                    )
                } else if candidate.prerelease {
                    (
                        format!("v{} is available (pre-release)", candidate.version),
                        "Pre-release build — install it only if you want to try upcoming changes."
                            .into(),
                        t.text_secondary,
                    )
                } else {
                    (
                        format!("v{} is available", candidate.version),
                        "Install the update now or come back to it later.".into(),
                        t.text_secondary,
                    )
                }
            }
            UpdateStatus::Installing => (
                "Installing update…".into(),
                "Kaze will close when the installer starts.".into(),
                t.text_secondary,
            ),
            UpdateStatus::InstallFailed {
                message, corrupted, ..
            } => (
                if *corrupted {
                    "Installer verification failed".into()
                } else {
                    "Update download failed".into()
                },
                message.clone(),
                t.danger,
            ),
            UpdateStatus::Failed(error) => ("Update failed".into(), error.clone(), t.danger),
        };
        r.draw_text(
            &title,
            &r.font_title,
            RectF::new(x, y + 11.0, w, 25.0),
            t.text_primary,
            TextAlign::LeftCenter,
        )?;
        r.draw_text_wrapped(
            &message,
            &r.font_body,
            RectF::new(x, y + 42.0, w, 69.0),
            color,
        )?;
        match state.update_status {
            UpdateStatus::Available(_) => {
                if state.update_confirm_open {
                    let confirm = RectF::new(x, y + 123.0, 128.0, 35.0);
                    let cancel = RectF::new(x + 138.0, confirm.y, 82.0, confirm.h);
                    self.button(
                        state,
                        confirm,
                        HitAction::ConfirmInstallUpdate,
                        "Confirm install",
                        true,
                    )?;
                    self.button(state, cancel, HitAction::CancelInstallUpdate, "Cancel", false)?;
                } else {
                    let install = RectF::new(x, y + 123.0, 100.0, 35.0);
                    let later = RectF::new(x + 110.0, install.y, 78.0, install.h);
                    self.button(state, install, HitAction::InstallUpdate, "Install", true)?;
                    self.button(state, later, HitAction::DismissUpdate, "Later", false)?;
                }
            }
            UpdateStatus::InstallFailed { .. } => {
                let retry = RectF::new(x, y + 123.0, 196.0, 35.0);
                let check = RectF::new(x + 206.0, retry.y, 108.0, retry.h);
                self.button(
                    state,
                    retry,
                    HitAction::ConfirmInstallUpdate,
                    "Download & install again",
                    true,
                )?;
                self.button(state, check, HitAction::CheckForUpdates, "Check again", false)?;
            }
            UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Failed(_) => {
                let label = if matches!(state.update_status, UpdateStatus::Failed(_)) {
                    "Try again"
                } else {
                    "Check for updates"
                };
                self.button(
                    state,
                    RectF::new(x, y + 123.0, 146.0, 35.0),
                    HitAction::CheckForUpdates,
                    label,
                    true,
                )?;
            }
            UpdateStatus::Checking | UpdateStatus::Installing => {}
        }

        let auto_panel = RectF::new(page.x, y + 173.0 + GAP, page.w, 78.0);
        self.panel(auto_panel)?;
        let auto_on = state.config.auto_update_checks;
        self.toggle(
            state,
            RectF::new(x, auto_panel.y + 10.0, w, 58.0),
            HitAction::ToggleAutoUpdateChecks,
            "Automatic update checks",
            Some("Checks GitHub for stable releases only. Never auto-installs."),
            auto_on,
        )?;

        let support_panel = RectF::new(page.x, auto_panel.y + auto_panel.h + GAP, page.w, 84.0);
        self.panel(support_panel)?;
        let sponsor_btn = RectF::new(x + w - 154.0, support_panel.y + (support_panel.h - 34.0) * 0.5, 154.0, 34.0);
        let text_w = w - 170.0;
        r.draw_text(
            "Support Kaze",
            &r.font_title,
            RectF::new(x, support_panel.y + 14.0, text_w, 22.0),
            t.text_primary,
            TextAlign::LeftCenter,
        )?;
        r.draw_text_wrapped(
            "Kaze is free and built independently. Sponsoring helps keep updates coming.",
            &r.font_body,
            RectF::new(x, support_panel.y + 40.0, text_w, 34.0),
            t.text_secondary,
        )?;
        self.button(state, sponsor_btn, HitAction::OpenSponsor, "Sponsor on GitHub", false)?;
        Ok(())
        }
    }

    fn label(&self, text: &str, rect: RectF) -> Result<()> {
        self.renderer.draw_text(
            text,
            &self.renderer.font_label,
            rect,
            self.tokens.text_primary,
            TextAlign::LeftCenter,
        )
    }

    fn detail(&self, text: &str, rect: RectF) -> Result<()> {
        self.renderer.draw_text(
            text,
            &self.renderer.font_body,
            rect,
            self.tokens.text_secondary,
            TextAlign::LeftCenter,
        )
    }

    fn panel(&self, rect: RectF) -> Result<()> {
        let t = self.tokens;
        self.renderer.draw_glass_card(
            rect,
            RADIUS,
            t.card_top,
            t.card_bottom,
            t.card_rim_top,
            t.card_rim_bottom,
        )
    }

    fn feedback(&self, state: &mut AppState, page: RectF) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        let x = page.x + INSET;
        let w = page.w - 2.0 * INSET;

        let unread_index = state.feedback_store.unread_reply_index();
        let reports_snapshot = state.feedback_store.reports.clone();
        let unread = if let Some(index) = unread_index {
            let report = &reports_snapshot[index];
            let reply = r.feedback_text_layout(
                report.reply.as_deref().unwrap_or_default(), &r.font_body, w,
            )?;
            let summary = r.feedback_text_layout(
                &format!("Your report: {}", report.snippet), &r.font_small, w - 98.0,
            )?;
            Some((report.reply_key().unwrap(), report, reply, summary))
        } else {
            None
        };

        // Measure exactly the same layouts used for drawing before calculating
        // scroll bounds, so long replies and explicit line breaks never clip.
        let unread_card_h = unread.as_ref().map_or(0.0, |(_, _, reply, summary)| {
            42.0 + reply.height + 12.0 + summary.height.max(26.0) + 14.0
        });
        let form_card_h = 304.0;
        let history_header_h = 56.0;
        let history_replies = reports_snapshot.iter().map(|report| {
            if report.seen {
                report.reply.as_deref().map(|reply| {
                    r.feedback_text_layout(reply, &r.font_body, w - 20.0)
                }).transpose()
            } else {
                Ok(None)
            }
        }).collect::<Result<Vec<_>>>()?;
        let history_rows_h: f32 = if reports_snapshot.is_empty() {
            34.0
        } else {
            history_replies.iter().map(|reply| {
                reply.as_ref().map_or(52.0, |reply| 66.0 + reply.height + 10.0)
            }).sum::<f32>() + 8.0 * reports_snapshot.len().saturating_sub(1) as f32
        };
        let history_card_h = history_header_h + history_rows_h + 14.0;
        let total_h = (if unread_card_h > 0.0 {
            unread_card_h + GAP
        } else {
            0.0
        }) + form_card_h
            + GAP
            + history_card_h;

        state.feedback_scroll.max = (total_h - page.h).max(0.0);
        state.feedback_scroll.target = state
            .feedback_scroll.target
            .clamp(0.0, state.feedback_scroll.max);
        state.feedback_scroll.anim = state.feedback_scroll.anim.clamp(0.0, state.feedback_scroll.max);
        let scroll = state.feedback_scroll.anim;

        let mut cur_y = page.y - scroll;

        let hit_start = state.hit_regions.len();
        let res = r.scroll_fade_v(page, scroll, state.feedback_scroll.max, || -> Result<()> {
            // 1. Unread developer reply, with the acknowledgement after the
            // complete message so long replies can be read before dismissing.
            if let Some((key, report, reply, summary)) = &unread {
                let card = RectF::new(page.x, cur_y, page.w, unread_card_h);
                self.panel(card)?;
                self.disc(x + 4.0, card.y + 22.0, 3.5, t.danger, None)?;
                r.draw_text(
                    &format!("Message from dev  •  ID {}", report.id),
                    &r.font_label,
                    RectF::new(x + 14.0, card.y + 10.0, w - 14.0, 24.0),
                    t.text_primary,
                    TextAlign::LeftCenter,
                )?;
                r.draw_feedback_layout(reply, x, card.y + 42.0, t.text_primary)?;
                let footer_y = card.y + 42.0 + reply.height + 12.0;
                let footer_h = summary.height.max(26.0);
                r.draw_feedback_layout(
                    summary, x, footer_y + (footer_h - summary.height) * 0.5,
                    t.text_secondary,
                )?;
                let close_btn = RectF::new(x + w - 86.0, footer_y + (footer_h - 26.0) * 0.5, 86.0, 26.0);
                self.button(state, close_btn, HitAction::DismissFeedbackReply(*key), "Got it", true)?;
                cur_y += unread_card_h + GAP;
            }

            // 2. Report submission form card.
            let form_card = RectF::new(page.x, cur_y, page.w, form_card_h);
            self.panel(form_card)?;
            self.label("Report type", RectF::new(x, form_card.y + 9.0, w, 23.0))?;
            let choice_w = (w - 14.0) / 3.0;
            let slots = self.selection_group(
                state,
                SettingsChoice::FeedbackKind,
                RectF::new(x + 3.0, form_card.y + 39.0, choice_w, 32.0),
                (choice_w + 4.0, 0.0),
                FeedbackKind::ALL.map(HitAction::SetFeedbackKind),
            )?;
            for (index, (kind, slot)) in FeedbackKind::ALL.into_iter().zip(slots).enumerate() {
                r.draw_text(
                    kind.label(),
                    &r.font_label,
                    slot,
                    self.selection_text(state, SettingsChoice::FeedbackKind, index),
                    TextAlign::Center,
                )?;
            }

            let message_y = form_card.y + 114.0;
            let footer_y = form_card.y + form_card.h - 46.0;
            self.label("Message", RectF::new(x, form_card.y + 85.0, w, 23.0))?;
            r.draw_text(
                &format!("{} / {FEEDBACK_LIMIT}", state.feedback_message.len()),
                &r.font_small,
                RectF::new(x, form_card.y + 85.0, w, 23.0),
                t.text_secondary,
                TextAlign::RightCenter,
            )?;
            let field = RectF::new(x, message_y, w, (footer_y - message_y - 12.0).max(96.0));
            let editing = state.feedback_input_active;
            self.field(state, field, HitAction::FocusFeedbackMessage, editing, false)?;
            let text = RectF::new(field.x + 10.0, field.y + 9.0, field.w - 20.0, field.h - 18.0);
            if state.feedback_message.is_empty() && !editing {
                let hint = match state.feedback_kind {
                    FeedbackKind::Bug => "What happened, and how can we reproduce it?",
                    FeedbackKind::Feedback => "Tell us about your experience with Kaze.",
                    FeedbackKind::Feature => "What would you like Kaze to do?",
                };
                r.draw_text_wrapped(hint, &r.font_body, text, t.text_secondary)?;
            } else {
                r.draw_multiline_input(
                    &state.feedback_message,
                    text,
                    t.text_primary,
                    editing && state.caret_visible(),
                )?;
            }

            if !feedback::configured() {
                self.detail(
                    "Feedback delivery is not configured in this build.",
                    RectF::new(x, footer_y, w, 32.0),
                )?;
            } else {
                let cooldown = feedback::cooldown_remaining(
                    state.feedback_cooldown_until,
                    std::time::Instant::now(),
                );
                let status = match state.feedback_status {
                    FeedbackStatus::Idle => "Reports go to the Kaze team’s Discord channel.",
                    FeedbackStatus::Sending => "Sending report…",
                    FeedbackStatus::Sent => "Report sent.",
                    FeedbackStatus::RateLimited => "Too many reports. Try again shortly.",
                    FeedbackStatus::Failed => "Couldn’t confirm delivery. Your draft is still here.",
                };
                let button_label = if cooldown > 0 {
                    format!("Wait {cooldown}s")
                } else {
                    "Send report".to_string()
                };
                let button = RectF::new(x + w - 112.0, footer_y, 112.0, 32.0);
                let has_message = char::decode_utf16(state.feedback_message.iter().copied())
                    .any(|ch| ch.map_or(true, |ch| !ch.is_whitespace()));
                if has_message && state.feedback_status != FeedbackStatus::Sending && cooldown == 0 {
                    self.button(state, button, HitAction::SendFeedback, &button_label, true)?;
                } else {
                    r.draw_sunken_field(button, 8.0, t)?;
                    r.draw_text(
                        &button_label,
                        &r.font_label,
                        button,
                        t.text_muted,
                        TextAlign::Center,
                    )?;
                }
                self.detail(status, RectF::new(x, footer_y, w - 124.0, 32.0))?;
            }
            cur_y += form_card_h + GAP;

            // 3. Report history card (below the form).
            let history_card = RectF::new(page.x, cur_y, page.w, history_card_h);
            self.panel(history_card)?;
            self.label("Report history", RectF::new(x, history_card.y + 10.0, w, 22.0))?;
            self.detail(
                "Reports are deleted after 15 days unless saved.",
                RectF::new(x, history_card.y + 32.0, w, 18.0),
            )?;
            let mut ry = history_card.y + history_header_h;
            if reports_snapshot.is_empty() {
                self.detail("No reports sent yet.", RectF::new(x, ry, w, 28.0))?;
            } else {
                for (idx, report) in reports_snapshot.iter().enumerate() {
                    let reply = history_replies[idx].as_ref();
                    let row_h = reply.map_or(52.0, |reply| 66.0 + reply.height + 10.0);
                    let row = RectF::new(x, ry, w, row_h);
                    ry += row_h + 8.0;
                    if row.intersect(page).is_none() {
                        continue;
                    }
                    r.draw_sunken_field(row, 8.0, t)?;
                    let save_btn = RectF::new(row.x + row.w - 76.0, row.y + 10.0, 66.0, 26.0);
                    let save_label = if report.saved { "Saved" } else { "Save" };
                    self.button(
                        state,
                        save_btn,
                        HitAction::ToggleSaveFeedbackReport(idx),
                        save_label,
                        report.saved,
                    )?;
                    r.draw_text(
                        &format!("ID {}  •  {}", report.id, report.kind),
                        &r.font_small,
                        RectF::new(row.x + 10.0, row.y + 6.0, row.w - 94.0, 18.0),
                        t.text_secondary,
                        TextAlign::LeftCenter,
                    )?;
                    r.draw_text(
                        &report.snippet,
                        &r.font_small,
                        RectF::new(row.x + 10.0, row.y + 26.0, row.w - 94.0, 20.0),
                        t.text_primary,
                        TextAlign::LeftCenter,
                    )?;
                    if let Some(reply) = reply {
                        r.draw_text(
                            "Dev reply",
                            &r.font_small,
                            RectF::new(row.x + 10.0, row.y + 49.0, row.w - 20.0, 16.0),
                            t.accent,
                            TextAlign::LeftCenter,
                        )?;
                        r.draw_feedback_layout(
                            reply, row.x + 10.0, row.y + 66.0, t.text_primary,
                        )?;
                    }
                }
            }

            Ok(())
        });

        // Clip feedback controls to the same viewport as their rendered pixels.
        let mut index = 0;
        state.hit_regions.retain_mut(|hit| {
            index += 1;
            if index <= hit_start {
                return true;
            }
            if let Some(visible) = hit.rect.intersect(page) {
                hit.rect = visible;
                true
            } else {
                false
            }
        });
        res
    }

    fn selection_group<const N: usize>(
        &self,
        state: &mut AppState,
        choice: SettingsChoice,
        first: RectF,
        stride: (f32, f32),
        actions: [HitAction; N],
    ) -> Result<[RectF; N]> {
        let r = self.renderer;
        let t = self.tokens;
        let (dx, dy) = stride;
        let last = (N - 1) as f32;
        let track = RectF::new(
            first.x - 3.0,
            first.y - 3.0,
            first.w + dx * last + 6.0,
            first.h + dy * last + 6.0,
        );
        r.draw_sunken_field(track, RADIUS, t)?;

        let slots = std::array::from_fn(|index| first.offset(dx * index as f32, dy * index as f32));
        let selected = choice.target(&state.config, state.feedback_kind) as usize;
        for (index, (slot, action)) in slots.into_iter().zip(actions).enumerate() {
            state.hit_regions.push(HitRegion { rect: slot, action });
            let hover = state.hover_t(action).max(state.press_t(action));
            if index != selected && hover > 0.01 {
                let mut fill = t.nav_pill_hover;
                fill.a *= hover;
                r.draw_rounded_card(slot, 8.0, fill, None)?;
            }
        }
        let pill = selection_rect(first, stride, N, state.settings_choice_span(choice));
        let indicator = match choice {
            SettingsChoice::Visibility => SelectionIndicator::Right,
            SettingsChoice::Posture
            | SettingsChoice::Theme
            | SettingsChoice::LyricsBackdrop
            | SettingsChoice::Hotkey
            | SettingsChoice::AdjustmentHotkey
            | SettingsChoice::FeedbackKind => SelectionIndicator::Bottom,
        };
        r.draw_selection_pill_with_indicator(pill, t, indicator)?;
        Ok(slots)
    }

    fn selection_text(
        &self,
        state: &AppState,
        choice: SettingsChoice,
        index: usize,
    ) -> D2D1_COLOR_F {
        let proximity = 1.0 - (state.settings_choice_position(choice) - index as f32).abs();
        lerp_color(
            self.tokens.text_secondary,
            self.tokens.text_primary,
            proximity.clamp(0.0, 1.0),
        )
    }

    fn control(
        &self,
        state: &mut AppState,
        rect: RectF,
        action: HitAction,
        selected: bool,
    ) -> Result<()> {
        state.hit_regions.push(HitRegion { rect, action });
        self.renderer
            .draw_interactive_card(state, rect, 8.0, selected, action, self.tokens)
    }

    fn button(
        &self,
        state: &mut AppState,
        rect: RectF,
        action: HitAction,
        label: &str,
        primary: bool,
    ) -> Result<()> {
        self.control(state, rect, action, primary)?;
        let mut color = self.tokens.text_primary;
        if action == HitAction::ClearUnpinnedClips {
            color = lerp_color(color, self.tokens.danger, state.hover_t(action));
        }
        self.renderer.draw_text(
            label,
            &self.renderer.font_label,
            rect,
            color,
            TextAlign::Center,
        )
    }

    fn field(
        &self,
        state: &mut AppState,
        rect: RectF,
        action: HitAction,
        focused: bool,
        invalid: bool,
    ) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        state.hit_regions.push(HitRegion { rect, action });
        let hover = state.hover_t(action);
        if focused || hover > 0.01 {
            let rim = if invalid {
                t.danger
            } else if focused {
                t.text_secondary
            } else {
                t.card_rim_top
            };
            r.draw_rounded_card(
                rect,
                8.0,
                lerp_color(t.surface_sunken, t.card_hover_top, hover * 0.4),
                Some(rim),
            )
        } else {
            r.draw_sunken_field(rect, 8.0, t)
        }
    }

    fn toggle(
        &self,
        state: &mut AppState,
        row: RectF,
        action: HitAction,
        label: &str,
        detail: Option<&str>,
        enabled: bool,
    ) -> Result<()> {
        let r = self.renderer;
        let t = self.tokens;
        state.hit_regions.push(HitRegion { rect: row, action });
        let hover = state.hover_t(action);
        let press = state.press_t(action);
        if hover > 0.01 || press > 0.01 {
            let mut fill = t.card_hover_top;
            fill.a *= hover.max(press) * 0.65;
            r.draw_rounded_card(
                RectF::new(row.x - 5.0, row.y, row.w + 5.0, row.h),
                8.0,
                fill,
                None,
            )?;
        }
        let label_rect = RectF::new(row.x, row.y, row.w - 94.0, row.h);
        if let Some(detail) = detail {
            self.label(
                label,
                RectF::new(label_rect.x, row.y + 6.0, label_rect.w, 22.0),
            )?;
            self.detail(
                detail,
                RectF::new(label_rect.x, row.y + 30.0, label_rect.w, 20.0),
            )?;
        } else {
            self.label(label, label_rect)?;
        }
        let track = RectF::new(
            row.x + row.w - 38.0,
            row.y + (row.h - 20.0) * 0.5,
            38.0,
            20.0,
        );
        let t_on = state.toggle_t(action, enabled);
        let fill = lerp_color(t.surface_sunken, t.accent_soft_top, t_on);
        let rim = lerp_color(t.surface_sunken_rim, t.text_secondary, t_on);
        r.draw_rounded_card(track, 10.0, fill, Some(rim))?;
        let (k_start, k_end) = state.toggle_knob_stretch(action, enabled);
        let k_left = (k_start.min(k_end)).clamp(-0.08, 1.08);
        let k_right = (k_start.max(k_end)).clamp(-0.08, 1.08);
        let knob_min_x = track.x + 4.0 + 18.0 * k_left;
        let knob_max_x = track.x + 16.0 + 18.0 * k_right;
        let knob_rect = RectF::new(knob_min_x, track.y + 4.0, (knob_max_x - knob_min_x).max(12.0), 12.0);
        r.draw_rounded_card(knob_rect, 6.0, t.text_primary, None)?;
        r.draw_text(
            if enabled { "On" } else { "Off" },
            &r.font_small,
            RectF::new(track.x - 46.0, row.y, 37.0, row.h),
            t.text_secondary,
            TextAlign::RightCenter,
        )
    }

    fn disc(
        &self,
        x: f32,
        y: f32,
        radius: f32,
        fill: D2D1_COLOR_F,
        outline: Option<D2D1_COLOR_F>,
    ) -> Result<()> {
        let r = self.renderer;
        let ellipse = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x, y },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            r.rt.FillEllipse(&ellipse, &r.solid_brush(fill)?);
            if let Some(color) = outline {
                let ring = D2D1_ELLIPSE {
                    radiusX: radius + 2.0,
                    radiusY: radius + 2.0,
                    ..ellipse
                };
                r.rt.DrawEllipse(&ring, &r.solid_brush(color)?, 1.4, None);
            }
        }
        Ok(())
    }
}
