//! Opt-in desktop smoke test. Uses the real renderer without startup registration,
//! a profile, media control, or an audio session.
use crate::sys::fullscreen::primary_monitor_rect;
use super::*;
use crate::sys::{lyrics::LyricLine, media::DecodedThumb};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

fn sample_player() -> AppState {
    let mut state = AppState::new(AppConfig {
        visibility_mode: VisibilityMode::AlwaysVisible,
        lyrics_layout: LyricsLayout::Split,
        lyrics_backdrop: if std::env::var_os("KAZE_PREVIEW_SILK").is_some() {
            crate::config::LyricsBackdrop::Silk
        } else {
            crate::config::LyricsBackdrop::Aura
        },
        ..Default::default()
    });
    let media = &mut state.live.media;
    media.active = true;
    media.playing = true;
    media.title = "Evening Light".into();
    media.artist = "Kaze".into();
    media.art_key = "preview".into();
    media.duration_secs = 180.0;
    let mut bgra = Vec::new();
    for y in 0..256 {
        for x in 0..256 {
            let color = if (x - 165) * (x - 165) + (y - 105) * (y - 105) < 1550 {
                [170, 232, 255, 255]
            } else if y > 180 - x / 5 + ((x as f32 * 0.03).sin() * 18.0) as i32 {
                [70, 38, 29, 255]
            } else {
                [151, (72 + y / 2) as u8, (65 + y) as u8, 255]
            };
            bgra.extend(color);
        }
    }
    media.art = Some(Arc::new(DecodedThumb {
        width: 256,
        height: 256,
        bgra,
    }));
    state.live.lyrics.track_key = media.art_key.clone();
    let captions = [
        "The evening train arrives",
        "Sunlight spills across the platform",
        "A small window above the city",
        "We watch the distant lights come on, one by one",
        "A little love",
        "The last stop is just ahead",
    ];
    state.live.lyrics.lines = Arc::new(
        (0..90)
            .map(|i| LyricLine {
                time_secs: i as f64 * 2.0,
                text: captions[i % captions.len()].into(),
            })
            .collect(),
    );
    state.media_pos_anchor = 40.0;
    state.lyrics_mode = true;
    state.active_tab = TabId::Controls;
    state.lyric_scroll_pos = state.active_lyric_target_pos();
    let (w, h) = state.target_size();
    state.spring_w.set(w);
    state.spring_h.set(h);
    state.anim_w = w;
    state.anim_h = h;
    state
}

/// cargo test --release --locked motion_preview -- --ignored --nocapture
#[test]
#[ignore = "shows a native overlay on the interactive Windows desktop"]
fn preview_split() {
    run();
}

