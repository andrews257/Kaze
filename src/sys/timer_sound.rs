use std::ffi::c_void;
use std::sync::OnceLock;

const SAMPLE_RATE: u32 = 44_100;
const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_MEMORY: u32 = 0x0004;

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut c_void, fdw_sound: u32) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusSoundKind {
    BreakStart,
    BreakEnd,
    SessionComplete,
}

static BREAK_START_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static BREAK_END_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static SESSION_COMPLETE_WAV: OnceLock<Vec<u8>> = OnceLock::new();

/// Plays a clean, synthesized harmonic chime asynchronously without touching disk.
pub fn play_focus_sound(kind: FocusSoundKind) {
    let wav: &[u8] = match kind {
        FocusSoundKind::BreakStart => BREAK_START_WAV.get_or_init(build_break_start_wav),
        FocusSoundKind::BreakEnd => BREAK_END_WAV.get_or_init(build_break_end_wav),
        FocusSoundKind::SessionComplete => {
            SESSION_COMPLETE_WAV.get_or_init(build_session_complete_wav)
        }
    };
    unsafe {
        let _ = PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

struct ToneNote {
    freq_hz: f32,
    start_s: f32,
    dur_s: f32,
    gain: f32,
    decay: f32,
    overtone_2: f32,
    overtone_3: f32,
}

fn build_break_start_wav() -> Vec<u8> {
    // Calm descending warm two-note glass chime (G5 -> E5)
    synthesize_wav(
        1.05,
        &[
            ToneNote {
                freq_hz: 783.99, // G5
                start_s: 0.0,
                dur_s: 0.65,
                gain: 0.24,
                decay: 4.8,
                overtone_2: 0.14,
                overtone_3: 0.03,
            },
            ToneNote {
                freq_hz: 659.25, // E5
                start_s: 0.16,
                dur_s: 0.85,
                gain: 0.26,
                decay: 3.9,
                overtone_2: 0.12,
                overtone_3: 0.025,
            },
        ],
    )
}

fn build_break_end_wav() -> Vec<u8> {
    // Crisp ascending two-note wake cue (E5 -> A5)
    synthesize_wav(
        0.92,
        &[
            ToneNote {
                freq_hz: 659.25, // E5
                start_s: 0.0,
                dur_s: 0.48,
                gain: 0.22,
                decay: 5.5,
                overtone_2: 0.18,
                overtone_3: 0.04,
            },
            ToneNote {
                freq_hz: 880.00, // A5
                start_s: 0.13,
                dur_s: 0.76,
                gain: 0.27,
                decay: 4.1,
                overtone_2: 0.16,
                overtone_3: 0.035,
            },
        ],
    )
}

fn build_session_complete_wav() -> Vec<u8> {
    // Warm, rewarding ascending arpeggio chord (C5 -> E5 -> G5 -> C6)
    synthesize_wav(
        1.75,
        &[
            ToneNote {
                freq_hz: 523.25, // C5
                start_s: 0.0,
                dur_s: 1.20,
                gain: 0.20,
                decay: 3.2,
                overtone_2: 0.14,
                overtone_3: 0.03,
            },
            ToneNote {
                freq_hz: 659.25, // E5
                start_s: 0.10,
                dur_s: 1.25,
                gain: 0.20,
                decay: 3.1,
                overtone_2: 0.14,
                overtone_3: 0.03,
            },
            ToneNote {
                freq_hz: 783.99, // G5
                start_s: 0.20,
                dur_s: 1.30,
                gain: 0.21,
                decay: 3.0,
                overtone_2: 0.15,
                overtone_3: 0.03,
            },
            ToneNote {
                freq_hz: 1046.50, // C6
                start_s: 0.30,
                dur_s: 1.40,
                gain: 0.23,
                decay: 2.8,
                overtone_2: 0.10,
                overtone_3: 0.02,
            },
        ],
    )
}

fn synthesize_wav(total_secs: f32, notes: &[ToneNote]) -> Vec<u8> {
    let total_samples = (total_secs * SAMPLE_RATE as f32).ceil() as usize;
    let data_bytes = (total_samples * 2) as u32;
    let file_size = 36u32 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);

    // RIFF WAVE header (PCM 16-bit mono, 44.1 kHz)
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    let tau = std::f32::consts::TAU;
    for i in 0..total_samples {
        let t_global = i as f32 / SAMPLE_RATE as f32;
        let mut mix = 0.0f32;
        for note in notes {
            let t = t_global - note.start_s;
            if t < 0.0 || t > note.dur_s {
                continue;
            }
            // Smooth 10ms attack prevents any click, exponential decay feels bell-like.
            let attack = (t / 0.010).clamp(0.0, 1.0);
            let attack = attack * attack * (3.0 - 2.0 * attack);
            let release = ((note.dur_s - t) / 0.045).clamp(0.0, 1.0);
            let env = attack * release * (-t * note.decay).exp();

            let base = (tau * note.freq_hz * t).sin();
            let h2 = (tau * note.freq_hz * 2.0 * t).sin() * (-t * (note.decay + 2.2)).exp();
            let h3 = (tau * note.freq_hz * 3.0 * t).sin() * (-t * (note.decay + 4.5)).exp();
            mix += note.gain * env * (base + note.overtone_2 * h2 + note.overtone_3 * h3);
        }
        // Soft tanh limiter keeps overlapping chord tails warm and clip-free.
        let sample = (mix.tanh().clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesized_chimes_have_valid_wav_headers_and_distinct_lengths() {
        let b_start = build_break_start_wav();
        let b_end = build_break_end_wav();
        let done = build_session_complete_wav();
        for wav in [&b_start, &b_end, &done] {
            assert!(wav.len() > 44);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[12..16], b"fmt ");
            assert_eq!(&wav[36..40], b"data");
            let declared_data = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
            assert_eq!(declared_data + 44, wav.len());
        }
        assert!(done.len() > b_start.len());
        assert!(b_start.len() > b_end.len());
    }
}
