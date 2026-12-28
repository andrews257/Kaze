use crate::config::RgbColor;
use crate::sys::media::DecodedThumb;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
pub(super) fn extract_ambient_color(thumb: &DecodedThumb) -> Option<D2D1_COLOR_F> {
    if thumb.bgra.len() < 4 {
        return None;
    }
    let total_px = thumb.bgra.len() / 4;
    let step = (total_px / 96).max(1);
    let mut best_score = 0.0f32;
    let mut best = None;

    for i in (0..total_px).step_by(step) {
        let off = i * 4;
        let a = thumb.bgra[off + 3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.02 { (max - min) / max } else { 0.0 };
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if lum < 0.08 || lum > 0.90 {
            continue;
        }
        let score = sat * sat * (0.4 + lum * 0.6);
        if score > best_score {
            best_score = score;
            // Lift dark saturated colors slightly so they glow warmly on obsidian glass
            let boost = if max < 0.65 { 0.72 / max.max(0.15) } else { 1.0 };
            best = Some(D2D1_COLOR_F {
                r: (r * boost).clamp(0.0, 1.0),
                g: (g * boost).clamp(0.0, 1.0),
                b: (b * boost).clamp(0.0, 1.0),
                a: 1.0,
            });
        }
    }
    best
}

pub fn extract_average_accent(thumb: &DecodedThumb) -> Option<RgbColor> {
    if thumb.bgra.len() < 4 {
        return None;
    }
    let total_px = thumb.bgra.len() / 4;
    let step = (total_px / 256).max(1);
    let mut sum_r = 0.0f32;
    let mut sum_g = 0.0f32;
    let mut sum_b = 0.0f32;
    let mut count = 0u32;

    for i in (0..total_px).step_by(step) {
        let off = i * 4;
        let a = thumb.bgra[off + 3] as f32 / 255.0;
        if a < 0.4 {
            continue;
        }
        let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);
        sum_r += r;
        sum_g += g;
        sum_b += b;
        count += 1;
    }
    if count == 0 {
        return None;
    }

    let mut r = sum_r / count as f32;
    let mut g = sum_g / count as f32;
    let mut b = sum_b / count as f32;

    // Keep very dark average album covers legible on dark liquid glass while preserving hue
    let max = r.max(g).max(b);
    if max < 0.45 {
        if max > 0.03 {
            let scale = 0.62 / max;
            r = (r * scale).clamp(0.0, 1.0);
            g = (g * scale).clamp(0.0, 1.0);
            b = (b * scale).clamp(0.0, 1.0);
        } else {
            r = 0.52;
            g = 0.56;
            b = 0.64;
        }
    }

    Some(RgbColor::new(
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
    ))
}

/// Multi-shade liquid palette extracted from album art (bright highlights, midtone, and deep dark pools).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArtLiquidPalette {
    pub light_a: D2D1_COLOR_F,
    pub light_b: D2D1_COLOR_F,
    pub mid: D2D1_COLOR_F,
    pub dark_a: D2D1_COLOR_F,
    pub dark_b: D2D1_COLOR_F,
}

pub fn palette_from_seed(seed: D2D1_COLOR_F) -> ArtLiquidPalette {
    let (h, s, _) = rgb_to_hsv(seed.r, seed.g, seed.b);
    if s < 0.12 {
        return ArtLiquidPalette {
            light_a: hsv_to_color(h, 0.08, 0.76),
            light_b: hsv_to_color(h, 0.06, 0.58),
            mid: hsv_to_color(h, 0.08, 0.38),
            dark_a: hsv_to_color(h, 0.10, 0.12),
            dark_b: hsv_to_color(h, 0.08, 0.18),
        };
    }
    ArtLiquidPalette {
        light_a: hsv_to_color(h, (s * 0.78).clamp(0.32, 0.85), 0.80),
        light_b: hsv_to_color(wrap_hue(h + 30.0), (s * 0.74).clamp(0.30, 0.82), 0.74),
        mid: hsv_to_color(wrap_hue(h - 26.0), (s * 0.92).clamp(0.38, 0.92), 0.46),
        dark_a: hsv_to_color(wrap_hue(h - 14.0), (s * 1.08).clamp(0.48, 0.95), 0.15),
        dark_b: hsv_to_color(wrap_hue(h + 22.0), (s * 1.02).clamp(0.45, 0.92), 0.21),
    }
}

#[inline]
fn wrap_hue(h: f32) -> f32 {
    let r = h % 360.0;
    if r < 0.0 { r + 360.0 } else { r }
}

#[inline]
fn hue_dist(a: f32, b: f32) -> f32 {
    let d = (a - b).abs();
    d.min(360.0 - d)
}

