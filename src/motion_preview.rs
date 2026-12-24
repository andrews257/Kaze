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
