use std::sync::Arc;
use std::time::Instant;
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::core::Interface;

#[derive(Debug, Clone)]
pub struct DecodedThumb {
    pub width: u32,
    pub height: u32,
    /// Premultiplied 32bpp BGRA bytes (`width * height * 4`), preserving aspect ratio (up to 512px).
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct MediaState {
    pub active: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub art_key: String,
    pub art: Option<Arc<DecodedThumb>>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playback_rate: f64,
    pub sampled_at: Option<Instant>,
    pub timeline_updated_ticks: i64,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            active: false,
            playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            app_id: String::new(),
            art_key: String::new(),
            art: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            playback_rate: 1.0,
            sampled_at: None,
            timeline_updated_ticks: 0,
        }
    }
}

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

struct SessionEvents {
    session: GlobalSystemMediaTransportControlsSession,
    timeline_token: Option<EventRegistrationToken>,
    playback_token: Option<EventRegistrationToken>,
    media_token: Option<EventRegistrationToken>,
}

impl SessionEvents {
    fn attach(session: GlobalSystemMediaTransportControlsSession, wake: &WakeCallback) -> Self {
        let w1 = Arc::clone(wake);
        let timeline_token = session
            .TimelinePropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                TimelinePropertiesChangedEventArgs,
            >::new(move |_, _| {
                w1();
                Ok(())
            }))
            .ok();

        let w2 = Arc::clone(wake);
        let playback_token = session
            .PlaybackInfoChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                PlaybackInfoChangedEventArgs,
            >::new(move |_, _| {
                w2();
                Ok(())
            }))
            .ok();

        let w3 = Arc::clone(wake);
        let media_token = session
            .MediaPropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                MediaPropertiesChangedEventArgs,
            >::new(move |_, _| {
                w3();
                Ok(())
            }))
            .ok();

        Self {
            session,
            timeline_token,
            playback_token,
            media_token,
        }
    }
}

impl Drop for SessionEvents {
    fn drop(&mut self) {
        if let Some(tok) = self.timeline_token.take() {
            let _ = self.session.RemoveTimelinePropertiesChanged(tok);
        }
        if let Some(tok) = self.playback_token.take() {
            let _ = self.session.RemovePlaybackInfoChanged(tok);
        }
        if let Some(tok) = self.media_token.take() {
            let _ = self.session.RemoveMediaPropertiesChanged(tok);
        }
    }
}

pub struct MediaController {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    manager_session_token: Option<EventRegistrationToken>,
    session_events: Option<SessionEvents>,
    wake_cb: Option<WakeCallback>,
    last_art_key: String,
    cached_art: Option<Arc<DecodedThumb>>,
    art_retry_count: u8,
}

impl Drop for MediaController {
    fn drop(&mut self) {
        self.session_events = None;
        if let (Some(mgr), Some(tok)) = (&self.manager, self.manager_session_token.take()) {
            let _ = mgr.RemoveCurrentSessionChanged(tok);
        }
    }
}

impl MediaController {
    pub fn new(wake_cb: Option<WakeCallback>) -> Self {
        let mut ctrl = Self {
            manager: None,
            manager_session_token: None,
            session_events: None,
            wake_cb,
            last_art_key: String::new(),
            cached_art: None,
            art_retry_count: 0,
        };
        let _ = ctrl.ensure_manager();
        ctrl
    }

    fn ensure_manager(&mut self) -> Option<&GlobalSystemMediaTransportControlsSessionManager> {
        if self.manager.is_none() {
            self.manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()
                .and_then(|op| op.get().ok());
            if let (Some(mgr), Some(wake)) = (&self.manager, &self.wake_cb) {
                let w = Arc::clone(wake);
                self.manager_session_token = mgr
                    .CurrentSessionChanged(&TypedEventHandler::<
                        GlobalSystemMediaTransportControlsSessionManager,
                        CurrentSessionChangedEventArgs,
                    >::new(move |_, _| {
                        w();
                        Ok(())
                    }))
                    .ok();
            }
        }
        self.manager.as_ref()
    }

    fn sync_session_events(&mut self, session: &GlobalSystemMediaTransportControlsSession) {
        let Some(wake) = &self.wake_cb else {
            return;
        };
        let same = self
            .session_events
            .as_ref()
            .is_some_and(|se| se.session.as_raw() == session.as_raw());
        if !same {
            self.session_events = Some(SessionEvents::attach(session.clone(), wake));
        }
    }

