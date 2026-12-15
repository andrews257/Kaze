use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::core::GUID;

const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

const FFT_LEN: usize = 1024;

/// Lock-free real-time 5-band spectrum + bass kick detector backed by WASAPI loopback capture.
pub struct AudioSpectrum {
    want_capture: AtomicBool,
    live_active: AtomicBool,
    bands: [AtomicU32; 5],
    kick: AtomicU32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SpectrumFrame {
    pub active: bool,
    pub bands: [f32; 5],
    pub kick: f32,
}

impl AudioSpectrum {
    pub fn new_idle() -> Arc<Self> {
        Arc::new(Self {
            want_capture: AtomicBool::new(false),
            live_active: AtomicBool::new(false),
            bands: [
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
            ],
            kick: AtomicU32::new(0.0f32.to_bits()),
        })
    }

    pub fn spawn() -> Arc<Self> {
        let shared = Self::new_idle();
        let bg = Arc::clone(&shared);
        let _ = std::thread::Builder::new()
            .name("athena-wasapi-spectrum".into())
            .spawn(move || run_capture_loop(&bg));
        shared
    }

    pub fn set_capture_enabled(&self, enabled: bool) {
        self.want_capture.store(enabled, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> SpectrumFrame {
        if !self.live_active.load(Ordering::Relaxed) {
            return SpectrumFrame::default();
        }
        SpectrumFrame {
            active: true,
            bands: [
                f32::from_bits(self.bands[0].load(Ordering::Relaxed)),
                f32::from_bits(self.bands[1].load(Ordering::Relaxed)),
                f32::from_bits(self.bands[2].load(Ordering::Relaxed)),
                f32::from_bits(self.bands[3].load(Ordering::Relaxed)),
                f32::from_bits(self.bands[4].load(Ordering::Relaxed)),
            ],
            kick: f32::from_bits(self.kick.load(Ordering::Relaxed)),
        }
    }

    fn store(&self, active: bool, bands: [f32; 5], kick: f32) {
        for (i, val) in bands.iter().enumerate() {
            self.bands[i].store(val.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        self.kick.store(kick.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.live_active.store(active, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    Pcm16,
}

#[derive(Clone, Copy)]
struct MixFormat {
    sample_rate: f32,
    channels: usize,
    block_align: usize,
    kind: SampleKind,
}

fn run_capture_loop(shared: &AudioSpectrum) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut analyzer = SpectrumAnalyzer::new();

        loop {
            if !shared.want_capture.load(Ordering::Relaxed) {
                shared.store(false, [0.0; 5], 0.0);
                analyzer.reset_state();
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }

            if !capture_session(shared, &mut analyzer) {
                shared.store(false, [0.0; 5], 0.0);
                std::thread::sleep(Duration::from_millis(180));
            }
        }
    }
}

unsafe fn default_render_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
    let pwstr = dev.GetId().ok()?;
    let id = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0.cast()));
    id
}

unsafe fn parse_mix_format(fmt_ptr: *const WAVEFORMATEX) -> Option<MixFormat> {
    if fmt_ptr.is_null() {
        return None;
    }
    let fmt = std::ptr::read_unaligned(fmt_ptr);
    let channels = (fmt.nChannels as usize).max(1);
    let sample_rate = (fmt.nSamplesPerSec as f32).max(8000.0);
    let block_align = (fmt.nBlockAlign as usize).max(channels * 2);

    let kind = if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT && fmt.wBitsPerSample == 32 {
        Some(SampleKind::Float32)
    } else if fmt.wFormatTag == WAVE_FORMAT_PCM && fmt.wBitsPerSample == 16 {
        Some(SampleKind::Pcm16)
    } else if fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 {
        let sub_guid = std::ptr::read_unaligned((fmt_ptr as *const u8).add(24) as *const GUID);
        if sub_guid == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && fmt.wBitsPerSample == 32 {
            Some(SampleKind::Float32)
        } else if sub_guid == KSDATAFORMAT_SUBTYPE_PCM && fmt.wBitsPerSample == 16 {
            Some(SampleKind::Pcm16)
        } else {
            None
        }
    } else {
        None
    }?;

    Some(MixFormat {
        sample_rate,
        channels,
        block_align,
        kind,
    })
}

unsafe fn capture_session(shared: &AudioSpectrum, analyzer: &mut SpectrumAnalyzer) -> bool {
    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    else {
        return false;
    };
    let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
        return false;
    };
    let active_dev_id = default_render_id(&enumerator);
    let Ok(client) = device.Activate::<IAudioClient>(CLSCTX_ALL, None) else {
        return false;
    };
    let Ok(fmt_ptr) = client.GetMixFormat() else {
        return false;
    };
    let parsed_fmt = parse_mix_format(fmt_ptr);
    let init_res = parsed_fmt.and_then(|mix| {
        // 50ms shared-mode loopback buffer to pair cleanly with ~20ms polling
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                500_000,
                0,
                fmt_ptr,
                None,
            )
            .ok()
            .map(|()| mix)
    });
    CoTaskMemFree(Some(fmt_ptr.cast()));