pub(super) fn run() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).unwrap();
        let class = w!("KazePreviewWnd");
        let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(preview_proc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        assert_ne!(RegisterClassExW(&wc), 0);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            w!("Kaze Motion Preview"),
            WS_POPUP,
            0,
            0,
            360,
            48,
            None,
            None,
            instance,
            None,
        )
        .unwrap();
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let mut monitor = primary_monitor_rect();
        monitor.top += (70.0 * scale) as i32;
        let mut renderer = GlassRenderer::new(hwnd, 360, 48).unwrap();
        if std::env::var_os("KAZE_PREVIEW_CONTROLS_PLAYER").is_some() {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            preview_controls_player(hwnd, &mut renderer, monitor, scale);
            drop(renderer);
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
            return;
        }
        if std::env::var_os("KAZE_PREVIEW_FEEDBACK_REPLY").is_some() {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            preview_feedback_replies(hwnd, &mut renderer, monitor, scale);
            drop(renderer);
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
            return;
        }
        if std::env::var_os("KAZE_PREVIEW_RELEASE_NOTICE").is_some() {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            preview_release_notice(hwnd, &mut renderer, monitor, scale);
            drop(renderer);
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
            return;
        }
        let mut state = sample_player();
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let mut msg = MSG::default();
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        let inspect = std::env::var_os("KAZE_INSPECT").is_some();
        let fixed_dt = inspect || cfg!(test);
        let mut first_bounds = None;
        for frame in 0..540 {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            if frame == 60 || frame == 240 {
                state.begin_expansion(false);
                assert_eq!(state.active_tab, TabId::Lyrics);
            } else if frame == 180 {
                state.begin_collapse();
            } else if frame == 360 {
                state.begin_view_change();
                state.config.lyrics_layout = LyricsLayout::Stacked;
            } else if frame == 420 {
                state.select_tab(TabId::Controls);
            } else if frame == 480 {
                state.select_tab(TabId::Lyrics);
            }
            if frame == 240 {
                state.config.appearance_mode = crate::config::AppearanceMode::OledBlack;
            }
            if frame == 365 {
                let (sw, sh) = GlassRenderer::surface_size(scale);
                renderer.recreate_target(hwnd, sw, sh).unwrap();
            }
            let start = Instant::now();
            if fixed_dt {
                state.last_tick = start - Duration::from_secs_f32(1.0 / 60.0);
            }
            renderer.sync_compact_lyric_width(&mut state);
            state.step_animations();
            renderer
                .render_and_present(hwnd, &mut state, monitor, scale)
                .unwrap();
            let duration = start.elapsed().as_secs_f64() * 1000.0;
            if fixed_dt {
                // Check the actual HWND, the visible region, and inverse hit transform.
                let mut window = RECT::default();
                windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut window).unwrap();
                let bounds = (window.left, window.top, window.right, window.bottom);
                assert_eq!(*first_bounds.get_or_insert(bounds), bounds, "frame {frame}");
                let mut clip = RECT::default();
                let _ = windows::Win32::Graphics::Gdi::GetWindowRgnBox(hwnd, &mut clip);
                let (x, y, w, h) = GlassRenderer::target_screen_bounds(&state, monitor, scale);
                let glass = renderer.backdrop_window();
                let visible = windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(glass);
                assert_eq!(visible.as_bool(), state.appearance_oled_anim < 0.995);
                if visible.as_bool() {
                    let mut rect = RECT::default();
                    windows::Win32::UI::WindowsAndMessaging::GetWindowRect(glass, &mut rect).unwrap();
                    assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (x, y.max(monitor.top), x + w, y + h));
                }
                assert_eq!(window.left + clip.left, x);
                assert_eq!(clip.right - clip.left, w);
                assert_eq!(clip.bottom, h);
                let center = (window.right - window.left) as f32 * 0.5;
                assert!((renderer.content_x(center) - state.anim_w * 0.5).abs() < 0.001);
                let has = |action| state.hit_regions.iter().any(|hit| hit.action == action);
                match frame {
                    59 => assert!(has(HitAction::ExpandPill)),
                    64 => assert!(!has(HitAction::MediaPlayPause)),
                    119 | 300 | 410 => {
                        assert!(has(HitAction::Collapse));
                        assert!(has(HitAction::MediaPlayPause));
                        assert!(has(HitAction::ToggleLyricsLayout));
                    }
                    181 => assert!(has(HitAction::ExpandPill) && !has(HitAction::Collapse)),
                    421 => assert!(!has(HitAction::ToggleLyricsLayout)),
                    _ => {}
                }
            }
            if frame >= 10 && frame < 360 {
                let group = if state.expand_progress > 0.0 && state.expand_progress < 1.0 {
                    1
                } else if state.expanded {
                    2
                } else {
                    0
                };
                samples[group].push(duration);
            }
            let _ = DwmFlush();
            if inspect && matches!(frame, 64 | 69 | 119 | 300 | 410) {
                println!("Holding frame {frame}");
                let deadline = Instant::now() + Duration::from_secs(9);
                while Instant::now() < deadline {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(16));
                }
            }
        }
        for (name, mut times) in ["compact", "resize", "split"].into_iter().zip(samples) {
            if times.is_empty() {
                continue;
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{name} CPU+present ms median {:.3} p95 {:.3} max {:.3}",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                times.last().unwrap()
            );
        }
        // Verify smooth Notch -> FloatingPill transition and settled backdrop alignment.
        state.config.posture = crate::config::Posture::FloatingPill;
        for (mode, label) in [
            (crate::config::AppearanceMode::LiquidGlass, "floating-glass"),
            (crate::config::AppearanceMode::OledBlack, "floating-oled"),
        ] {
            state.config.appearance_mode = mode;
            state.appearance_oled_anim = if mode == crate::config::AppearanceMode::OledBlack {
                1.0
            } else {
                0.0
            };
            let mut times = Vec::with_capacity(48);
            let mut prev_y = None;
            let mut saw_mid = false;
            for frame in 0..48 {
                let start = Instant::now();
                state.last_tick = start - Duration::from_secs_f32(1.0 / 60.0);
                state.step_animations();
                renderer
                    .render_and_present(hwnd, &mut state, monitor, scale)
                    .unwrap();
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                let (x, y, w, h) = GlassRenderer::target_screen_bounds(&state, monitor, scale);
                let target_y =
                    monitor.top + (crate::theme::metrics::FLOATING_TOP_GAP * scale).round() as i32;
                if mode == crate::config::AppearanceMode::LiquidGlass && frame == 0 {
                    assert!(y < target_y, "posture transition must animate from notch rather than teleport");
                    saw_mid = true;
                }
                prev_y = Some(y);
                let glass = renderer.backdrop_window();
                let visible = windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(glass);
                assert_eq!(visible.as_bool(), mode == crate::config::AppearanceMode::LiquidGlass);
                if visible.as_bool() {
                    let mut rect = RECT::default();
                    windows::Win32::UI::WindowsAndMessaging::GetWindowRect(glass, &mut rect)
                        .unwrap();
                    assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (x, y.max(monitor.top), x + w, y + h));
                }
                let _ = DwmFlush();
            }
            let target_y =
                monitor.top + (crate::theme::metrics::FLOATING_TOP_GAP * scale).round() as i32;
            assert_eq!(prev_y, Some(target_y), "{label} did not settle at FloatingPill top gap");
            if mode == crate::config::AppearanceMode::LiquidGlass {
                assert!(saw_mid);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{label} CPU+present ms median {:.3} p95 {:.3} max {:.3}",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                times.last().unwrap()
            );
        }
        drop(renderer);
        let _ = DestroyWindow(hwnd);
        OleUninitialize();
    }
}