    pub fn poll(&mut self) -> MediaState {
        if self.ensure_manager().is_none() {
            self.clear_art();
            return MediaState::default();
        }

        let Ok(session) = self.manager.as_ref().unwrap().GetCurrentSession() else {
            self.session_events = None;
            self.clear_art();
            return MediaState::default();
        };
        self.sync_session_events(&session);

        let app_id = session
            .SourceAppUserModelId()
            .map(|h| simplify_app_name(&h.to_string_lossy()))
            .unwrap_or_default();

        let (playing, playback_rate) = session
            .GetPlaybackInfo()
            .map(|info| {
                let is_playing = info
                    .PlaybackStatus()
                    .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                    .unwrap_or(false);
                let rate = info
                    .PlaybackRate()
                    .ok()
                    .and_then(|r| r.GetDouble().ok())
                    .filter(|r| r.is_finite() && *r > 0.05 && *r <= 8.0)
                    .unwrap_or(1.0);
                (is_playing, rate)
            })
            .unwrap_or((false, 1.0));

        let (position_secs, duration_secs, sampled_at, timeline_updated_ticks) = session
            .GetTimelineProperties()
            .map(|tl| {
                let start = tl.StartTime().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let pos = tl.Position().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let end = tl.EndTime().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let dur = (end - start).max(0.0);
                let mut rel_pos = (pos - start).max(0.0);
                let mut updated_ticks = 0i64;
                // Sample monotonic Instant immediately alongside FILETIME so downstream IPC work
                // cannot skew the timeline anchor.
                let now_instant = Instant::now();

                if playing {
                    if let Ok(updated) = tl.LastUpdatedTime() {
                        updated_ticks = updated.UniversalTime;
                        if updated.UniversalTime > 0 {
                            let ft = unsafe { GetSystemTimeAsFileTime() };
                            let now_100ns =
                                ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as u32 as i64);
                            let age = (now_100ns - updated.UniversalTime) as f64 / 10_000_000.0;
                            if (-0.15..=1800.0).contains(&age) {
                                rel_pos += age.max(0.0) * playback_rate;
                            }
                        }
                    }
                }
                if dur > 0.5 {
                    rel_pos = rel_pos.min(dur);
                }
                (rel_pos, dur, Some(now_instant), updated_ticks)
            })
            .unwrap_or((0.0, 0.0, Some(Instant::now()), 0));

        let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
            return MediaState::default();
        };
        let Ok(props) = props_op.get() else {
            return MediaState::default();
        };

        let title = props
            .Title()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let artist = props
            .Artist()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let album = props
            .AlbumTitle()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();

        if title.trim().is_empty() && artist.trim().is_empty() {
            self.clear_art();
            return MediaState::default();
        }

        let art_key = format!("{}|{}|{}", title, artist, app_id);
        if art_key != self.last_art_key {
            self.last_art_key = art_key.clone();
            self.cached_art = None;
            self.art_retry_count = 0;
        }

        // Apple Music & Spotify often populate Title slightly before Thumbnail is ready;
        // retry decoding if cached_art is still None. (`sampled_at` was captured before this
        // so any decode duration on track change is compensated automatically.)
        if self.cached_art.is_none() && self.art_retry_count < 20 {
            self.art_retry_count += 1;
            self.cached_art = props
                .Thumbnail()
                .ok()
                .and_then(|t| decode_thumbnail(&t))
                .map(Arc::new);
        }

        MediaState {
            active: true,
            playing,
            title,
            artist,
            album,
            app_id,
            art_key,
            art: self.cached_art.clone(),
            position_secs,
            duration_secs,
            playback_rate,
            sampled_at,
            timeline_updated_ticks,
        }
    }

    fn clear_art(&mut self) {
        self.last_art_key.clear();
        self.cached_art = None;
        self.art_retry_count = 0;
    }

    pub fn toggle_play_pause(&mut self) {
        if let Some(mgr) = self.ensure_manager() {
            if let Ok(session) = mgr.GetCurrentSession() {
                if let Ok(op) = session.TryTogglePlayPauseAsync() {
                    let _ = op.get();
                }
            }
        }
    }

    pub fn next_track(&mut self) {
        if let Some(mgr) = self.ensure_manager() {
            if let Ok(session) = mgr.GetCurrentSession() {
                if let Ok(op) = session.TrySkipNextAsync() {
                    let _ = op.get();
                }
            }
        }
    }

    pub fn previous_track(&mut self) {
        if let Some(mgr) = self.ensure_manager() {
            if let Ok(session) = mgr.GetCurrentSession() {
                if let Ok(op) = session.TrySkipPreviousAsync() {
                    let _ = op.get();
                }
            }
        }
    }
}

