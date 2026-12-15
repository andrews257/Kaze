use std::sync::Arc;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

#[derive(Debug, Clone)]
pub struct DecodedThumb {
    pub width: u32,
    pub height: u32,
    /// Premultiplied 32bpp BGRA bytes (`width * height * 4`), capped <= 96x96 (~36 KB).
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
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
}

pub struct MediaController {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    last_art_key: String,
    cached_art: Option<Arc<DecodedThumb>>,
    art_retry_count: u8,
}

impl MediaController {
    pub fn new() -> Self {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()
            .and_then(|op| op.get().ok());
        Self {
            manager,
            last_art_key: String::new(),
            cached_art: None,
            art_retry_count: 0,
        }
    }

    fn ensure_manager(&mut self) -> Option<&GlobalSystemMediaTransportControlsSessionManager> {
        if self.manager.is_none() {
            self.manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()
                .and_then(|op| op.get().ok());
        }
        self.manager.as_ref()
    }

    pub fn poll(&mut self) -> MediaState {
        let Some(mgr) = self.ensure_manager() else {
            self.clear_art();
            return MediaState::default();
        };

        let Ok(session) = mgr.GetCurrentSession() else {
            self.clear_art();
            return MediaState::default();
        };

        let app_id = session
            .SourceAppUserModelId()
            .map(|h| simplify_app_name(&h.to_string_lossy()))
            .unwrap_or_default();

        let playing = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        let (position_secs, duration_secs) = session
            .GetTimelineProperties()
            .map(|tl| {
                let start = tl.StartTime().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let pos = tl.Position().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let end = tl.EndTime().map(|t| (t.Duration as f64) / 10_000_000.0).unwrap_or(0.0);
                let dur = (end - start).max(0.0);
                let mut rel_pos = (pos - start).max(0.0);

                if playing {
                    if let Ok(updated) = tl.LastUpdatedTime() {
                        if updated.UniversalTime > 0 {
                            let ft = unsafe { GetSystemTimeAsFileTime() };
                            let now_100ns =
                                ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as u32 as i64);
                            let age = (now_100ns - updated.UniversalTime) as f64 / 10_000_000.0;
                            if (0.0..=1800.0).contains(&age) {
                                rel_pos += age;
                            }
                        }
                    }
                }
                if dur > 0.5 {
                    rel_pos = rel_pos.min(dur);
                }
                (rel_pos, dur)
            })
            .unwrap_or((0.0, 0.0));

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
        // retry decoding if cached_art is still None.
        if self.cached_art.is_none() && self.art_retry_count < 20 {
            self.art_retry_count += 1;
            self.cached_art = props
                .Thumbnail()
                .ok()
                .and_then(|t| decode_thumbnail_96(&t))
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
    } else if lower.contains("msedge") || lower.contains("edge") {
        "Edge".to_string()
    } else if lower.contains("firefox") {
        "Firefox".to_string()
    } else if lower.contains("opera") {
        "Opera".to_string()
    } else if lower.contains("brave") {
        "Brave".to_string()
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

fn decode_thumbnail_96(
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

        let target_size = 96u32;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, target_size, target_size, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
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

        let stride = target_size * 4;
        let mut bgra = vec![0u8; (stride * target_size) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;

        Some(DecodedThumb {
            width: target_size,
            height: target_size,
            bgra,
        })
    }
}
