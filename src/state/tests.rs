    use super::{default_lyric_offset_for_app, AppState, CompactPage, TabId};
    use crate::config::AppConfig;
    use crate::sys::lyrics::{LyricLine, TrackLyrics};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn release_notice_is_once_per_updated_profile_and_only_on_expansion() {
        use super::{PanelView, RELEASE_NOTICE_VERSION};

        let config: AppConfig = serde_json::from_str("{}").unwrap();
        let mut state = AppState::new(config);
        assert!(!state.initialize_release_notice(true, RELEASE_NOTICE_VERSION));
        assert!(state.release_notice_pending);
        assert!(!state.expanded);
        assert!(!state.release_notice_active);

        state.begin_expansion(false);
        assert!(matches!(state.panel_view(), PanelView::ReleaseNotice));
        assert!(!state.release_notice_pending);
        assert_eq!(state.config.last_release_notice.as_deref(), Some(RELEASE_NOTICE_VERSION));

        let persisted = serde_json::to_string(&state.config).unwrap();
        state.dismiss_release_notice(false);
        assert!(matches!(state.panel_view(), PanelView::Tab(TabId::Controls)));
        state.begin_collapse();
        state.begin_expansion(false);
        assert!(!state.release_notice_active);

        let mut restarted = AppState::new(serde_json::from_str(&persisted).unwrap());
        assert!(!restarted.initialize_release_notice(true, RELEASE_NOTICE_VERSION));
        restarted.begin_expansion(false);
        assert!(!restarted.release_notice_active);
    }

    #[test]
    fn release_notice_can_open_feedback_and_does_not_interrupt_new_installs() {
        use super::{PanelView, SettingsSection, RELEASE_NOTICE_VERSION};

        let mut fresh = AppState::new(AppConfig::default());
        assert!(fresh.initialize_release_notice(false, RELEASE_NOTICE_VERSION));
        fresh.begin_expansion(false);
        assert!(!fresh.release_notice_active);
        assert_eq!(fresh.config.last_release_notice.as_deref(), Some(RELEASE_NOTICE_VERSION));

        let mut future = AppState::new(AppConfig::default());
        assert!(!future.initialize_release_notice(true, "0.3.4"));
        assert!(!future.release_notice_pending);

        let mut updated = AppState::new(AppConfig::default());
        updated.initialize_release_notice(true, RELEASE_NOTICE_VERSION);
        updated.begin_expansion(true);
        assert!(!updated.release_notice_active);
        assert!(updated.release_notice_pending);
        updated.begin_collapse();
        updated.begin_expansion(false);
        updated.dismiss_release_notice(true);
        assert!(matches!(updated.previous_view, Some(PanelView::ReleaseNotice)));
        assert!(matches!(updated.panel_view(), PanelView::Settings(SettingsSection::Feedback)));
    }

    fn with_captions() -> AppState {
        let mut state = AppState::new(AppConfig {
            lyrics_layout: crate::config::LyricsLayout::Split,
            ..Default::default()
        });
        state.live.media.active = true;
        state.live.media.art_key = "preview".into();
        state.live.lyrics.track_key = state.live.media.art_key.clone();
        state.live.lyrics.lines = Arc::new((0..16).map(|i| LyricLine {
            time_secs: i as f64,
            text: format!("Caption {i}"),
        }).collect());
        state.lyrics_mode = true;
        let (w, h) = state.compact_target_size();
        state.spring_w.set(w);
        state.spring_h.set(h);
        state.anim_w = w;
        state.anim_h = h;
        state
    }

    fn advance(state: &mut AppState, hz: u32) {
        state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / hz as f32);
        state.step_animations();
    }

    #[test]
    fn split_open_and_reversal_share_shell_progress() {
        for hz in [60, 120, 144] {
            let mut state = with_captions();
            let (w, h) = state.compact_target_size();
            state.begin_expansion(false);
            assert_eq!(state.active_tab, TabId::Lyrics);
            for _ in 0..hz / 10 {
                advance(&mut state, hz);
                let t = state.expand_progress;
                assert!(t > 0.0 && t < 1.0);
                assert!((state.anim_w - (w + (840.0 - w) * t)).abs() < 0.5);
                assert!((state.anim_h - (h + (496.0 - h) * t)).abs() < 0.5);
            }
            let midway = state.expand_progress;
            state.begin_collapse();
            assert_eq!(state.expand_progress, midway);
            for _ in 0..hz / 12 { advance(&mut state, hz); }
            assert!(state.expand_progress > 0.0 && state.expand_progress < midway);
            state.begin_expansion(false);
            for _ in 0..hz { advance(&mut state, hz); }
            assert_eq!(state.expand_progress, 1.0);
            assert_eq!((state.anim_w, state.anim_h), (840.0, 496.0));
        }
    }

    #[test]
    fn compact_width_tracks_each_line_immediately_even_when_hovered() {
        let mut state = with_captions();
        for (measured, width) in [(500.0, 640.0), (412.0, 604.0), (40.0, 360.0), (300.0, 492.0)] {
            state.fit_lyric_width(measured);
            assert_eq!(state.compact_target_size().0, width);
        }
        state.hover_action = Some(super::HitAction::MediaNext);
        state.fit_lyric_width(180.0);
        assert_eq!(state.lyric_display_width, 180.0);
    }

    #[test]
    fn compact_focus_pages_default_to_media_and_reset_when_either_page_goes_away() {
        let mut state = AppState::new(AppConfig::default());
        assert_eq!(state.compact_page(), CompactPage::Idle);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        let timer_size = state.compact_target_size();
        assert!(!state.has_compact_pages());
        assert!(!state.select_compact_page(CompactPage::Media));

        state.live.media.active = true;
        assert!(state.has_compact_pages());
        assert_eq!(state.compact_page(), CompactPage::Media, "a paused session keeps its media page");
        let paired_size = state.compact_target_size();
        assert!(state.select_compact_page(CompactPage::Focus));
        assert_eq!(state.compact_page(), CompactPage::Focus);
        assert_eq!(state.compact_target_size(), timer_size);
        assert!(timer_size.0 < paired_size.0);
        assert!(state.select_compact_page(CompactPage::Media));
        assert_eq!(state.compact_target_size(), paired_size);
        assert!(state.select_compact_page(CompactPage::Focus));

        state.live.media.playing = true;
        state.live.media.art_key = "next song".into();
        state.sync_compact_pages();
        state.live.media.playing = false;
        state.sync_compact_pages();
        assert_eq!(state.compact_page(), CompactPage::Focus);

        state.live.media.active = false;
        state.sync_compact_pages();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        assert!(!state.has_compact_pages());
        assert_eq!(state.compact_target_size(), timer_size);

        state.live.media.active = true;
        assert_eq!(state.compact_page(), CompactPage::Media);
        assert!(state.select_compact_page(CompactPage::Focus));
        state.focus_phase_remaining_secs = 0.0;
        assert!(state.step_focus_timer());
        assert!(!state.has_compact_pages());
        assert_eq!(state.compact_page(), CompactPage::Media);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Media);
    }

    #[test]
    fn paused_focus_timer_stays_in_compact_notch_until_reset() {
        let mut state = AppState::new(AppConfig::default());
        assert_eq!(state.compact_page(), CompactPage::Idle);
        state.toggle_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Focus);
        // Pausing keeps the timer visible on the compact notch.
        state.toggle_focus_timer();
        assert!(!state.focus_running);
        assert!(state.focus_has_started);
        assert_eq!(state.compact_page(), CompactPage::Focus);
        // Only resetting (or finishing) removes it.
        state.reset_focus_timer();
        assert_eq!(state.compact_page(), CompactPage::Idle);
    }

    #[test]
    fn compact_timer_stays_narrow_and_returning_to_lyrics_uses_the_current_line_width() {
        let mut state = with_captions();
        state.toggle_focus_timer();
        state.fit_lyric_width(448.0);
        assert_eq!(state.compact_target_size().0, 640.0 + super::metrics::COMPACT_PAGE_INDICATOR_WIDTH);

        assert!(state.select_compact_page(CompactPage::Focus));
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
        state.fit_lyric_width(200.0);
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.anim_w, super::metrics::COMPACT_TIMER_WIDTH);

        assert!(state.select_compact_page(CompactPage::Media));
        let paired_media_width = 392.0 + super::metrics::COMPACT_PAGE_INDICATOR_WIDTH;
        assert_eq!(state.compact_target_size().0, paired_media_width);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.anim_w, paired_media_width);
    }

    #[test]
    fn adjustment_feedback_reveals_hidden_notch_and_restores_selected_page() {
        use crate::config::VisibilityMode;
        use crate::sys::adjustment::AdjustmentKind;
        let mut state = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, ..Default::default() });
        state.toggle_focus_timer();
        state.live.media.active = true;
        assert!(state.select_compact_page(CompactPage::Focus));
        assert!(state.should_hide());
        state.show_adjustment(AdjustmentKind::Brightness, Some(65));
        assert!(!state.should_hide());
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_ADJUSTMENT_WIDTH);
        assert_eq!(state.compact_page(), CompactPage::Focus);
        state.expanded = true;
        state.active_tab = TabId::Controls;
        assert!(!state.adjustment_overlay_visible());
        state.active_tab = TabId::Today;
        assert!(state.adjustment_overlay_visible());
        state.expanded = false;
        state.adjustment_feedback.as_mut().unwrap().until = Instant::now() - Duration::from_millis(1);
        assert!(state.refresh_adjustment());
        assert!(state.should_hide());
        assert_eq!(state.compact_target_size().0, super::metrics::COMPACT_TIMER_WIDTH);
    }

    #[test]
    fn line_changes_preserve_outgoing_text_and_seeks_skip_distant_lines() {
        let mut state = with_captions();
        state.media_pos_anchor = 2.2;
        advance(&mut state, 60);
        state.lyric_scroll_pos = 2.0;
        state.media_pos_anchor = 3.2;
        advance(&mut state, 60);
        assert_eq!(state.previous_lyric, Some(2));
        assert_eq!(state.displayed_lyric(), "Caption 3");
        assert!(state.lyric_scroll_pos > 2.0 && state.lyric_scroll_pos < 3.0);
        state.media_pos_anchor = 13.2;
        advance(&mut state, 60);
        assert_eq!(state.lyric_scroll_pos, 13.0);
        state.live.media.art_key = "other".into();
        advance(&mut state, 60);
        assert_eq!(state.previous_lyric, None);
        assert_eq!(state.lyric_scroll_pos, -1.0);
    }

    #[test]
    fn settings_remain_visible_until_collapse_finishes() {
        use super::{PanelView, SettingsSection};

        let mut state = with_captions();
        state.begin_expansion(false);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        state.begin_expansion(true);
        assert_eq!(state.previous_size, (840.0, 496.0));
        state.select_settings_section(SettingsSection::Privacy);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        state.begin_collapse();
        advance(&mut state, 60);
        assert!(matches!(
            state.panel_view(),
            PanelView::Settings(SettingsSection::Privacy)
        ));
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert!(!state.settings_open);
        assert!(state.previous_view.is_none());
        state.begin_expansion(true);
        assert!(matches!(
            state.panel_view(),
            PanelView::Settings(SettingsSection::Appearance)
        ));
    }

    #[test]
    fn switching_settings_sections_clears_old_hit_targets_and_text_focus() {
        use super::{HitAction, HitRegion, RectF, SettingsSection};

        let mut state = AppState::new(AppConfig::default());
        state.begin_expansion(true);
        state.hex_input_active = true;
        state.hex_error = true;
        let track = RectF::new(50.0, 20.0, 200.0, 6.0);
        state.frost_slider_rect = Some(track);
        state.hit_regions.push(HitRegion {
            rect: track,
            action: HitAction::FrostSlider,
        });
        state.update_hover(Some((60.0, 23.0)));

        state.select_settings_section(SettingsSection::Privacy);
        assert!(!state.hex_input_active && !state.hex_error);
        assert!(state.frost_slider_rect.is_none());
        assert!(state.hit_regions.is_empty());
        assert!(state.hover_action.is_none());

        state.city_input_active = true;
        state.select_settings_section(SettingsSection::Updates);
        assert!(!state.city_input_active);
    }

    #[test]
    fn stretchy_pill_leads_with_the_moving_edge_and_settles() {
        let mut pill = super::StretchyPill::new(0.0, 1.0);
        let dt = 1.0 / 60.0;
        // Move right: end (leading edge) travels faster than start (trailing edge), stretching width > 1.0.
        for _ in 0..4 {
            pill.step(2.0, 3.0, dt, 0.001);
        }
        let (s, e) = pill.span();
        assert!(e - s > 1.05, "expected forward stretch, got width {}", e - s);
        for _ in 0..80 {
            pill.step(2.0, 3.0, dt, 0.001);
        }
        assert_eq!(pill.span(), (2.0, 3.0));

        // Move left: start (leading edge) now outpaces end, stretching width > 1.0 again.
        for _ in 0..4 {
            pill.step(0.0, 1.0, dt, 0.001);
        }
        let (s2, e2) = pill.span();
        assert!(e2 - s2 > 1.05, "expected backward stretch, got width {}", e2 - s2);
    }

    #[test]
    fn settings_highlights_glide_and_follow_the_latest_selection() {
        use super::{AppearanceMode, Posture, SettingsChoice, SettingsSection, VisibilityMode};

        let mut state = AppState::new(AppConfig {
            posture: Posture::FloatingPill,
            appearance_mode: AppearanceMode::OledBlack,
            visibility_mode: VisibilityMode::AlwaysVisible,
            ..AppConfig::default()
        });
        state.begin_expansion(true);
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Theme), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 1.0);

        state.config.posture = Posture::Notch;
        state.config.appearance_mode = AppearanceMode::LiquidGlass;
        state.config.visibility_mode = VisibilityMode::SmartFullscreenHide;
        advance(&mut state, 60);
        let posture = state.settings_choice_position(SettingsChoice::Posture);
        let theme = state.settings_choice_position(SettingsChoice::Theme);
        assert!(posture > 0.0 && posture < 1.0);
        assert!(theme > 0.0 && theme < 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 0.0);
        state.config.posture = Posture::FloatingPill;
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), posture);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.settings_choice_position(SettingsChoice::Posture), 1.0);
        assert_eq!(state.settings_choice_position(SettingsChoice::Theme), 0.0);

        state.select_settings_section(SettingsSection::Behavior);
        state.config.visibility_mode = VisibilityMode::AutoHideTopHover;
        assert!(state.is_animating());
        advance(&mut state, 60);
        let visibility = state.settings_choice_position(SettingsChoice::Visibility);
        assert!(visibility > 0.0 && visibility < 2.0);
        for _ in 0..60 {
            advance(&mut state, 60);
        }
        assert_eq!(state.settings_choice_position(SettingsChoice::Visibility), 2.0);
        assert!(!state.is_animating());
    }

    #[test]
    fn resolves_per_app_lyric_defaults() {
        assert_eq!(default_lyric_offset_for_app("Apple Music"), 2.0);
        assert_eq!(default_lyric_offset_for_app("Opera"), 0.0);
        assert_eq!(default_lyric_offset_for_app("Chrome"), 0.0);
        assert_eq!(default_lyric_offset_for_app("YouTube Music"), 0.0);
        assert_eq!(default_lyric_offset_for_app("Spotify"), 0.0);
    }

    #[test]
    fn sync_media_clock_slews_small_drift_and_snaps_large_jumps() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.playing = true;
        st.live.media.art_key = "track-1".into();
        st.live.media.duration_secs = 200.0;
        st.live.media.playback_rate = 1.5;

        // Initial track sync snaps immediately
        st.live.media.position_secs = 10.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("", true);
        assert!((st.current_playback_pos() - 10.0).abs() < 0.05);
        assert_eq!(st.media_playback_rate, 1.5);
        assert_eq!(st.media_clock_slew, 0.0);

        // Small discrepancy (0.20s <= 0.35s) activates smooth slew without sudden jump
        st.live.media.position_secs = st.current_playback_pos() + 0.20;
        st.live.media.sampled_at = Some(Instant::now());
        let before = st.current_playback_pos();
        st.sync_media_clock("track-1", true);
        assert!((st.current_playback_pos() - before).abs() < 0.03);
        assert!(st.media_clock_slew < -0.15);

        // Large seek (> 0.35s) snaps immediately and clears slew
        st.live.media.position_secs = 55.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!((st.current_playback_pos() - 55.0).abs() < 0.05);
        assert_eq!(st.media_clock_slew, 0.0);
    }

    #[test]
    fn optimistic_seek_hold_ignores_stale_echo_and_clears_on_confirm() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.playing = true;
        st.live.media.can_seek = true;
        st.live.media.art_key = "track-1".into();
        st.live.media.duration_secs = 200.0;
        st.live.media.playback_rate = 1.0;

        // While dragging, preview ratio overrides displayed position
        st.media_seek_preview_ratio = Some(0.5);
        assert!((st.current_playback_pos() - 100.0).abs() < 0.05);

        // Releasing starts optimistic hold at 100.0s
        st.begin_media_seek(100.0);
        assert!(st.pending_seek.is_some());
        assert!(st.media_seek_preview_ratio.is_none());

        // Stale SMTC echo from before the seek (12.0s) is ignored
        st.live.media.position_secs = 12.0;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!(st.pending_seek.is_some());
        assert!((st.current_playback_pos() - 100.0).abs() < 0.5);

        // Matching echo (100.4s) clears hold and follows SMTC normally
        st.live.media.position_secs = 100.4;
        st.live.media.sampled_at = Some(Instant::now());
        st.sync_media_clock("track-1", true);
        assert!(st.pending_seek.is_none());
        assert!((st.current_playback_pos() - 100.4).abs() < 0.5);
    }

    #[test]
    fn lyrics_tab_visibility_tracks_active_media_and_preserves_preference() {
        let mut st = AppState::new(AppConfig::default());
        assert!(!st.lyrics_tab_visible());
        assert!(!st.visible_tabs().contains(&TabId::Lyrics));

        // Media becomes active (even without compact lyrics_mode or synced lyrics):
        // Lyrics tab appears immediately in the expanded tab bar.
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        assert!(st.lyrics_tab_visible());
        let tabs = st.visible_tabs();
        assert_eq!(tabs[0], TabId::Controls);
        assert_eq!(tabs[1], TabId::Lyrics);

        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![
                LyricLine {
                    time_secs: 5.0,
                    text: "Line one".into(),
                },
                LyricLine {
                    time_secs: 10.0,
                    text: "Line two".into(),
                },
            ]),
        };
        assert!(st.lyrics_tab_visible());

        st.media_pos_anchor = 1.0;
        assert_eq!(st.active_lyric_target_pos(), -1.0);

        st.media_pos_anchor = 6.0;
        assert_eq!(st.active_lyric_target_pos(), 0.0);

        st.media_pos_anchor = 11.0;
        assert_eq!(st.active_lyric_target_pos(), 1.0);

        // User turns on compact lyrics mode -> opening expands directly to Lyrics.
        st.lyrics_mode = true;
        st.expanded = true;
        st.active_tab = TabId::Lyrics;

        // Track changes to a song whose lyrics are still loading: stays on Lyrics tab.
        st.live.media.art_key = "track-2".into();
        st.live.lyrics.loading = true;
        assert!(st.is_lyrics_loading());
        assert!(st.lyrics_tab_visible());
        st.step_animations();
        assert_eq!(st.active_tab, TabId::Lyrics);

        // New track finishes loading with no synced lyrics: Lyrics tab remains visible
        // and user's lyrics_mode preference stays true for the next song with lyrics.
        st.live.lyrics = TrackLyrics {
            track_key: "track-2".into(),
            loading: false,
            lines: Arc::new(Vec::new()),
        };
        assert!(!st.is_lyrics_loading());
        assert!(!st.has_synced_lyrics());
        assert!(st.lyrics_tab_visible());
        assert!(st.lyrics_mode);

        // Switching to Controls keeps Lyrics tab visible while media is active.
        st.select_tab(TabId::Controls);
        assert!(st.lyrics_tab_visible());
        assert!(st.visible_tabs().contains(&TabId::Lyrics));

        // Media stops while user is on expanded Lyrics tab -> stays visible until leaving or collapsing.
        st.select_tab(TabId::Lyrics);
        st.expanded = true;
        st.live.media.active = false;
        assert!(st.lyrics_tab_visible());
        assert!(st.visible_tabs().contains(&TabId::Lyrics));

        // Leaving Lyrics tab hides it immediately.
        st.select_tab(TabId::Controls);
        assert!(!st.lyrics_tab_visible());
        assert!(!st.visible_tabs().contains(&TabId::Lyrics));

        // Collapsing from Lyrics tab while no media is active also hides it.
        st.active_tab = TabId::Lyrics;
        st.expanded = false;
        assert!(!st.lyrics_tab_visible());
    }

    #[test]
    fn expanded_lyrics_tab_scrolls_even_when_compact_lyrics_mode_is_off() {
        let mut st = AppState::new(AppConfig::default());
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![
                LyricLine {
                    time_secs: 1.0,
                    text: "First".into(),
                },
                LyricLine {
                    time_secs: 5.0,
                    text: "Second".into(),
                },
            ]),
        };
        st.lyrics_mode = false;
        st.expanded = true;
        st.select_tab(TabId::Lyrics);
        st.media_pos_anchor = 6.0;

        assert!(st.should_drive_lyrics());
        st.step_animations();
        assert_eq!(st.active_lyric_idx, Some(1));
    }

    #[test]
    fn expand_falls_back_to_last_opened_tab_when_no_lyrics_after_load() {
        let mut st = AppState::new(AppConfig::default());
        st.select_tab(TabId::Today);
        assert_eq!(st.last_non_lyrics_tab, TabId::Today);

        st.live.media.active = true;
        st.live.media.art_key = "track-with-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-with-lyrics".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 2.0,
                text: "Hello".into(),
            }]),
        };
        st.lyrics_mode = true;

        // With synced lyrics available and lyrics_mode ON -> opens Lyrics directly.
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Lyrics);

        // Next song finishes loading with no synced lyrics -> expanding opens Today.
        st.live.media.art_key = "track-no-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-no-lyrics".into(),
            loading: false,
            lines: Arc::new(Vec::new()),
        };
        st.expanded = false;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);

        // When lyrics are disabled in Settings -> does not auto-open Lyrics on expand.
        st.config.lyrics_enabled = false;
        st.live.media.art_key = "track-with-lyrics".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-with-lyrics".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 2.0,
                text: "Hello".into(),
            }]),
        };
        st.expanded = false;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
    }

    #[test]
    fn lyrics_hold_keeps_notch_sticky_across_track_skip_then_auto_hides() {
        let mut st = AppState::new(AppConfig::default());
        st.fullscreen_active = true;
        st.live.media.active = true;
        st.live.media.art_key = "track-1".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-1".into(),
            loading: false,
            lines: Arc::new(vec![LyricLine {
                time_secs: 1.0,
                text: "Hello".into(),
            }]),
        };
        st.lyrics_mode = true;
        assert!(!st.should_hide());

        // User skips to next track while lyrics are still loading
        st.arm_lyrics_hold();
        st.live.media.art_key = "track-2".into();
        st.live.lyrics = TrackLyrics {
            track_key: "track-2".into(),
            loading: true,
            lines: Arc::new(Vec::new()),
        };
        assert!(!st.has_synced_lyrics());
        assert!(st.is_lyrics_sticky());
        assert!(!st.should_hide());

        // Lyrics still fail to arrive and hold window expires -> auto-hides
        st.live.lyrics.loading = false;
        st.lyrics_hold_until = Some(Instant::now() - Duration::from_millis(50));
        assert!(st.refresh_lyrics_hold());
        assert!(!st.is_lyrics_sticky());
        assert!(st.should_hide());
    }

    #[test]
    fn sync_lyric_offset_applies_saved_nudge_even_when_duration_arrives_late() {
        let mut st = AppState::new(AppConfig::default());
        // Saved total 1.5s for Apple Music (hardcoded +2.0s baseline => -0.5s UI delta)
        st.lyric_offsets
            .set("Starboy", "The Weeknd", 230.0, "Apple Music", 1.5, 2.0);

        // Track starts before SMTC reports duration_secs
        st.live.media.active = true;
        st.live.media.title = "Starboy".into();
        st.live.media.artist = "The Weeknd".into();
        st.live.media.app_id = "Apple Music".into();
        st.live.media.art_key = "Starboy|The Weeknd|Apple Music".into();
        st.live.media.duration_secs = 0.0;
        st.sync_lyric_offset("", 0);
        assert_eq!(st.lyric_offset_secs, 0.0);

        // Duration arrives a poll later -> saved total 1.5s resolves to -0.5s relative UI offset
        st.live.media.duration_secs = 230.4;
        st.sync_lyric_offset("Starboy|The Weeknd|Apple Music", 0);
        assert_eq!(st.lyric_offset_secs, -0.5);
        assert_eq!(
            st.app_default_lyric_offset() + st.lyric_offset_secs,
            1.5
        );

        // Pre-existing saved +2.0s for Apple Music resolves to 0.0s UI delta (no doubling!)
        st.lyric_offsets
            .set("Old Song", "Artist", 200.0, "Apple Music", 2.0, 0.0);
        st.live.media.title = "Old Song".into();
        st.live.media.artist = "Artist".into();
        st.live.media.art_key = "Old Song|Artist|Apple Music".into();
        st.live.media.duration_secs = 200.0;
        st.sync_lyric_offset("Starboy|The Weeknd|Apple Music", 230);
        assert_eq!(st.lyric_offset_secs, 0.0);
        assert_eq!(
            st.app_default_lyric_offset() + st.lyric_offset_secs,
            2.0
        );

        // Nudging -1 step (-0.5s) from 0.0 saves total 1.5s in store
        st.nudge_lyric_offset(-1);
        assert_eq!(st.lyric_offset_secs, -0.5);
        assert_eq!(
            st.lyric_offsets.get("Old Song", "Artist", 200.0, "Apple Music"),
            Some(1.5)
        );
    }

    #[test]
    fn lyrics_layout_controls_expanded_lyrics_tab_size() {
        use crate::config::LyricsLayout;
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.lyrics_layout, LyricsLayout::Stacked);

        let mut st = AppState::new(cfg.clone());
        st.expanded = true;
        st.active_tab = TabId::Lyrics;
        assert_eq!(st.target_size(), (730.0, 392.0));

        st.config.lyrics_layout = LyricsLayout::Split;
        assert_eq!(st.target_size(), (840.0, 496.0));

        // Legacy configs without `lyrics_layout` deserialize cleanly to Stacked
        let parsed: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.lyrics_layout, LyricsLayout::Stacked);

        // Round-trip Split selection
        cfg.lyrics_layout = LyricsLayout::Split;
        let json = serde_json::to_string(&cfg).unwrap();
        let round_trip: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(round_trip.lyrics_layout, LyricsLayout::Split);
    }

    #[test]
    fn accent_keeps_song_when_paused_and_uses_wallpaper_default_when_idle() {
        use crate::config::RgbColor;

        let manual = RgbColor::new(0x11, 0x22, 0x33);
        let wallpaper = RgbColor::new(0x44, 0x88, 0xCC);
        let song = RgbColor::new(0xEE, 0x55, 0x22);

        // Legacy configs without `accent_from_wallpaper` default to true
        let parsed: AppConfig = serde_json::from_str(r#"{"accent":{"r":17,"g":34,"b":51}}"#).unwrap();
        assert!(parsed.accent_from_wallpaper);
        assert_eq!(parsed.accent, manual);

        let mut st = AppState::new(parsed);
        // No wallpaper decoded yet -> falls back to config.accent
        assert_eq!(st.target_accent_rgb(), manual);

        // Wallpaper accent decoded -> becomes default when nothing is in the player
        st.live.active_wallpaper_accent = Some(wallpaper);
        assert_eq!(st.target_accent_rgb(), wallpaper);

        // Song playing -> uses song thumbnail accent
        st.live.media.active = true;
        st.live.media.playing = true;
        st.media_avg_accent = Some(song);
        assert_eq!(st.target_accent_rgb(), song);

        // Song paused -> keeps song thumbnail accent instead of reverting
        st.live.media.playing = false;
        assert_eq!(st.target_accent_rgb(), song);

        // Song cleared from player -> reverts to wallpaper default
        st.live.media.active = false;
        st.media_avg_accent = None;
        assert_eq!(st.target_accent_rgb(), wallpaper);

        // Manual Settings selection overrides wallpaper when idle, but song still wins while active
        st.config.accent_from_wallpaper = false;
        assert_eq!(st.target_accent_rgb(), manual);

        st.live.media.active = true;
        st.live.media.playing = false;
        st.media_avg_accent = Some(song);
        assert_eq!(st.target_accent_rgb(), song);
    }

    #[test]
    fn visibility_matrix_handles_fullscreen_autohide_and_peek() {
        use crate::config::VisibilityMode;
        use crate::state::BatteryBannerKind;
        // Smart mode: visible on desktop, hides on fullscreen unless peeking/expanded/sticky.
        let mut st = AppState::new(AppConfig {
            visibility_mode: VisibilityMode::SmartFullscreenHide,
            ..Default::default()
        });
        assert!(!st.should_hide());
        st.fullscreen_active = true;
        assert!(st.should_hide());
        st.peeking = true;
        assert!(!st.should_hide());
        st.peeking = false;
        st.expanded = true;
        assert!(!st.should_hide());
        st.expanded = false;
        st.trigger_battery_banner(BatteryBannerKind::PluggedIn { pct: 80 }, 2000);
        assert!(!st.should_hide());

        // AlwaysVisible: never hides even over fullscreen.
        st.battery_banner = None;
        st.battery_banner_until = None;
        st.config.visibility_mode = VisibilityMode::AlwaysVisible;
        assert!(!st.should_hide());

        // AutoHideTopHover: hides even on desktop until peeking/expanded.
        st.fullscreen_active = false;
        st.config.visibility_mode = VisibilityMode::AutoHideTopHover;
        assert!(st.should_hide());
        st.peeking = true;
        assert!(!st.should_hide());
    }

    #[test]
    fn toast_expires_cleanly() {
        let mut st = AppState::new(AppConfig::default());
        st.show_toast("Could not toggle Wi-Fi.", true);
        assert!(st.active_toast().is_some());
        assert!(!st.refresh_toast());

        st.toast.as_mut().unwrap().until = Instant::now() - Duration::from_millis(10);
        assert!(st.active_toast().is_none());
        assert!(st.refresh_toast());
        assert!(st.toast.is_none());
    }

    #[test]
    fn posture_spring_animates_smoothly_and_reverses_mid_flight() {
        use crate::config::Posture;

        let mut st = AppState::new(AppConfig {
            posture: Posture::Notch,
            ..Default::default()
        });
        assert_eq!(st.posture_anim, 0.0);

        st.config.posture = Posture::FloatingPill;
        assert!(st.is_animating());

        let mut saw_mid = false;
        let mut max_p = 0.0f32;
        for _ in 0..10 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
            if st.posture_anim > 0.1 && st.posture_anim < 0.9 {
                saw_mid = true;
            }
            max_p = max_p.max(st.posture_anim);
        }
        assert!(saw_mid, "posture should travel smoothly through mid-values");

        // Reverse mid-flight back to Notch.
        st.config.posture = Posture::Notch;
        for _ in 0..80 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
            assert!(
                st.posture_anim >= -0.15 && st.posture_anim <= 1.15,
                "posture_anim out of safe range: {}",
                st.posture_anim
            );
        }
        assert!((st.posture_anim - 0.0).abs() < 0.005, "posture should settle back at Notch");

        // Switch to FloatingPill and verify it settles cleanly at 1.0.
        st.config.posture = Posture::FloatingPill;
        for _ in 0..80 {
            st.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            st.step_animations();
        }
        assert!((st.posture_anim - 1.0).abs() < 0.005, "posture should settle at FloatingPill");
    }

    #[test]
    fn timer_snapshot_clamps_invalid_values_and_falls_back_safely() {
        let parse = |raw: &str| {
            let value = serde_json::from_str(raw).ok()?;
            super::parse_timer_snapshot(&value)
        };
        assert_eq!(
            parse(r#"{"duration_secs":1500,"remaining_secs":842.5}"#),
            Some((1500, 842.5, 0, 120))
        );
        assert_eq!(
            parse(
                r#"{"duration_secs":1800,"remaining_secs":1800.0,"break_count":2,"break_duration_secs":120}"#
            ),
            Some((1800, 1800.0, 2, 120))
        );
        assert_eq!(
            parse(r#"{"duration_secs":99999,"remaining_secs":999999.0,"break_count":99,"break_duration_secs":9999}"#),
            Some((25140, 25140.0, 6, 1800))
        );
        assert_eq!(
            parse(r#"{"duration_secs":10,"remaining_secs":-5.0,"break_duration_secs":5}"#),
            Some((60, 0.0, 0, 60))
        );
        assert_eq!(parse("{bad json"), None);
    }

    #[test]
    fn focus_timer_restores_a_paused_break_and_legacy_focus_progress() {
        let mut state = super::AppState::new(Default::default());
        state.focus_duration_secs = 1800;
        state.focus_break_count = 2;
        state.toggle_focus_timer();
        state.advance_focus_phase(Instant::now(), false);
        state.focus_phase_remaining_secs = 75.0;

        let mut restored = super::AppState::new(Default::default());
        restored.restore_focus_timer_snapshot(&state.focus_timer_snapshot().to_string());
        assert_eq!(restored.focus_phase, super::FocusPhase::Break { index: 0 });
        assert_eq!(restored.focus_remaining_secs, 1200.0);
        assert_eq!(restored.focus_display_remaining_secs(), 75.0);
        assert!(!restored.focus_running);
        restored.toggle_focus_timer();
        restored.focus_last_tick = Instant::now() - Duration::from_secs(1);
        restored.step_focus_timer();
        assert!((restored.focus_display_remaining_secs() - 74.0).abs() < 0.1);

        restored.restore_focus_timer_snapshot(
            r#"{"duration_secs":1800,"remaining_secs":1100,"break_count":2}"#,
        );
        assert_eq!(restored.focus_phase, super::FocusPhase::Focus { segment: 1 });
        assert_eq!(restored.focus_remaining_secs, 1100.0);
        assert_eq!(restored.focus_display_remaining_secs(), 500.0);
    }

    #[test]
    fn canceling_a_seek_drag_restores_the_playback_position() {
        let mut state = super::AppState::new(Default::default());
        state.live.media.duration_secs = 120.0;
        state.media_pos_anchor = 10.0;
        state.active_drag = Some(super::ActiveDrag::MediaSeek);
        state.media_seek_preview_ratio = Some(0.5);
        state.media_seek_has_dragged = true;

        assert_eq!(state.current_playback_pos(), 60.0);
        assert!(state.cancel_active_drag());
        assert_eq!(state.current_playback_pos(), 10.0);
        assert!(!state.media_seek_has_dragged);
        assert!(state.pending_seek.is_none());
    }

    #[test]
    fn focus_timer_segments_and_breaks_advance_cleanly() {
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 0), 600);
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 1), 600);
        assert_eq!(super::AppState::focus_segment_secs(1800, 2, 2), 600);
        assert_eq!(
            super::AppState::focus_segment_secs(1000, 2, 0)
                + super::AppState::focus_segment_secs(1000, 2, 1)
                + super::AppState::focus_segment_secs(1000, 2, 2),
            1000
        );

        let mut st = super::AppState::new(Default::default());
        st.focus_duration_secs = 30 * 60;
        st.focus_break_count = 2;
        st.focus_break_duration_secs = 2 * 60;
        assert_eq!(st.focus_total_session_secs(), 34 * 60);

        st.toggle_focus_timer();
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 0 });
        st.advance_focus_phase(std::time::Instant::now(), true);
        assert_eq!(st.focus_phase, super::FocusPhase::Break { index: 0 });
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::BreakStart)
        );
        assert!(st.is_focus_banner_active());

        st.advance_focus_phase(std::time::Instant::now(), true);
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 1 });
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::BreakEnd)
        );

        st.advance_focus_phase(std::time::Instant::now(), false);
        assert_eq!(st.focus_phase, super::FocusPhase::Break { index: 1 });
        st.advance_focus_phase(std::time::Instant::now(), false);
        assert_eq!(st.focus_phase, super::FocusPhase::Focus { segment: 2 });
        st.advance_focus_phase(std::time::Instant::now(), true);
        assert!(!st.focus_running);
        assert_eq!(
            st.focus_sound_pending,
            Some(crate::sys::timer_sound::FocusSoundKind::SessionComplete)
        );
    }

    #[test]
    fn text_edit_handles_cursor_selection_unicode_and_u16() {
        let mut ed = super::TextEdit::default();
        let mut s = String::from("héllo");
        ed.reset_to(s.chars().count());
        assert_eq!(ed.cursor, 5);
        ed.move_left(false);
        ed.move_left(true);
        assert_eq!(ed.selected_text(&s), Some("l"));
        assert!(ed.insert_str(&mut s, "L", 64));
        assert_eq!(s, "hélLo");
        ed.select_all(s.chars().count());
        assert_eq!(ed.selected_text(&s), Some("hélLo"));
        assert!(ed.backspace(&mut s));
        assert_eq!(s, "");
        assert!(ed.insert_str(&mut s, "abc", 2));
        assert_eq!(s, "ab");
        ed.move_home(false);
        assert!(ed.delete_forward(&mut s));
        assert_eq!(s, "b");

        let mut u16_buf: Vec<u16> = "a😀b".encode_utf16().collect();
        ed.reset_to(u16_buf.len());
        ed.move_left(false);
        assert!(ed.backspace_u16(&mut u16_buf));
        assert_eq!(String::from_utf16_lossy(&u16_buf), "ab");
    }

    #[test]
    fn wallpaper_wheel_bounded_below_five_and_endless_from_five() {
        let make_items = |n: u64| -> Vec<crate::sys::wallpaper::WallpaperItem> {
            (1..=n)
                .map(|id| crate::sys::wallpaper::WallpaperItem {
                    id,
                    name: format!("WP {id}"),
                    path: format!("C:\\wp_{id}.png"),
                    is_active: id == 1,
                    thumb_tried: false,
                    thumb: None,
                    orig_w: 1920,
                    orig_h: 1080,
                })
                .collect()
        };

        let mut st = AppState::new(AppConfig::default());
        st.live.wallpapers = make_items(4).into();
        assert!(!st.wallpaper_is_endless());
        st.wp_selected_id = Some(1);
        st.scroll_wallpaper_by(-1.0, true);
        assert_eq!(st.wp_scroll_target, 0.0);
        st.scroll_wallpaper_by(10.0, true);
        assert_eq!(st.wp_scroll_target, 3.0);
        assert_eq!(st.wp_selected_id, Some(1)); // scrolling never auto-selects

        st.live.wallpapers = make_items(5).into();
        assert!(st.wallpaper_is_endless());
        st.wp_scroll_anim = 0.0;
        st.wp_scroll_target = 0.0;
        st.center_wallpaper_id(5); // shortest arc from index 0 to index 4 is -1
        assert!((st.wp_scroll_target - (-1.0)).abs() < 1e-4);
        st.scroll_wallpaper_by(-2.0, true);
        assert!((st.wp_scroll_target - (-3.0)).abs() < 1e-4);
        assert_eq!(st.wp_selected_id, Some(1));
    }

    fn make_activity(
        id: &str,
        source: super::LiveSource,
        state: super::LiveItemState,
        title: &str,
    ) -> super::LiveActivity {
        let now = Instant::now();
        super::LiveActivity {
            telemetry: super::AgentTelemetry::default(),
            id: id.into(),
            source,
            state,
            title: title.into(),
            detail: Some("Running".into()),
            progress: Some(0.5),
            started: now,
            updated: now,
            started_unix_ms: crate::sys::agents::now_unix_ms(),
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
        }
    }

    fn live_agents_state() -> AppState {
        AppState::new(AppConfig { live_agents_enabled: true, ..Default::default() })
    }

    #[test]
    fn disabled_live_agents_ignore_agent_notch_events_and_activities() {
        use super::{LiveEvent, LiveItemState, LiveSource};
        let mut st = AppState::new(AppConfig::default());
        assert!(!st.config.live_agents_enabled);

        st.upsert_live_activity(make_activity("ag-1", LiveSource::Claude, LiveItemState::Waiting, "Claude"));
        st.push_live_event(LiveEvent {
            id: "agent-ev".into(),
            source: LiveSource::Codex,
            state: LiveItemState::Done,
            title: "Codex".into(),
            detail: Some("Finished".into()),
            progress: None,
            priority: 10,
            started: Instant::now(),
            until: Some(Instant::now() + Duration::from_secs(10)),
            sticky: false,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });
        assert!(st.live_activities.is_empty());
        assert!(st.active_live_event().is_none());
        assert!(st.recent_live_events.is_empty());

        // Non-agent system events still appear on the idle notch.
        st.push_live_event(LiveEvent {
            id: "sys-ev".into(),
            source: LiveSource::System,
            state: LiveItemState::Info,
            title: "Wi-Fi".into(),
            detail: Some("Connected".into()),
            progress: None,
            priority: 5,
            started: Instant::now(),
            until: Some(Instant::now() + Duration::from_secs(10)),
            sticky: false,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });
        assert_eq!(st.active_live_event().map(|e| e.id.as_str()), Some("sys-ev"));
    }

    #[test]
    fn compact_pages_cycle_across_media_focus_and_multiple_activities() {
        use super::{LiveItemState, LiveSource};
        let mut st = live_agents_state();
        assert_eq!(st.compact_page(), CompactPage::Idle);
        assert!(!st.has_compact_pages());

        st.live.media.active = true;
        st.focus_running = true;
        st.upsert_live_activity(make_activity("claude-1", LiveSource::Claude, LiveItemState::Working, "Claude"));
        st.upsert_live_activity(make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Waiting, "Antigravity"));

        assert_eq!(
            st.compact_pages(),
            vec![
                CompactPage::Media,
                CompactPage::Focus,
                CompactPage::Activity(0),
                CompactPage::Activity(1),
            ]
        );
        assert_eq!(st.compact_page(), CompactPage::Media);
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Focus);
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Activity(0));
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Activity(1));
        assert!(st.cycle_compact_page(1));
        assert_eq!(st.compact_page(), CompactPage::Media);

        // Removing the selected activity cleanly falls back.
        assert!(st.select_compact_page(CompactPage::Activity(1)));
        assert!(st.remove_live_activity("ag-1"));
        assert_eq!(st.compact_page(), CompactPage::Media);
    }

    #[test]
    fn live_activity_upsert_updates_in_place_and_smart_expand_routes_to_today() {
        use super::{LiveItemState, LiveSource};
        let mut st = live_agents_state();
        st.upsert_live_activity(make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Working, "Antigravity"));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.compact_page(), CompactPage::Activity(0));

        let mut updated = make_activity("ag-1", LiveSource::Antigravity, LiveItemState::Waiting, "Antigravity");
        updated.detail = Some("Needs approval".into());
        st.upsert_live_activity(updated);
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].state, LiveItemState::Waiting);

        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
        assert!(st.today_activity_view);

        // Focus compact page expands to Today (not activity sub-view).
        st.begin_collapse();
        st.remove_live_activity("ag-1");
        st.focus_running = true;
        st.active_tab = TabId::Controls;
        st.begin_expansion(false);
        assert_eq!(st.active_tab, TabId::Today);
        assert!(!st.today_activity_view);
    }

    #[test]
    fn agent_notices_temporarily_reveal_auto_hidden_notch_and_pin_keeps_it_visible() {
        use super::{LiveItemState, LiveSource};
        use crate::config::VisibilityMode;
        let mut st = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, live_agents_enabled: true, ..Default::default() });
        assert!(st.should_hide());
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Working, "Codex"));
        assert!(!st.should_hide());
        assert_eq!(st.active_live_event().unwrap().state, LiveItemState::Working);
        st.dismiss_active_live_event();
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Working, "Codex"));
        assert!(st.should_hide(), "routine updates must not repeatedly reveal Kaze");
        st.upsert_live_activity(make_activity("codex", LiveSource::Codex, LiveItemState::Waiting, "Codex"));
        assert_eq!(st.active_live_event().unwrap().state, LiveItemState::Waiting);
        assert!(!st.should_hide());
        st.live.media.active = true;
        st.focus_running = true;
        st.toggle_agent_notch_pin();
        assert!(st.config.agent_notch_pinned);
        assert_eq!(st.compact_page(), CompactPage::Activity(0));
        st.dismiss_active_live_event();
        assert!(!st.should_hide());
        assert!(st.select_compact_page(CompactPage::Media));
        assert!(st.should_hide());
        assert!(st.select_compact_page(CompactPage::Focus));
        assert!(st.should_hide());
        assert!(st.select_compact_page(CompactPage::Activity(0)));
        assert!(!st.should_hide());
        st.remove_live_activity("codex");
        st.live.media.active = false;
        st.focus_running = false;
        assert!(st.should_hide());
        let idle_width = st.compact_target_size().0;
        st.config.agent_notch_pinned = false;
        assert_eq!(st.compact_target_size().0, idle_width);
        assert!(st.should_hide());
    }

    #[test]
    fn completed_hook_reconciles_only_the_matching_turn_and_blocks_stale_passive_work() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::{AgentDiscoverySnapshot, DiscoveredAgentHint, hook_activity_id, now_unix_ms};
        let mut st = live_agents_state();
        let finished = hook_activity_id(LiveSource::Codex, Some("one"));
        let active = hook_activity_id(LiveSource::Codex, Some("two"));
        st.upsert_live_activity(make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex"));
        st.upsert_live_activity(make_activity(&active, LiveSource::Codex, LiveItemState::Working, "Codex"));
        let completed_ms = now_unix_ms();
        st.live.agents = std::sync::Arc::new(AgentDiscoverySnapshot {
            completed_sessions: [(finished.clone(), completed_ms)].into_iter().collect(),
            hints: vec![DiscoveredAgentHint {
                id: "codex-passive".into(), source: LiveSource::Codex,
                state: LiveItemState::Working, title: "Codex".into(),
                detail: "Old passive hint".into(), tokens: 0,
                target_hwnd: None, hook_id: finished.clone(), observed_ms: completed_ms,
            }],
            ..Default::default()
        });
        assert!(st.sync_discovered_agents());
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, active);
        st.remove_live_activity(&active);
        st.sync_discovered_agents();
        assert!(st.live_activities.is_empty());
        let mut late = make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex");
        late.telemetry.hook_event = Some("posttooluse".into());
        st.upsert_live_activity(late);
        assert!(st.live_activities.is_empty());
        let mut next = make_activity(&finished, LiveSource::Codex, LiveItemState::Working, "Codex");
        next.telemetry.hook_event = Some("userpromptsubmit".into());
        st.upsert_live_activity(next);
        assert_eq!(st.live_activities.len(), 1);
    }

    #[test]
    fn codex_prompt_without_a_session_does_not_leave_a_working_card() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::{AgentDiscoverySnapshot, hook_activity_id};
        let mut st = live_agents_state();
        let id = hook_activity_id(LiveSource::Codex, Some("internal"));
        st.live.agents = std::sync::Arc::new(AgentDiscoverySnapshot {
            native_sources: [LiveSource::Codex].into_iter().collect(),
            ..Default::default()
        });
        let mut prompt = make_activity(&id, LiveSource::Codex, LiveItemState::Working, "Codex");
        prompt.telemetry.hook_event = Some("userpromptsubmit".into());
        st.upsert_live_activity(prompt.clone());
        assert!(st.live_activities.is_empty());
        assert!(st.pending_agent_prompts.contains_key(&id));
        st.pending_agent_prompts.get_mut(&id).unwrap().started -= Duration::from_secs(16);
        st.sync_discovered_agents();
        assert!(st.pending_agent_prompts.is_empty());
        assert!(st.live_activities.is_empty());
        st.upsert_live_activity(prompt);
        let mut tool = make_activity(&id, LiveSource::Codex, LiveItemState::Working, "Codex");
        tool.telemetry.hook_event = Some("pretooluse".into());
        st.upsert_live_activity(tool);
        assert_eq!(st.live_activities.len(), 1);
        assert!(st.pending_agent_prompts.is_empty());
    }

    #[test]
    fn pending_approval_remains_visible_and_resets_live_page_until_resolved() {
        use super::{LiveAction, LiveItemState, LiveSource};
        use crate::config::VisibilityMode;
        let mut st = AppState::new(AppConfig { visibility_mode: VisibilityMode::AutoHideTopHover, live_agents_enabled: true, ..Default::default() });
        st.live.media.active = true;
        st.agent_session_page = 3;
        st.selected_agent_activity = Some("old-details".into());
        let id = "hook:codex:session:approval:1";
        let mut approval = make_activity(id, LiveSource::Codex, LiveItemState::Waiting, "Codex");
        approval.actions = vec![
            LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
            LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
        ];
        st.upsert_live_activity(approval);
        assert_eq!(st.agent_session_page, 0);
        assert!(st.selected_agent_activity.is_none());
        st.dismiss_active_live_event();
        assert!(!st.should_hide());
        assert_eq!(st.compact_target_size().0, super::metrics::COMPACT_APPROVAL_WIDTH);
        assert_eq!(st.pending_agent_approval().map(|a| a.id.as_str()), Some(id));
        st.resolve_approval_notice(id, Some("allow"), true);
        st.remove_live_activity(id);
        assert!(st.pending_agent_approval().is_none());
        assert!(st.should_hide());
        assert!(st.recent_live_events.iter().any(|e| e.detail.as_deref().is_some_and(|detail| detail.starts_with("Allowed"))));
    }

    #[test]
    fn approval_requests_share_the_session_card_and_keep_independent_actions() {
        use super::{LiveAction, LiveItemState, LiveSource};
        let mut st = live_agents_state();
        st.expanded = true;
        st.active_tab = TabId::Today;
        st.today_activity_view = true;
        let parent = "hook:codex:one";
        let first = "hook:codex:one:approval:1";
        let second = "hook:codex:one:approval:2";
        let third = "hook:codex:one:approval:3";
        let other = "hook:codex:two";
        let mut working = make_activity(parent, LiveSource::Codex, LiveItemState::Working, "Codex");
        working.telemetry.input_tokens = Some(2000);
        st.upsert_live_activity(working);
        st.upsert_live_activity(make_activity(other, LiveSource::Codex, LiveItemState::Working, "Codex"));
        for id in [first, second, third] {
            let mut approval = make_activity(id, LiveSource::Codex, LiveItemState::Waiting, "Codex");
            approval.actions = vec![
                LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
                LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
            ];
            st.upsert_live_activity(approval);
        }
        let ordered = st.sorted_working_station_indices();
        assert_eq!(ordered.len(), 2);
        assert_eq!(st.compact_pages().len(), 2);
        assert_eq!(st.pending_approval_count(Some(parent)), 3);
        assert_eq!(st.pending_approval_count(Some(other)), 0);
        assert_eq!(st.pending_approval_count(None), 3);
        assert_eq!(st.live_activities[ordered[0]].id, first);
        assert_eq!(st.session_activity(ordered[0]).telemetry.input_tokens, Some(2000));
        assert_ne!(super::live_activity_action_key(first, "allow"), super::live_activity_action_key(second, "allow"));
        let event = st.active_live_event().unwrap();
        assert!(st.live_event_is_visible_in_recent(event));
        st.selected_agent_activity = Some(parent.into());
        assert_eq!(st.selected_agent_index(), Some(ordered[0]));

        // An asynchronous tool result updates the parent without displacing the approval.
        let mut late = make_activity(parent, LiveSource::Codex, LiveItemState::Working, "Codex");
        late.telemetry.output_tokens = Some(300);
        late.telemetry.hook_event = Some("posttooluse".into());
        st.upsert_live_activity(late);
        assert_eq!(st.session_activity(st.selected_agent_index().unwrap()).telemetry.output_tokens, Some(300));
        st.live_activities.iter_mut().find(|a| a.id == first).unwrap().actions.clear();
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, first);
        assert_eq!(st.pending_agent_approval().unwrap().id, first);
        st.remove_live_activity(first);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, second);
        assert_eq!(st.pending_approval_count(Some(parent)), 2);
        st.remove_live_activity(second);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, third);
        st.remove_live_activity(third);
        assert_eq!(st.live_activities[st.selected_agent_index().unwrap()].id, parent);
        assert_eq!(st.sorted_working_station_indices().len(), 2);
    }

    #[test]
    fn today_and_integrations_keep_ambient_blob_animation() {
        let mut st = AppState::new(AppConfig::default());
        st.expanded = true;
        st.active_tab = TabId::Today;
        st.today_activity_view = true;
        // Disabled by default: Today and Integrations stay completely quiet (0 FPS).
        assert!(!st.has_live_animation());
        assert_eq!(st.ambient_anim_interval_ms(), None);
        st.settings_open = true;
        st.settings_section = super::SettingsSection::Integrations;
        assert!(!st.has_live_animation());

        // When enabled: calm sleeping blobs pace at ~10 FPS (100 ms).
        st.config.live_agents_enabled = true;
        assert!(st.has_live_animation());
        assert_eq!(st.ambient_anim_interval_ms(), Some(100));
        st.settings_open = false;
        assert!(st.has_live_animation());
        assert_eq!(st.ambient_anim_interval_ms(), Some(100));

        // Active working agent bumps Today back to ~30 FPS (33 ms).
        st.upsert_live_activity(make_activity(
            "hook:codex:active",
            super::LiveSource::Codex,
            super::LiveItemState::Working,
            "Codex",
        ));
        assert_eq!(st.ambient_anim_interval_ms(), Some(33));
    }

    #[test]
    fn completion_timestamp_preceding_new_turn_does_not_clear_it() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::AgentDiscoverySnapshot;
        let mut st = live_agents_state();
        let id = "hook:codex:one";
        let mut activity = make_activity(id, LiveSource::Codex, LiveItemState::Working, "Codex");
        let completed = activity.started_unix_ms.saturating_sub(1);
        activity.started -= Duration::from_secs(1);
        st.upsert_live_activity(activity);
        st.live.agents = Arc::new(AgentDiscoverySnapshot {
            completed_sessions: [(id.to_string(), completed)].into_iter().collect(),
            ..Default::default()
        });
        assert!(!st.sync_discovered_agents());
        assert_eq!(st.live_activities.len(), 1);
        let mut delayed = make_activity(id, LiveSource::Codex, LiveItemState::Working, "Codex");
        delayed.started_unix_ms = completed;
        delayed.telemetry.hook_event = Some("posttooluse".into());
        delayed.detail = Some("Stale previous-turn result".into());
        st.upsert_live_activity(delayed);
        assert_eq!(st.live_activities[0].detail.as_deref(), Some("Running"));
    }

    #[test]
    fn approval_from_later_agent_jumps_to_page_one_and_sorts_first() {
        use super::{LiveAction, LiveItemState, LiveSource};
        let mut st = live_agents_state();
        st.active_tab = super::TabId::Today;
        st.today_activity_view = true;
        st.upsert_live_activity(make_activity("hook:codex:1", LiveSource::Codex, LiveItemState::Working, "Codex"));
        st.upsert_live_activity(make_activity("hook:claude:2", LiveSource::Claude, LiveItemState::Working, "Claude"));
        st.upsert_live_activity(make_activity("hook:gemini:3", LiveSource::Gemini, LiveItemState::Working, "Gemini"));
        st.agent_session_page = 1;

        // Existing agent #3 transitions into a pending approval -> auto-jumps to Page 1 at slot 0.
        let mut approval = make_activity("hook:gemini:3", LiveSource::Gemini, LiveItemState::Waiting, "Gemini");
        approval.actions = vec![
            LiveAction { id: "allow".into(), label: "Allow".into(), is_primary: true, is_destructive: false },
            LiveAction { id: "deny".into(), label: "Deny".into(), is_primary: false, is_destructive: true },
        ];
        st.upsert_live_activity(approval);
        assert_eq!(st.agent_session_page, 0);
        let ordered = st.sorted_working_station_indices();
        assert_eq!(st.live_activities[ordered[0]].id, "hook:gemini:3");

        // Two full-telemetry cards + 3 recent events fit within the Live panel height cap.
        for id in ["hook:codex:1", "hook:claude:2"] {
            if let Some(a) = st.live_activities.iter_mut().find(|a| a.id == id) {
                a.telemetry.input_tokens = Some(1_000_000);
                a.telemetry.output_tokens = Some(20_000);
                a.telemetry.cached_tokens = Some(800_000);
                a.telemetry.context_percent = Some(25.0);
                a.telemetry.limit_percent = Some(20.0);
                a.telemetry.secondary_limit_percent = Some(3.0);
            }
        }
        assert_eq!(st.live_activities[ordered[1]].working_card_height(true), 162.0);
        assert!(130.0 + 162.0 + 6.0 + 162.0 + 8.0 + 18.0 + 23.0 * 3.0 + 8.0 <= super::metrics::SETTINGS_SIZE.1);
        assert!(st.panel_size().1 <= super::metrics::SETTINGS_SIZE.1);
    }

    #[test]
    fn details_panel_height_adapts_to_available_agent_telemetry() {
        use super::LiveItemState;
        use super::LiveSource;
        let mut st = live_agents_state();
        st.active_tab = super::TabId::Today;
        st.today_activity_view = true;

        // Minimal agent (task only) uses compact height.
        let minimal = make_activity("hook:antigravity:1", LiveSource::Antigravity, LiveItemState::Working, "Antigravity");
        st.upsert_live_activity(minimal);
        st.selected_agent_activity = Some("hook:antigravity:1".into());
        let min_h = st.panel_size().1;
        assert_eq!(min_h, 216.0);

        // Full-telemetry agent expands cleanly to fit all 3 dashboard tiers.
        if let Some(a) = st.live_activities.iter_mut().find(|a| a.id == "hook:antigravity:1") {
            a.telemetry.project = Some(r"D:\My creations\Athena".into());
            a.telemetry.session = Some("sess-0195".into());
            a.telemetry.model = Some("gpt-6.2-sol".into());
            a.telemetry.input_tokens = Some(1_000_000);
            a.telemetry.output_tokens = Some(20_000);
            a.telemetry.cached_tokens = Some(800_000);
            a.telemetry.context_percent = Some(25.0);
            a.telemetry.limit_percent = Some(20.0);
        }
        let full_h = st.panel_size().1;
        assert_eq!(full_h, 440.0);
        assert!(full_h > min_h);

        // Timeline view keeps a consistent height for 7 rows + footer.
        st.agent_timeline = true;
        assert_eq!(st.panel_size().1, 436.0);
    }

    #[test]
    fn completing_a_session_removes_only_its_approval_cards() {
        use super::{LiveItemState, LiveSource};
        use crate::sys::agents::hook_activity_id;
        let mut st = live_agents_state();
        let first = hook_activity_id(LiveSource::Codex, Some("first"));
        let other = hook_activity_id(LiveSource::Codex, Some("other"));
        for id in [first.clone(), format!("{first}:approval:1"), format!("{first}:approval:2"), format!("{other}:approval:3")] {
            st.upsert_live_activity(make_activity(&id, LiveSource::Codex, LiveItemState::Waiting, "Codex"));
        }
        assert!(st.remove_live_activity(&first));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, format!("{other}:approval:3"));
    }

    #[test]
    fn live_events_respect_priority_sticky_dismiss_and_recent_cap() {
        use super::{LiveEvent, LiveItemState, LiveSource, MAX_RECENT_LIVE_EVENTS};
        let mut st = live_agents_state();
        let now = Instant::now();
        st.push_live_event(LiveEvent {
            id: "low".into(),
            source: LiveSource::Terminal,
            state: LiveItemState::Done,
            title: "Build done".into(),
            detail: None,
            progress: None,
            priority: 1,
            started: now,
            until: Some(now + Duration::from_secs(10)),
            sticky: false,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });
        st.push_live_event(LiveEvent {
            id: "urgent".into(),
            source: LiveSource::Claude,
            state: LiveItemState::Waiting,
            title: "Claude".into(),
            detail: Some("Approve command".into()),
            progress: None,
            priority: 10,
            started: now,
            until: None,
            sticky: true,
            paused_remaining: None,
            actions: Vec::new(),
            target_hwnd: None,
            target_url: None,
            system_icon: None,
        });

        assert_eq!(st.active_live_event().map(|e| e.id.as_str()), Some("urgent"));
        assert!(st.dismiss_active_live_event());
        assert_eq!(st.active_live_event().map(|e| e.id.as_str()), Some("low"));

        for i in 0..12 {
            st.push_live_event(LiveEvent {
                id: format!("ev-{i}"),
                source: LiveSource::System,
                state: LiveItemState::Info,
                title: format!("Event {i}"),
                detail: None,
                progress: None,
                priority: 1,
                started: now,
                until: Some(now + Duration::from_secs(5)),
                sticky: false,
                paused_remaining: None,
                actions: Vec::new(),
                target_hwnd: None,
                target_url: None,
                system_icon: None,
            });
        }
        assert_eq!(st.recent_live_events.len(), MAX_RECENT_LIVE_EVENTS);
    }

    #[test]
    fn first_party_events_seed_silently_and_emit_on_transitions() {
        use super::{LiveItemState, SystemAlertIcon};
        let mut st = AppState::new(AppConfig::default());

        // Placeholder defaults should never trigger alerts
        st.live.audio.device_name = "Default Audio".into();
        st.live.audio.mic_device_name = "No Microphone".into();
        assert!(!st.sync_first_party_live_events());
        assert!(st.active_live_event().is_none());

        // First real device name seeds silently without spamming banners
        st.live.audio.device_name = "Speakers".into();
        st.live.audio.mic_device_name = "Built-in Mic".into();
        st.live.controls.wifi_on = Some(true);
        assert!(!st.sync_first_party_live_events());
        assert!(st.active_live_event().is_none());

        // Switching output device emits an icon-only system alert NOT recorded in recent_live_events
        st.live.audio.device_name = "WH-1000XM5".into();
        assert!(st.sync_first_party_live_events());
        let ev = st.active_live_event().expect("should emit audio switch");
        assert_eq!(ev.title, "Audio Output");
        assert_eq!(ev.detail.as_deref(), Some("WH-1000XM5"));
        assert_eq!(ev.system_icon, Some(SystemAlertIcon::AudioOut));
        assert!(st.recent_live_events.is_empty());

        // Wi-Fi disconnect emits an error event with higher priority
        st.live.controls.wifi_on = Some(false);
        assert!(st.sync_first_party_live_events());
        assert_eq!(st.active_live_event().map(|e| e.title.as_str()), Some("Wi-Fi"));
        assert_eq!(st.active_live_event().map(|e| e.state), Some(LiveItemState::Error));
        assert!(st.recent_live_events.is_empty());
    }

    #[test]
    fn active_downloads_add_activity_and_emit_done_banner_on_finish() {
        let mut st = AppState::new(AppConfig::default());
        assert!(st.sync_active_downloads(Some(crate::sys::downloads::ActiveDownload {
            display_name: "kaze-setup.exe".into(),
            bytes: 1024 * 1024,
            active_count: 1,
        })));
        assert_eq!(st.live_activities.len(), 1);
        assert_eq!(st.live_activities[0].id, "downloads-active");

        assert!(st.sync_active_downloads(None));
        assert!(st.live_activities.is_empty());
        assert_eq!(
            st.active_live_event().map(|e| e.title.as_str()),
            Some("Download complete")
        );
    }