    let Some(mix) = init_res else {
        return false;
    };
    let Ok(capture) = client.GetService::<IAudioCaptureClient>() else {
        return false;
    };
    if client.Start().is_err() {
        return false;
    }

    analyzer.set_sample_rate(mix.sample_rate);
    let silent_flag = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
    let mut last_dev_check = Instant::now();

    loop {
        if !shared.want_capture.load(Ordering::Relaxed) {
            let _ = client.Stop();
            return true;
        }

        std::thread::sleep(Duration::from_millis(20));

        let mut got_audio = false;
        loop {
            let Ok(packet_len) = capture.GetNextPacketSize() else {
                let _ = client.Stop();
                return false;
            };
            if packet_len == 0 {
                break;
            }

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            if capture
                .GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None)
                .is_err()
            {
                let _ = client.Stop();
                return false;
            }

            let n = frames as usize;
            if n > 0 {
                if (flags & silent_flag) != 0 || data_ptr.is_null() {
                    analyzer.push_silence(n);
                } else {
                    analyzer.push_frames(data_ptr, n, mix);
                    got_audio = true;
                }
            }

            if capture.ReleaseBuffer(frames).is_err() {
                let _ = client.Stop();
                return false;
            }
        }

        let (bands, kick) = analyzer.compute(got_audio);
        shared.store(true, bands, kick);

        if last_dev_check.elapsed() >= Duration::from_millis(2000) {
            last_dev_check = Instant::now();
            if default_render_id(&enumerator) != active_dev_id {
                let _ = client.Stop();
                return false;
            }
        }
    }
}

/// Pure-Rust 1024-point Radix-2 FFT + continuous 5-band spectrum & bass-onset kick analyzer.
struct SpectrumAnalyzer {
    ring: [f32; FFT_LEN],
    write_pos: usize,
    hann: [f32; FFT_LEN],
    fft_re: [f32; FFT_LEN],
    fft_im: [f32; FFT_LEN],
    sample_rate: f32,
    agc_env: f32,
    bass_avg: f32,
    kick_env: f32,
    bands_out: [f32; 5],
}

// Continuous musical frequency edges in Hz:
// [Sub-bass & Kick | Bass | Mids & Vocals | Presence | Highs & Air]
const BAND_RANGES_HZ: [(f32, f32); 5] = [
    (35.0, 130.0),
    (130.0, 320.0),
    (320.0, 1200.0),
    (1200.0, 4000.0),
    (4000.0, 12000.0),
];

// Gentle spectral tilt compensation for natural 1/f roll-off in music
const BAND_TILT: [f32; 5] = [1.0, 1.15, 1.45, 2.0, 2.75];