fn simplify_app_name(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("spotify") {
        "Spotify".to_string()
    } else if lower.contains("applemusic") || lower.contains("appleinc.applemusic") {
        "Apple Music".to_string()
    } else if lower.contains("chrome") {
        "Chrome".to_string()
    } else if lower.contains("msedge") {
        "Edge".to_string()
    } else if lower.contains("firefox") {
        "Firefox".to_string()
    } else if lower.contains("opera") {
        "Opera".to_string()
    } else if lower.contains("brave") {
        "Brave".to_string()
    } else if lower.contains("vivaldi") {
        "Vivaldi".to_string()
    } else if lower.contains("arc") && lower.contains("browser") {
        "Arc".to_string()
    } else {
        raw.split('!')
            .next()
            .unwrap_or(raw)
            .trim_end_matches(".exe")
            .to_string()
    }
}

fn read_stream_bytes(stream: &windows::Storage::Streams::IRandomAccessStreamWithContentType) -> Option<Vec<u8>> {
    let _ = stream.Seek(0);
    let reported_size = stream.Size().ok().unwrap_or(0);
    let mut bytes = Vec::new();

    if reported_size > 0 && reported_size <= 4 * 1024 * 1024 {
        let cap = reported_size as u32;
        if let Ok(buf) = Buffer::Create(cap) {
            if let Ok(op) = stream.ReadAsync(&buf, cap, InputStreamOptions::None) {
                if let Ok(filled) = op.get() {
                    let len = filled.Length().unwrap_or(0);
                    if len > 0 {
                        if let Ok(reader) = DataReader::FromBuffer(&filled) {
                            let mut tmp = vec![0u8; len as usize];
                            if reader.ReadBytes(&mut tmp).is_ok() {
                                return Some(tmp);
                            }
                        }
                    }
                }
            }
        }
    }

    // Fallback chunked read when Size() == 0 or Buffer read didn't return data
    let _ = stream.Seek(0);
    let chunk_size = 65536u32;
    for _ in 0..64 {
        let Ok(buf) = Buffer::Create(chunk_size) else {
            break;
        };
        let Ok(op) = stream.ReadAsync(&buf, chunk_size, InputStreamOptions::None) else {
            break;
        };
        let Ok(filled) = op.get() else {
            break;
        };
        let len = filled.Length().unwrap_or(0);
        if len == 0 {
            break;
        }
        if let Ok(reader) = DataReader::FromBuffer(&filled) {
            let mut tmp = vec![0u8; len as usize];
            if reader.ReadBytes(&mut tmp).is_ok() {
                bytes.extend_from_slice(&tmp);
            } else {
                break;
            }
        } else {
            break;
        }
    }

    if bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}

fn decode_thumbnail(
    thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
) -> Option<DecodedThumb> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let bytes = read_stream_bytes(&stream)?;

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wic_stream = factory.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(&bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(
                &wic_stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
        if orig_w == 0 || orig_h == 0 {
            return None;
        }

        let max_dim = 512u32;
        let (target_w, target_h) = if orig_w <= max_dim && orig_h <= max_dim {
            (orig_w, orig_h)
        } else {
            let scale = max_dim as f32 / orig_w.max(orig_h) as f32;
            (
                ((orig_w as f32 * scale).round() as u32).max(1),
                ((orig_h as f32 * scale).round() as u32).max(1),
            )
        };

        let converter = factory.CreateFormatConverter().ok()?;
        if target_w == orig_w && target_h == orig_h {
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
        } else {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, target_w, target_h, WICBitmapInterpolationModeFant)
                .ok()?;
            converter
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
        }

        let stride = target_w * 4;
        let mut bgra = vec![0u8; (stride * target_h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;

        Some(DecodedThumb {
            width: target_w,
            height: target_h,
            bgra,
        })
    }
}
