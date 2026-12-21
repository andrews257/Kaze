use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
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
    pub art_rev: u64,
    pub art: Option<Arc<DecodedThumb>>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub playback_rate: f64,
    pub can_seek: bool,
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
            art_rev: 0,
            art: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            playback_rate: 1.0,
            can_seek: false,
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
    fn attach(
        session: GlobalSystemMediaTransportControlsSession,
        wake: &WakeCallback,
        media_props_dirty: &Arc<AtomicBool>,
    ) -> Self {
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
        let dirty3 = Arc::clone(media_props_dirty);
        let media_token = session
            .MediaPropertiesChanged(&TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                MediaPropertiesChangedEventArgs,
            >::new(move |_, _| {
                dirty3.store(true, Ordering::Relaxed);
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

struct ArtCache {
    last_art_key: String,
    last_album: String,
    prev_album: String,
    prev_track_art_hash: Option<u64>,
    cached_art: Option<Arc<DecodedThumb>>,
    cached_art_hash: Option<u64>,
    art_rev: u64,
    art_key_changed_at: Instant,
    last_probe_at: Option<Instant>,
    cleared_at: Option<Instant>,
}

impl ArtCache {
    fn new(now: Instant) -> Self {
        Self {
            last_art_key: String::new(),
            last_album: String::new(),
            prev_album: String::new(),
            prev_track_art_hash: None,
            cached_art: None,
            cached_art_hash: None,
            art_rev: 0,
            art_key_changed_at: now,
            last_probe_at: None,
            cleared_at: None,
        }
    }

    fn clear(&mut self, now: Instant) {
        if !self.last_art_key.is_empty() {
            if let Some(h) = self.cached_art_hash.take() {
                self.prev_track_art_hash = Some(h);
            }
            self.prev_album = std::mem::take(&mut self.last_album);
            self.cleared_at = Some(now);
        } else if self
            .cleared_at
            .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_secs(3))
        {
            self.prev_track_art_hash = None;
            self.prev_album.clear();
        }
        if self.cached_art.take().is_some() {
            self.art_rev = self.art_rev.wrapping_add(1);
        }
        self.cached_art_hash = None;
        self.last_art_key.clear();
        self.last_album.clear();
        self.last_probe_at = None;
    }

    fn same_album(&self) -> bool {
        !self.last_album.is_empty()
            && !self.prev_album.is_empty()
            && self.last_album.eq_ignore_ascii_case(&self.prev_album)
    }

    fn on_track(&mut self, art_key: &str, album: &str, now: Instant) -> bool {
        if art_key != self.last_art_key {
            if !self.last_album.is_empty() {
                self.prev_album = std::mem::take(&mut self.last_album);
            }
            self.cleared_at = None;
            self.last_album = album.to_string();
            self.last_art_key = art_key.to_string();
            if let Some(h) = self.cached_art_hash.take() {
                self.prev_track_art_hash = Some(h);
            }
            if self.cached_art.take().is_some() {
                self.art_rev = self.art_rev.wrapping_add(1);
            }
            self.art_key_changed_at = now;
            self.last_probe_at = None;
            true
        } else {
            if self.last_album.is_empty() && !album.is_empty() {
                self.last_album = album.to_string();
            }
            false
        }
    }

    fn should_probe(&self, props_dirty: bool, now: Instant) -> bool {
        if props_dirty || self.last_probe_at.is_none() {
            return true;
        }
        let since_change = now.saturating_duration_since(self.art_key_changed_at);
        let since_probe = now.saturating_duration_since(self.last_probe_at.unwrap());
        if self.cached_art.is_none() {
            if since_change < Duration::from_secs(3) {
                since_probe >= Duration::from_millis(250)
            } else {
                since_probe >= Duration::from_millis(1500)
            }
        } else if since_change < Duration::from_secs(4) {
            if self.cached_art_hash == self.prev_track_art_hash && !self.same_album() {
                since_probe >= Duration::from_millis(300)
            } else {
                since_probe >= Duration::from_millis(450)
            }
        } else {
            false
        }
    }

    fn apply_bytes<F>(&mut self, bytes: Option<&[u8]>, now: Instant, decode: F)
    where
        F: FnOnce(&[u8]) -> Option<DecodedThumb>,
    {
        self.last_probe_at = Some(now);
        let Some(bytes) = bytes else {
            return;
        };
        if bytes.is_empty() {
            return;
        }
        let new_hash = hash_bytes(bytes);
        if Some(new_hash) == self.cached_art_hash {
            return;
        }

        // Apple Music often updates Title/Artist slightly before swapping SMTC Thumbnail.
        // If the first stream on a new track matches the previous track's artwork on a different
        // album, hold briefly instead of locking in the previous song's cover.
        let since_change = now.saturating_duration_since(self.art_key_changed_at);
        if self.cached_art.is_none()
            && Some(new_hash) == self.prev_track_art_hash
            && !self.same_album()
            && since_change < Duration::from_millis(1500)
        {
            return;
        }

        let Some(decoded) = decode(bytes) else {
            return;
        };
        self.cached_art = Some(Arc::new(decoded));
        self.cached_art_hash = Some(new_hash);
        self.art_rev = self.art_rev.wrapping_add(1);
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

pub struct MediaController {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    manager_session_token: Option<EventRegistrationToken>,
    session_events: Option<SessionEvents>,
    wake_cb: Option<WakeCallback>,
    media_props_dirty: Arc<AtomicBool>,
    art_cache: ArtCache,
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
            media_props_dirty: Arc::new(AtomicBool::new(true)),
            art_cache: ArtCache::new(Instant::now()),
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
            self.media_props_dirty.store(true, Ordering::Relaxed);
            self.session_events = Some(SessionEvents::attach(
                session.clone(),
                wake,
                &self.media_props_dirty,
            ));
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

        let (playing, playback_rate, can_seek) = session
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
                let seekable = info
                    .Controls()
                    .and_then(|c| c.IsPlaybackPositionEnabled())
                    .unwrap_or(false);
                (is_playing, rate, seekable)
            })
            .unwrap_or((false, 1.0, false));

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
        let now = Instant::now();
        let track_changed = self.art_cache.on_track(&art_key, &album, now);
        let props_dirty = self.media_props_dirty.swap(false, Ordering::Relaxed) || track_changed;

        // Apple Music & Spotify often populate Title slightly before Thumbnail is ready, or fire
        // a follow-up MediaPropertiesChanged once the real artwork replaces the previous track's
        // thumbnail. Re-check on MediaPropertiesChanged and during the post-change settle window
        // (and keep probing slowly if art is still missing) while skipping WIC decode via byte hash.
        if self.art_cache.should_probe(props_dirty, now) {
            let bytes = props
                .Thumbnail()
                .ok()
                .and_then(|t| read_thumbnail_bytes(&t));
            self.art_cache
                .apply_bytes(bytes.as_deref(), now, decode_thumbnail_bytes);
        }

        MediaState {
            active: true,
            playing,
            title,
            artist,
            album,
            app_id,
            art_key,
            art_rev: self.art_cache.art_rev,
            art: self.art_cache.cached_art.clone(),
            position_secs,
            duration_secs,
            playback_rate,
            can_seek,
            sampled_at,
            timeline_updated_ticks,
        }
    }

    fn clear_art(&mut self) {
        self.art_cache.clear(Instant::now());
        self.media_props_dirty.store(true, Ordering::Relaxed);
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

    pub fn seek_to(&mut self, secs: f64) -> bool {
        if !secs.is_finite() {
            return false;
        }
        let Some(mgr) = self.ensure_manager() else {
            return false;
        };
        let Ok(session) = mgr.GetCurrentSession() else {
            return false;
        };
        let (start_ticks, end_ticks) = session
            .GetTimelineProperties()
            .map(|tl| {
                let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                (start, end)
            })
            .unwrap_or((0, 0));
        let Some(target_ticks) = secs_to_smtc_ticks(secs, start_ticks, end_ticks) else {
            return false;
        };
        session
            .TryChangePlaybackPositionAsync(target_ticks)
            .ok()
            .and_then(|op| op.get().ok())
            .unwrap_or(false)
    }
}

fn secs_to_smtc_ticks(secs: f64, start_ticks: i64, end_ticks: i64) -> Option<i64> {
    if !secs.is_finite() {
        return None;
    }
    let clamped_secs = secs.max(0.0);
    let offset = (clamped_secs * 10_000_000.0).round() as i64;
    let mut target = start_ticks.saturating_add(offset);
    if end_ticks > start_ticks {
        target = target.clamp(start_ticks, end_ticks);
    }
    Some(target)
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
    let reported_size = stream.Size().ok().unwrap_or(0) as usize;
    let max_bytes = 8 * 1024 * 1024usize;
    let mut bytes = Vec::with_capacity(reported_size.min(max_bytes));

    let chunk_size = 65536u32;
    let Ok(buf) = Buffer::Create(chunk_size) else {
        return None;
    };

    while bytes.len() < max_bytes {
        let _ = buf.SetLength(0);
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
        let Ok(reader) = DataReader::FromBuffer(&filled) else {
            break;
        };
        let mut tmp = vec![0u8; len as usize];
        if reader.ReadBytes(&mut tmp).is_err() {
            break;
        }
        bytes.extend_from_slice(&tmp);
        if reported_size > 0 && bytes.len() >= reported_size {
            break;
        }
    }

    if bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}

fn read_thumbnail_bytes(
    thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
) -> Option<Vec<u8>> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    read_stream_bytes(&stream)
}

fn decode_thumbnail_bytes(bytes: &[u8]) -> Option<DecodedThumb> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wic_stream = factory.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(bytes).ok()?;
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

#[cfg(test)]
mod tests {
    use super::{ArtCache, DecodedThumb};
    use std::time::{Duration, Instant};

    fn fake_decode(bytes: &[u8]) -> Option<DecodedThumb> {
        Some(DecodedThumb {
            width: 1,
            height: 1,
            bgra: vec![bytes[0], 0, 0, 255],
        })
    }

    #[test]
    fn holds_stale_previous_track_art_and_updates_on_late_or_replaced_thumbnail() {
        let t0 = Instant::now();
        let mut cache = ArtCache::new(t0);

        // Track 1 starts with no thumbnail yet, then receives cover 1 after >3s (past 20 rapid polls)
        assert!(cache.on_track("Song1|Artist|Apple Music", "Album A", t0));
        assert!(cache.should_probe(true, t0));
        cache.apply_bytes(None, t0, fake_decode);
        assert!(cache.cached_art.is_none());

        let t_late = t0 + Duration::from_secs(5);
        assert!(cache.should_probe(false, t_late));
        cache.apply_bytes(Some(b"cover-1"), t_late, fake_decode);
        assert_eq!(cache.cached_art.as_ref().unwrap().bgra[0], b'c');
        let rev1 = cache.art_rev;

        // Skip to Track 2 (different album) while SMTC still exposes Track 1's stale bytes
        let t1 = t_late + Duration::from_millis(100);
        assert!(cache.on_track("Song2|Artist|Apple Music", "Album B", t1));
        assert!(cache.cached_art.is_none());
        cache.apply_bytes(Some(b"cover-1"), t1, fake_decode);
        // Stale cover-1 is NOT locked onto Track 2
        assert!(cache.cached_art.is_none());

        // 300ms later Apple Music swaps Thumbnail to cover-2 -> decoded immediately & art_rev bumps
        let t2 = t1 + Duration::from_millis(300);
        assert!(cache.should_probe(false, t2));
        cache.apply_bytes(Some(b"cover-2-new"), t2, fake_decode);
        assert!(cache.cached_art.is_some());
        assert_ne!(cache.art_rev, rev1);
        let rev2 = cache.art_rev;

        // Even if Track 2 temporarily held some art and MediaPropertiesChanged delivers updated art,
        // should_probe(true, ...) re-checks and bumps art_rev
        let t3 = t2 + Duration::from_millis(600);
        assert!(cache.should_probe(true, t3));
        cache.apply_bytes(Some(b"final-cover-2"), t3, fake_decode);
        assert_eq!(cache.cached_art.as_ref().unwrap().bgra[0], b'f');
        assert_ne!(cache.art_rev, rev2);

        // Same album Track 3 reuses matching art immediately with 0ms hold
        let t4 = t3 + Duration::from_millis(200);
        assert!(cache.on_track("Song3|Artist|Apple Music", "Album B", t4));
        cache.apply_bytes(Some(b"final-cover-2"), t4, fake_decode);
        assert_eq!(cache.cached_art.as_ref().unwrap().bgra[0], b'f');
    }

    #[test]
    fn secs_to_smtc_ticks_clamps_and_applies_start_offset() {
        use super::secs_to_smtc_ticks;
        assert_eq!(secs_to_smtc_ticks(f64::NAN, 0, 100), None);
        assert_eq!(secs_to_smtc_ticks(-5.0, 10_000_000, 1_000_000_000), Some(10_000_000));
        assert_eq!(secs_to_smtc_ticks(12.5, 0, 1_000_000_000), Some(125_000_000));
        assert_eq!(
            secs_to_smtc_ticks(10.0, 50_000_000, 200_000_000),
            Some(150_000_000)
        );
        assert_eq!(
            secs_to_smtc_ticks(999.0, 50_000_000, 200_000_000),
            Some(200_000_000)
        );
    }
}