impl SpectrumAnalyzer {
    fn new() -> Self {
        let mut hann = [0.0f32; FFT_LEN];
        let denom = (FFT_LEN - 1) as f32;
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / denom).cos());
        }
        Self {
            ring: [0.0; FFT_LEN],
            write_pos: 0,
            hann,
            fft_re: [0.0; FFT_LEN],
            fft_im: [0.0; FFT_LEN],
            sample_rate: 48_000.0,
            agc_env: 0.06,
            bass_avg: 0.0,
            kick_env: 0.0,
            bands_out: [0.0; 5],
        }
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
    }

    fn reset_state(&mut self) {
        self.ring.fill(0.0);
        self.write_pos = 0;
        self.agc_env = 0.06;
        self.bass_avg = 0.0;
        self.kick_env = 0.0;
        self.bands_out = [0.0; 5];
    }

    fn push_sample(&mut self, mono: f32) {
        self.ring[self.write_pos] = mono.clamp(-1.0, 1.0);
        self.write_pos = (self.write_pos + 1) % FFT_LEN;
    }

    fn push_silence(&mut self, count: usize) {
        let steps = count.min(FFT_LEN);
        for _ in 0..steps {
            self.push_sample(0.0);
        }
    }

    unsafe fn push_frames(&mut self, ptr: *const u8, frames: usize, mix: MixFormat) {
        let step = if frames > FFT_LEN {
            frames - FFT_LEN
        } else {
            0
        };
        let inv_ch = 1.0 / mix.channels as f32;

        for f in step..frames {
            let base = ptr.add(f * mix.block_align);
            let mut sum = 0.0f32;
            match mix.kind {
                SampleKind::Float32 => {
                    for ch in 0..mix.channels {
                        let b = std::ptr::read_unaligned(base.add(ch * 4) as *const [u8; 4]);
                        let s = f32::from_le_bytes(b);
                        if s.is_finite() {
                            sum += s;
                        }
                    }
                }
                SampleKind::Pcm16 => {
                    for ch in 0..mix.channels {
                        let b = std::ptr::read_unaligned(base.add(ch * 2) as *const [u8; 2]);
                        sum += i16::from_le_bytes(b) as f32 / 32768.0;
                    }
                }
            }
            self.push_sample(sum * inv_ch);
        }
    }

    fn run_fft(&mut self) {
        // Fill Hann-windowed real buffer and clear imaginary buffer
        let mut idx = self.write_pos;
        for i in 0..FFT_LEN {
            self.fft_re[i] = self.ring[idx] * self.hann[i];
            self.fft_im[i] = 0.0;
            idx += 1;
            if idx == FFT_LEN {
                idx = 0;
            }
        }

        // Bit-reversal permutation
        let mut j = 0usize;
        for i in 1..FFT_LEN {
            let mut bit = FFT_LEN >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                self.fft_re.swap(i, j);
            }
        }

        // Iterative Cooley-Tukey Radix-2 butterflies
        let mut half = 1usize;
        while half < FFT_LEN {
            let step = half << 1;
            let theta = -std::f32::consts::TAU / step as f32;
            let (w_step_im, w_step_re) = theta.sin_cos();

            for group in (0..FFT_LEN).step_by(step) {
                let mut w_re = 1.0f32;
                let mut w_im = 0.0f32;
                for pair in 0..half {
                    let i0 = group + pair;
                    let i1 = i0 + half;
                    let t_re = w_re * self.fft_re[i1] - w_im * self.fft_im[i1];
                    let t_im = w_re * self.fft_im[i1] + w_im * self.fft_re[i1];

                    self.fft_re[i1] = self.fft_re[i0] - t_re;
                    self.fft_im[i1] = self.fft_im[i0] - t_im;
                    self.fft_re[i0] += t_re;
                    self.fft_im[i0] += t_im;

                    let next_re = w_re * w_step_re - w_im * w_step_im;
                    w_im = w_re * w_step_im + w_im * w_step_re;
                    w_re = next_re;
                }
            }
            half = step;
        }
    }

    fn compute(&mut self, got_audio: bool) -> ([f32; 5], f32) {
        if !got_audio {
            for b in &mut self.bands_out {
                *b *= 0.80;
            }
            self.kick_env *= 0.78;
            self.bass_avg *= 0.90;
            return (self.bands_out, self.kick_env);
        }

        self.run_fft();

        let nyq_bins = FFT_LEN / 2;
        let hz_per_bin = self.sample_rate / FFT_LEN as f32;
        let norm_scale = 1.0 / (FFT_LEN as f32 * 0.25);

        let mut raw = [0.0f32; 5];
        let mut max_raw = 0.0f32;
        for (bi, &(f_lo, f_hi)) in BAND_RANGES_HZ.iter().enumerate() {
            let b0 = ((f_lo / hz_per_bin).floor() as usize).clamp(1, nyq_bins - 1);
            let b1 = ((f_hi / hz_per_bin).ceil() as usize).clamp(b0 + 1, nyq_bins);
            let mut sum_sq = 0.0f32;
            let mut peak_bin = 0.0f32;
            for k in b0..b1 {
                let re = self.fft_re[k];
                let im = self.fft_im[k];
                let mag = (re * re + im * im).sqrt() * norm_scale;
                sum_sq += mag * mag;
                if mag > peak_bin {
                    peak_bin = mag;
                }
            }
            let rms = (sum_sq / (b1 - b0) as f32).sqrt();
            // Blend bin peak + band RMS so both kick punch and tonal harmonics shine
            let val = (0.55 * rms + 0.45 * peak_bin) * BAND_TILT[bi];
            raw[bi] = val;
            if val > max_raw {
                max_raw = val;
            }
        }

        if max_raw < 0.0006 {
            for b in &mut self.bands_out {
                *b *= 0.78;
            }
            self.kick_env *= 0.78;
            self.bass_avg *= 0.90;
            return (self.bands_out, self.kick_env);
        }

        // Fast-attack, slow-release adaptive AGC so quiet and loud tracks both groove well
        if max_raw > self.agc_env {
            self.agc_env += (max_raw - self.agc_env) * 0.22;
        } else {
            self.agc_env = (self.agc_env * 0.992).max(0.015);
        }
        let norm_div = self.agc_env.max(0.015);

        for bi in 0..5 {
            let norm = (raw[bi] / norm_div).clamp(0.0, 1.35);
            let target = norm.powf(0.74).clamp(0.0, 1.0);
            let prev = self.bands_out[bi];
            if target > prev {
                self.bands_out[bi] = prev + (target - prev) * 0.65;
            } else {
                self.bands_out[bi] = prev + (target - prev) * 0.24;
            }
        }

        // Kick onset envelope: detects sudden low-end punches above running bass floor
        let bass_now = self.bands_out[0] * 0.65 + self.bands_out[1] * 0.35;
        let avg_rate = if bass_now > self.bass_avg { 0.08 } else { 0.04 };
        self.bass_avg += (bass_now - self.bass_avg) * avg_rate;
        let onset = ((bass_now - self.bass_avg * 0.88) * 2.8).clamp(0.0, 1.0);
        if onset > self.kick_env {
            self.kick_env = onset;
        } else {
            self.kick_env *= 0.85;
        }

        (self.bands_out, self.kick_env)
    }
}

