use super::ArtLiquidPalette;
use crate::state::RectF;
use std::sync::mpsc;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
pub(super) const SILK_WIDTH: usize = 192;
pub(super) const SILK_HEIGHT: usize = 112;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SilkJob {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) body_y: f32,
    pub(super) oled: bool,
    pub(super) palette: ArtLiquidPalette,
    pub(super) phase: f32,
    pub(super) pulse: f32,
}

#[derive(Default)]
pub(super) struct SilkMesh {
    request: Option<mpsc::Sender<SilkJob>>,
    result: Option<mpsc::Receiver<Vec<u8>>>,
    pub(super) submitted: Option<SilkJob>,
    pub(super) pending: bool,
    pub(super) pixels: Option<Vec<u8>>,
    pub(super) fade_started: Option<Instant>,
}

impl SilkMesh {
    pub(super) fn update(&mut self, job: SilkJob) {
        if self.request.is_none() {
            let (request, jobs) = mpsc::channel::<SilkJob>();
            let (results, result) = mpsc::channel();
            if std::thread::Builder::new().name("kaze-silk".into()).spawn(move || {
                let mut scratch = Vec::new();
                while let Ok(job) = jobs.recv() {
                    let pixels = compute_silk_mesh(job, &mut scratch);
                    if results.send(pixels).is_err() {
                        break;
                    }
                }
            }).is_err() {
                return;
            }
            self.request = Some(request);
            self.result = Some(result);
        }
        if self.pending {
            match self.result.as_ref().unwrap().try_recv() {
                Ok(pixels) => {
                    self.pixels = Some(pixels);
                    self.pending = false;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.request = None;
                    self.result = None;
                    self.submitted = None;
                    self.pending = false;
                    return;
                }
            }
        }
        if !self.pending && self.submitted != Some(job) {
            if self.request.as_ref().unwrap().send(job).is_ok() {
                self.submitted = Some(job);
                self.pending = true;
            }
        }
    }
}