/// Exercise the actual notice renderer and its transition back to the normal shell.
unsafe fn preview_release_notice(hwnd: HWND, renderer: &mut GlassRenderer, monitor: RECT, scale: f32) {
    use crate::config::AppearanceMode;
    use crate::state::{PanelView, RELEASE_NOTICE_VERSION};

    for (mode, feedback) in [(AppearanceMode::LiquidGlass, false), (AppearanceMode::OledBlack, true)] {
        let mut state = AppState::new(AppConfig {
            appearance_mode: mode,
            visibility_mode: VisibilityMode::AlwaysVisible,
            ..Default::default()
        });
        state.initialize_release_notice(true, RELEASE_NOTICE_VERSION);
        assert!(!state.expanded);
        let (w, h) = state.target_size();
        state.spring_w.set(w);
        state.spring_h.set(h);
        state.anim_w = w;
        state.anim_h = h;
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
        assert!(matches!(state.panel_view(), PanelView::Tab(_)));

        state.begin_expansion(false);
        for _ in 0..60 {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            state.step_animations();
            renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
            let _ = DwmFlush();
        }
        assert!(matches!(state.panel_view(), PanelView::ReleaseNotice));
        assert_eq!(state.expand_progress, 1.0);
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::DismissReleaseNotice));
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::ReleaseNoticeFeedback));
        assert!(!state.hit_regions.iter().any(|r| matches!(r.action, HitAction::SelectTab(_))));
        println!("Release notice rendered in {:?}", mode);
        if std::env::var_os("KAZE_INSPECT").is_some() {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        state.dismiss_release_notice(feedback);
        for _ in 0..60 {
            state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            state.step_animations();
            renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
            let _ = DwmFlush();
        }
        if feedback {
            assert!(matches!(state.panel_view(), PanelView::Settings(SettingsSection::Feedback)));
        } else {
            assert!(matches!(state.panel_view(), PanelView::Tab(TabId::Controls)));
        }
        assert!(!state.hit_regions.iter().any(|r| r.action == HitAction::DismissReleaseNotice));
    }
}