pub(super) fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let s = if max > 0.0001 { delta / max } else { 0.0 };
    let h = if delta <= 0.0001 {
        0.0
    } else if (max - r).abs() < 0.0001 {
        60.0 * (((g - b) / delta) % 6.0)
    } else if (max - g).abs() < 0.0001 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (wrap_hue(h), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

fn hsv_to_color(h: f32, s: f32, v: f32) -> D2D1_COLOR_F {
    let h = wrap_hue(h);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    D2D1_COLOR_F {
        r: (r1 + m).clamp(0.0, 1.0),
        g: (g1 + m).clamp(0.0, 1.0),
        b: (b1 + m).clamp(0.0, 1.0),
        a: 1.0,
    }
}

/// Extracts an Apple Music–style multi-shade palette (highlights, midtone, and deep dark shadows)
/// from the thumbnail, synthesizing harmonious shades when the cover is mostly one hue.
pub(super) fn extract_liquid_palette(thumb: &DecodedThumb) -> Option<ArtLiquidPalette> {
    let w = thumb.width as usize;
    let h = thumb.height as usize;
    if w < 2 || h < 2 || thumb.bgra.len() < w * h * 4 {
        return None;
    }

    #[derive(Clone, Copy, Default)]
    struct HueBin {
        weight: f32,
        wr: f32,
        wg: f32,
        wb: f32,
    }

    let mut bins = [HueBin::default(); 12];
    let mut avg_r = 0.0f32;
    let mut avg_g = 0.0f32;
    let mut avg_b = 0.0f32;
    let mut avg_n = 0u32;

    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);

    for y in (0..h).step_by(step_y) {
        for x in (0..w).step_by(step_x) {
            let off = (y * w + x) * 4;
            let a = thumb.bgra[off + 3] as f32 / 255.0;
            if a < 0.45 {
                continue;
            }
            let b = (thumb.bgra[off] as f32 / 255.0 / a).clamp(0.0, 1.0);
            let g = (thumb.bgra[off + 1] as f32 / 255.0 / a).clamp(0.0, 1.0);
            let r = (thumb.bgra[off + 2] as f32 / 255.0 / a).clamp(0.0, 1.0);
            avg_r += r;
            avg_g += g;
            avg_b += b;
            avg_n += 1;

            let (hue, sat, val) = rgb_to_hsv(r, g, b);
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if sat < 0.14 || val < 0.06 || lum > 0.94 {
                continue;
            }
            let bi = ((hue / 30.0).floor() as usize).min(11);
            let weight = 0.25 + sat * sat * 1.5;
            bins[bi].weight += weight;
            bins[bi].wr += r * weight;
            bins[bi].wg += g * weight;
            bins[bi].wb += b * weight;
        }
    }

    let mut ranked: Vec<(f32, f32, f32)> = bins
        .iter()
        .filter(|b| b.weight > 0.01)
        .map(|b| {
            let r = b.wr / b.weight;
            let g = b.wg / b.weight;
            let bl = b.wb / b.weight;
            let (hue, sat, _) = rgb_to_hsv(r, g, bl);
            (b.weight, hue, sat)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    if ranked.is_empty() {
        if avg_n == 0 {
            return None;
        }
        let n = avg_n as f32;
        return Some(palette_from_seed(D2D1_COLOR_F {
            r: avg_r / n,
            g: avg_g / n,
            b: avg_b / n,
            a: 1.0,
        }));
    }

    let (w0, h0, s0) = ranked[0];
    let sec = ranked
        .iter()
        .skip(1)
        .find(|&&(w_i, h_i, _)| w_i >= w0 * 0.10 && hue_dist(h_i, h0) >= 38.0)
        .copied();
    let ter = ranked
        .iter()
        .skip(1)
        .find(|&&(w_i, h_i, _)| {
            w_i >= w0 * 0.08
                && hue_dist(h_i, h0) >= 38.0
                && sec.map_or(true, |(_, h1, _)| hue_dist(h_i, h1) >= 38.0)
        })
        .copied();

    let light_a = hsv_to_color(h0, (s0 * 0.78).clamp(0.32, 0.85), 0.80);
    let light_b = match sec {
        Some((_, h1, s1)) => hsv_to_color(h1, (s1 * 0.85).clamp(0.34, 0.88), 0.76),
        None => hsv_to_color(wrap_hue(h0 + 30.0), (s0 * 0.74).clamp(0.30, 0.82), 0.74),
    };
    let mid = match ter {
        Some((_, h2, s2)) => hsv_to_color(h2, (s2 * 0.92).clamp(0.38, 0.92), 0.48),
        None => hsv_to_color(wrap_hue(h0 - 26.0), (s0 * 0.92).clamp(0.38, 0.92), 0.46),
    };
    let dark_a = hsv_to_color(wrap_hue(h0 - 14.0), (s0 * 1.08).clamp(0.48, 0.95), 0.15);
    let dark_b = match sec {
        Some((_, h1, s1)) => hsv_to_color(h1, (s1 * 1.05).clamp(0.45, 0.92), 0.19),
        None => hsv_to_color(wrap_hue(h0 + 22.0), (s0 * 1.02).clamp(0.45, 0.92), 0.21),
    };

    Some(ArtLiquidPalette {
        light_a,
        light_b,
        mid,
        dark_a,
        dark_b,
    })
}

#[inline]
pub fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}