/// CPU-only Silk computation; the original color field and Gaussian blur are preserved.
fn compute_silk_mesh(job: SilkJob, scratch: &mut Vec<f32>) -> Vec<u8> {
    const W: usize = SILK_WIDTH;
    const H: usize = SILK_HEIGHT;
    const PLANE: usize = W * H * 4;
    let SilkJob {
        width,
        height,
        body_y,
        oled,
        palette,
        phase,
        pulse,
    } = job;
    let rect = RectF::new(0.0, 0.0, width, height);
    let top_floor = if oled { body_y + 12.0 } else { body_y };
    let avail_h = (rect.h - top_floor).max(60.0);
    let aspect = (rect.w / rect.h.max(1.0)).clamp(0.8, 3.0);

    // Counter-rotating flow axes for organic Apple Music–style cloud drift.
    // All phase multipliers are integers because `state.liquid_phase` wraps mod TAU.
    let (sa, ca) = phase.sin_cos();
    let (sb, cb) = (-phase + 1.35).sin_cos();
    let warp_amp = 1.0 + pulse * 0.24;

    // Slightly deeper dark tones in OLED Black so lyrics stay crisp.
    let dark_scale = if oled { 0.42 } else { 0.92 };
    let dark_a = D2D1_COLOR_F {
        r: palette.dark_a.r * dark_scale,
        g: palette.dark_a.g * dark_scale,
        b: palette.dark_a.b * dark_scale,
        a: 1.0,
    };
    let dark_b = D2D1_COLOR_F {
        r: palette.dark_b.r * dark_scale,
        g: palette.dark_b.g * dark_scale,
        b: palette.dark_b.b * dark_scale,
        a: 1.0,
    };
    let light_a = palette.light_a;
    let light_b = palette.light_b;
    let mid = palette.mid;

    scratch.resize(PLANE * 2, 0.0);
    let (src, tmp) = scratch.split_at_mut(PLANE);

    // Stage 1: Evaluate continuous domain-warped 5-color silk field.
    let inv_wm1 = 1.0 / (W - 1) as f32;
    let inv_hm1 = 1.0 / (H - 1) as f32;
    let pulse_glow = pulse * 0.14;

    for iy in 0..H {
        let v = iy as f32 * inv_hm1;
        let py = (v - 0.5) * 2.0;
        let y = rect.y + v * rect.h;

        // Spatial alpha envelope preserves OLED pure-black top bezel and Glass nav readability.
        let alpha_env = if oled {
            let u = ((y - top_floor) / (avail_h * 0.46)).clamp(0.0, 1.0);
            let s = u * u * (3.0 - 2.0 * u);
            s * (0.46 + 0.10 * v + pulse * 0.08)
        } else {
            let u = ((y - top_floor) / (avail_h * 0.28)).clamp(0.0, 1.0);
            let s = u * u * (3.0 - 2.0 * u);
            (0.20 + 0.34 * s) + 0.06 * v + pulse * 0.07
        };

        let row_off = iy * W * 4;
        for ix in 0..W {
            let u = ix as f32 * inv_wm1;
            let px = (u - 0.5) * 2.0 * aspect;

            // 2-octave gentle sinusoidal domain warp (continuous silk folds, zero circles).
            let wx = px
                + warp_amp
                    * (0.28 * (py * 2.3 + phase).sin()
                        + 0.14 * (py * 4.1 - phase * 2.0 + px * 1.6).cos());
            let wy = py
                + warp_amp
                    * (0.26 * (px * 2.0 - phase).cos()
                        + 0.13 * (px * 3.7 + phase * 2.0 - py * 1.5).sin());

            // Rotating layer A: dark_a <-> light_a
            let da = wx * ca + wy * sa;
            let wa = 0.5 + 0.5 * (da * 1.35 + phase).sin();
            let wa = wa * wa * (3.0 - 2.0 * wa);

            // Counter-rotating layer B: dark_b <-> light_b
            let db = wx * cb + wy * sb;
            let wb = 0.5 + 0.5 * (db * 1.25 - phase + 0.8).cos();
            let wb = wb * wb * (3.0 - 2.0 * wb);

            // Weaving ribbon layer C: mid-tone cloud flowing through the folds
            let wc = 0.5
                + 0.5
                    * ((wx * 1.05 - wy * 1.15) * 1.10 + phase + 0.4 * (wy * 2.2).sin())
                        .sin();
            let wc = wc * wc * (3.0 - 2.0 * wc);

            // Mix layers smoothly in floating point.
            let r_ab = dark_a.r + (light_a.r - dark_a.r) * wa;
            let g_ab = dark_a.g + (light_a.g - dark_a.g) * wa;
            let b_ab = dark_a.b + (light_a.b - dark_a.b) * wa;

            let r_cd = dark_b.r + (light_b.r - dark_b.r) * wb;
            let g_cd = dark_b.g + (light_b.g - dark_b.g) * wb;
            let b_cd = dark_b.b + (light_b.b - dark_b.b) * wb;

            let mix_ab_cd = (0.5 + 0.5 * ((wx * 0.75 + wy * 0.90) + phase).sin())
                .clamp(0.0, 1.0);
            let mut r = r_ab + (r_cd - r_ab) * mix_ab_cd;
            let mut g = g_ab + (g_cd - g_ab) * mix_ab_cd;
            let mut b = b_ab + (b_cd - b_ab) * mix_ab_cd;

            let mid_mix = wc * 0.38;
            r = r + (mid.r - r) * mid_mix;
            g = g + (mid.g - g) * mid_mix;
            b = b + (mid.b - b) * mid_mix;

            // Beat-reactive luminous swell following the brighter cloud ridges.
            let ridge = (wa * 0.5 + wb * 0.5) * pulse_glow;
            let lift = 1.0 + ridge;
            r = (r * lift).min(1.0);
            g = (g * lift).min(1.0);
            b = (b * lift).min(1.0);

            // Subtle saturation lift so colors stay rich like Apple Music after heavy blur.
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let sat = 1.14 + pulse * 0.08;
            r = (lum + (r - lum) * sat).clamp(0.0, 1.0);
            g = (lum + (g - lum) * sat).clamp(0.0, 1.0);
            b = (lum + (b - lum) * sat).clamp(0.0, 1.0);

            let a = alpha_env.clamp(0.0, 1.0);
            let idx = row_off + ix * 4;
            src[idx] = r * a;
            src[idx + 1] = g * a;
            src[idx + 2] = b * a;
            src[idx + 3] = a;
        }
    }

    // Stage 2: Wide separable Gaussian blur in full f32 precision (radius 5, 2 passes).
    // Weights: symmetric Gaussian sigma ~2.6 normalized to sum to 1.0.
    const KERNEL: [f32; 11] = [
        0.0258, 0.0528, 0.0914, 0.1337, 0.1653, 0.1820, 0.1653, 0.1337, 0.0914, 0.0528, 0.0258,
    ];
    // Horizontal pass: src -> tmp
    for iy in 0..H {
        let row = iy * W * 4;
        for ix in 0..W {
            let mut sr = 0.0_f32;
            let mut sg = 0.0_f32;
            let mut sb = 0.0_f32;
            let mut sa_acc = 0.0_f32;
            for (k, &wk) in KERNEL.iter().enumerate() {
                let sx = (ix as isize + k as isize - 5).clamp(0, (W - 1) as isize) as usize;
                let si = row + sx * 4;
                sr += src[si] * wk;
                sg += src[si + 1] * wk;
                sb += src[si + 2] * wk;
                sa_acc += src[si + 3] * wk;
            }
            let di = row + ix * 4;
            tmp[di] = sr;
            tmp[di + 1] = sg;
            tmp[di + 2] = sb;
            tmp[di + 3] = sa_acc;
        }
    }

    // Vertical pass: tmp -> premultiplied dithered BGRA8 buf
    let mut buf = vec![0; PLANE];
    let step_y = rect.h / (H - 1) as f32;

    for iy in 0..H {
        let y = rect.y + iy as f32 * step_y;
        let row = iy * W * 4;
        if oled && y <= top_floor {
            buf[row..row + W * 4].fill(0);
            continue;
        }
        let fy = iy as f32;
        for ix in 0..W {
            let mut sr = 0.0_f32;
            let mut sg = 0.0_f32;
            let mut sb = 0.0_f32;
            let mut sa_acc = 0.0_f32;
            for (k, &wk) in KERNEL.iter().enumerate() {
                let sy = (iy as isize + k as isize - 5).clamp(0, (H - 1) as isize) as usize;
                let si = (sy * W + ix) * 4;
                sr += tmp[si] * wk;
                sg += tmp[si + 1] * wk;
                sb += tmp[si + 2] * wk;
                sa_acc += tmp[si + 3] * wk;
            }

            let idx = row + ix * 4;
            if sa_acc <= 0.0005 {
                buf[idx] = 0;
                buf[idx + 1] = 0;
                buf[idx + 2] = 0;
                buf[idx + 3] = 0;
            } else {
                // Interleaved gradient noise breaks 8-bit contour bands cleanly.
                let fx = ix as f32;
                let ign = (52.982_918_f32
                    * (0.067_110_56_f32 * fx + 0.005_837_15_f32 * fy).fract())
                    .fract();
                let d = (ign - 0.5) * 1.5;
                let a_u8 = (sa_acc * 255.0 + d).round().clamp(0.0, 255.0) as u8;
                let a_max = a_u8 as f32;
                buf[idx] = (sb * 255.0 + d).round().clamp(0.0, a_max) as u8;
                buf[idx + 1] = (sg * 255.0 + d).round().clamp(0.0, a_max) as u8;
                buf[idx + 2] = (sr * 255.0 + d).round().clamp(0.0, a_max) as u8;
                buf[idx + 3] = a_u8;
            }
        }
    }

    buf
}