/// Native regression preview for adaptive reply cards, long replies and the
/// oldest-unread acknowledgement sequence. Uses only synthetic reports.
unsafe fn preview_feedback_replies(hwnd: HWND, renderer: &mut GlassRenderer, monitor: RECT, scale: f32) {
    use crate::config::AppearanceMode;
    use crate::state::FeedbackKind;
    use crate::sys::feedback::ReportReply;

    let moderate = [
        "Thanks for reporting the issue! We found that the developer reply was being clipped by a fixed-height field.",
        "The next build measures the full message, expands the card to fit, and lets you scroll through longer replies. Your saved report history will keep the full reply as well.",
        "If anything still feels wrong, even a small detail is useful. Thank you for taking the time to help improve Kaze!",
    ].join("\n\n");
    let very_long = format!(
        "{}\n{}\n\nFinal line of the long reply.",
        "A longer reply with multiple paragraphs and explicit line breaks.\n\n".repeat(19),
        "https://example.com/".to_string() + &"long-unbroken-path".repeat(14),
    );

    let width = 510.0;
    let short = renderer.feedback_text_layout("Thanks!", &renderer.font_body, width).unwrap();
    let measured = renderer.feedback_text_layout(&moderate, &renderer.font_body, width).unwrap();
    let long = renderer.feedback_text_layout(&very_long, &renderer.font_body, width).unwrap();
    let narrower = renderer.feedback_text_layout(&moderate, &renderer.font_body, width / 2.0).unwrap();
    let unbroken = renderer.feedback_text_layout(&"W".repeat(2000), &renderer.font_body, width).unwrap();
    assert!(measured.height > 54.0 && measured.height > short.height);
    assert!(long.height > measured.height && narrower.height > measured.height);
    assert!(unbroken.height > short.height);

    for mode in [AppearanceMode::LiquidGlass, AppearanceMode::OledBlack] {
        let mut state = AppState::new(AppConfig {
            appearance_mode: mode,
            visibility_mode: VisibilityMode::AlwaysVisible,
            ..Default::default()
        });
        for i in 1..=3 {
            state.feedback_store.record_sent(
                format!("0000-{i:04}"), "a".repeat(64), FeedbackKind::Bug,
                "Example feedback about the developer reply layout.", i,
            );
        }
        state.feedback_store.apply_replies(&[
            ReportReply { id: "0000-0001".into(), message: "Thanks again!".into(), replied_at: 300 },
            ReportReply { id: "0000-0002".into(), message: very_long.clone(), replied_at: 200 },
            ReportReply { id: "0000-0003".into(), message: moderate.clone(), replied_at: 100 },
        ]);
        state.begin_expansion(true);
        state.select_settings_section(SettingsSection::Feedback);
        for _ in 0..60 {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            state.step_animations();
            renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
            let _ = DwmFlush();
        }

        let key = state.feedback_store.unread_reply_report().unwrap().reply_key().unwrap();
        assert_eq!(state.feedback_store.unread_reply_report().unwrap().id, "0000-0003");
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::DismissFeedbackReply(key)));
        println!("Feedback reply rendered in {:?} unread", mode);
        hold_preview_frame();

        assert!(state.feedback_store.mark_reply_seen(key));
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
        let key = state.feedback_store.unread_reply_report().unwrap().reply_key().unwrap();
        assert_eq!(state.feedback_store.unread_reply_report().unwrap().id, "0000-0002");
        assert!(!state.hit_regions.iter().any(|r| r.action == HitAction::DismissFeedbackReply(key)));

        // The full long card can be scrolled, including the last line and Got it.
        let summary = renderer.feedback_text_layout(
            "Your report: Example feedback about the developer reply layout.",
            &renderer.font_small, width - 98.0,
        ).unwrap();
        let card_h = 42.0 + long.height + 12.0 + summary.height.max(26.0) + 14.0;
        let page_h = state.panel_size().1 - crate::theme::metrics::NAV_BAR_HEIGHT - 22.0 - 48.0;
        state.feedback_scroll_target = (card_h - page_h + 10.0).max(0.0);
        state.feedback_scroll_anim = state.feedback_scroll_target;
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
        let _ = DwmFlush();
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::DismissFeedbackReply(key)));
        assert!(state.feedback_store.mark_reply_seen(key));
        state.feedback_scroll_target = 0.0;
        state.feedback_scroll_anim = 0.0;
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();

        let key = state.feedback_store.unread_reply_report().unwrap().reply_key().unwrap();
        assert_eq!(state.feedback_store.unread_reply_report().unwrap().id, "0000-0001");
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::DismissFeedbackReply(key)));
        assert!(state.feedback_store.mark_reply_seen(key));
        assert!(!state.feedback_store.has_unread_reply());

        state.feedback_scroll_target = 318.0;
        state.feedback_scroll_anim = 318.0;
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
        let _ = DwmFlush();
        assert!(!state.hit_regions.iter().any(|r| matches!(r.action, HitAction::DismissFeedbackReply(_))));
        assert!(state.feedback_max_scroll > page_h);
        println!("Feedback reply rendered in {:?} history", mode);
        hold_preview_frame();

        state.feedback_scroll_target = state.feedback_max_scroll;
        state.feedback_scroll_anim = state.feedback_max_scroll;
        renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
        assert!(state.hit_regions.iter().any(|r| r.action == HitAction::ToggleSaveFeedbackReport(2)));
    }
}