#[cfg(test)]
mod tests {
    use super::{SpectrumAnalyzer, FFT_LEN};

    #[test]
    fn separates_bass_from_treble_sine() {
        let mut analyzer = SpectrumAnalyzer::new();
        analyzer.set_sample_rate(48_000.0);

        // Feed a strong 75 Hz bass sine wave
        for i in 0..FFT_LEN {
            let s = (std::f32::consts::TAU * 75.0 * i as f32 / 48_000.0).sin() * 0.5;
            analyzer.push_sample(s);
        }
        let (bass_bands, _) = analyzer.compute(true);
        assert!(
            bass_bands[0] > bass_bands[4] * 3.0 && bass_bands[0] > 0.5,
            "expected strong sub-bass response, got {bass_bands:?}"
        );

        // Feed a strong 6500 Hz treble sine wave
        analyzer.reset_state();
        for i in 0..FFT_LEN {
            let s = (std::f32::consts::TAU * 6500.0 * i as f32 / 48_000.0).sin() * 0.5;
            analyzer.push_sample(s);
        }
        let (treble_bands, _) = analyzer.compute(true);
        assert!(
            treble_bands[4] > treble_bands[0] * 3.0 && treble_bands[4] > 0.5,
            "expected strong treble response, got {treble_bands:?}"
        );
    }
}