fn hold_preview_frame() {
    if std::env::var_os("KAZE_INSPECT").is_some() {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }
}


/// Check the music card in both appearances and all three playback states.
unsafe fn preview_controls_player(hwnd: HWND, renderer: &mut GlassRenderer, monitor: RECT, scale: f32) {
    use crate::config::AppearanceMode;
    use crate::state::PanelView;

    for mode in [AppearanceMode::LiquidGlass, AppearanceMode::OledBlack] {
        let mut state = sample_player();
        state.config.appearance_mode = mode;
        state.appearance_oled_anim = if mode == AppearanceMode::OledBlack { 1.0 } else { 0.0 };
        state.lyrics_mode = false;
        state.live.media.app_id = "Media Player".into();
        state.live.media.artist = "Kaze Studio".into();
        state.live.media.can_seek = true;
        state.live.audio.device_name = "Speakers (Realtek Audio)".into();
        state.begin_expansion(false);
        for _ in 0..60 {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            state.last_tick = Instant::now() - Duration::from_secs_f32(1.0 / 60.0);
            state.step_animations();
            renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
            let _ = DwmFlush();
        }
        assert!(matches!(state.panel_view(), PanelView::Tab(TabId::Controls)));
        for playback in ["playing", "paused", "idle"] {
            if playback == "paused" {
                state.live.media.playing = false;
                state.live.media.title = "Evening Light — Extended edition with a longer track title".into();
            } else if playback == "idle" {
                state.live.media = Default::default();
            }
            renderer.render_and_present(hwnd, &mut state, monitor, scale).unwrap();
            let _ = DwmFlush();

            let transport: Vec<_> = state.hit_regions.iter().filter(|hit| {
                matches!(hit.action, HitAction::MediaPrev | HitAction::MediaPlayPause | HitAction::MediaNext)
            }).collect();
            assert_eq!(transport.len(), 3);
            let seek = state.hit_regions.iter().find(|hit| hit.action == HitAction::MediaSeekBar);
            assert_eq!(seek.is_some(), playback != "idle");
            assert_eq!(state.media_seek_rect.is_some(), playback != "idle");
            if let Some(seek) = seek {
                for hit in transport {
                    assert!(seek.rect.intersect(hit.rect).is_none());
                }
            }
            println!("Controls player rendered in {:?} {}", mode, playback);
            hold_preview_frame();
        }
    }
}
