use crate::config::{AppConfig, AppearanceMode, RgbColor};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
pub fn rgb_with_alpha(c: RgbColor, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a,
    }
}

#[inline]
fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp_rgba(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let k = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn relative_luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

/// Gently lifts dark/saturated accent colors toward white for readable small text
/// on dark smoked glass and OLED black while preserving bright/balanced accents as-is.
fn readable_accent_text(accent: RgbColor, alpha: f32) -> D2D1_COLOR_F {
    let base = rgb_with_alpha(accent, alpha);
    const MIN_LUM: f32 = 0.28;
    if relative_luminance(base.r, base.g, base.b) >= MIN_LUM {
        return base;
    }
    let mut lo = 0.0f32;
    let mut hi = 0.72f32;
    for _ in 0..8 {
        let mid = (lo + hi) * 0.5;
        let r = base.r + (1.0 - base.r) * mid;
        let g = base.g + (1.0 - base.g) * mid;
        let b = base.b + (1.0 - base.b) * mid;
        if relative_luminance(r, g, b) < MIN_LUM {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    D2D1_COLOR_F {
        r: base.r + (1.0 - base.r) * hi,
        g: base.g + (1.0 - base.g) * hi,
        b: base.b + (1.0 - base.b) * hi,
        a: alpha,
    }
}

/// Centralized visual tokens for Kaze's layered dark liquid-glass surfaces.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    /// Continuous appearance transition progress (`0.0` = Liquid Glass, `1.0` = OLED Black).
    pub oled_t: f32,
    /// Subtle D2D sheen drawn over the live DWM Acrylic blur (kept low-alpha so background glows through).
    pub shell_sheen_top: D2D1_COLOR_F,
    pub shell_sheen_bottom: D2D1_COLOR_F,
    /// Upper optical liquid-glass specular reflection band.
    pub shell_highlight_top: D2D1_COLOR_F,
    pub shell_highlight_bottom: D2D1_COLOR_F,
    pub rim_top: D2D1_COLOR_F,
    pub rim_outer: D2D1_COLOR_F,
    pub rim_inner: D2D1_COLOR_F,

    // Glassmorphism card/button gradient layers
    pub card_top: D2D1_COLOR_F,
    pub card_bottom: D2D1_COLOR_F,
    pub card_hover_top: D2D1_COLOR_F,
    pub card_hover_bottom: D2D1_COLOR_F,
    pub card_rim_top: D2D1_COLOR_F,
    pub card_rim_bottom: D2D1_COLOR_F,
    pub card_catchlight: D2D1_COLOR_F,

    // Recessed wells (search inputs, nav dock, slider tracks)
    pub surface_sunken: D2D1_COLOR_F,
    pub surface_sunken_rim: D2D1_COLOR_F,
    pub nav_dock_bg: D2D1_COLOR_F,
    pub nav_dock_rim: D2D1_COLOR_F,

    pub nav_pill_active_top: D2D1_COLOR_F,
    pub nav_pill_active_bottom: D2D1_COLOR_F,
    pub nav_pill_hover: D2D1_COLOR_F,

    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,

    pub accent: D2D1_COLOR_F,
    /// Accent hue lifted when needed so small text stays readable on dark glass and OLED.
    pub accent_text: D2D1_COLOR_F,
    pub accent_soft_top: D2D1_COLOR_F,
    pub accent_soft_bottom: D2D1_COLOR_F,
    pub accent_stroke: D2D1_COLOR_F,
    pub accent_text_on: D2D1_COLOR_F,

    pub danger: D2D1_COLOR_F,
}

impl ThemeTokens {
    #[allow(dead_code)]
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self::with_accent(cfg, cfg.accent)
    }

    #[allow(dead_code)]
    pub fn with_accent(cfg: &AppConfig, accent: RgbColor) -> Self {
        Self::with_accent_for_mode(cfg, accent, cfg.appearance_mode)
    }

    /// Interpolates smoothly between Liquid Glass (`oled_anim = 0.0`) and OLED Black (`1.0`)
    /// using layered curves so highlights, blur veil, and cards transition naturally.
    pub fn with_transition(cfg: &AppConfig, accent: RgbColor, oled_anim: f32) -> Self {
        let u = oled_anim.clamp(0.0, 1.0);
        if u <= 0.001 {
            return Self::with_accent_for_mode(cfg, accent, AppearanceMode::LiquidGlass);
        }
        if u >= 0.999 {
            return Self::with_accent_for_mode(cfg, accent, AppearanceMode::OledBlack);
        }

        let g = Self::with_accent_for_mode(cfg, accent, AppearanceMode::LiquidGlass);
        let o = Self::with_accent_for_mode(cfg, accent, AppearanceMode::OledBlack);

        let hl_t = smoothstep_range(0.0, 0.60, u);
        let surf_t = smoothstep_range(0.12, 0.88, u);
        let sheen_t = smoothstep_range(0.20, 0.98, u);

        Self {
            oled_t: u,
            shell_sheen_top: lerp_rgba(g.shell_sheen_top, o.shell_sheen_top, sheen_t),
            shell_sheen_bottom: lerp_rgba(g.shell_sheen_bottom, o.shell_sheen_bottom, sheen_t),
            shell_highlight_top: lerp_rgba(g.shell_highlight_top, o.shell_highlight_top, hl_t),
            shell_highlight_bottom: lerp_rgba(g.shell_highlight_bottom, o.shell_highlight_bottom, hl_t),
            rim_top: lerp_rgba(g.rim_top, o.rim_top, hl_t),
            rim_outer: lerp_rgba(g.rim_outer, o.rim_outer, hl_t),
            rim_inner: lerp_rgba(g.rim_inner, o.rim_inner, hl_t),

            card_top: lerp_rgba(g.card_top, o.card_top, surf_t),
            card_bottom: lerp_rgba(g.card_bottom, o.card_bottom, surf_t),
            card_hover_top: lerp_rgba(g.card_hover_top, o.card_hover_top, surf_t),
            card_hover_bottom: lerp_rgba(g.card_hover_bottom, o.card_hover_bottom, surf_t),
            card_rim_top: lerp_rgba(g.card_rim_top, o.card_rim_top, surf_t),
            card_rim_bottom: lerp_rgba(g.card_rim_bottom, o.card_rim_bottom, surf_t),
            card_catchlight: lerp_rgba(g.card_catchlight, o.card_catchlight, hl_t),

            surface_sunken: lerp_rgba(g.surface_sunken, o.surface_sunken, surf_t),
            surface_sunken_rim: lerp_rgba(g.surface_sunken_rim, o.surface_sunken_rim, surf_t),
            nav_dock_bg: lerp_rgba(g.nav_dock_bg, o.nav_dock_bg, surf_t),
            nav_dock_rim: lerp_rgba(g.nav_dock_rim, o.nav_dock_rim, surf_t),

            nav_pill_active_top: lerp_rgba(g.nav_pill_active_top, o.nav_pill_active_top, surf_t),
            nav_pill_active_bottom: lerp_rgba(g.nav_pill_active_bottom, o.nav_pill_active_bottom, surf_t),
            nav_pill_hover: lerp_rgba(g.nav_pill_hover, o.nav_pill_hover, surf_t),

            text_primary: lerp_rgba(g.text_primary, o.text_primary, surf_t),
            text_secondary: lerp_rgba(g.text_secondary, o.text_secondary, surf_t),
            text_muted: lerp_rgba(g.text_muted, o.text_muted, surf_t),

            accent: lerp_rgba(g.accent, o.accent, surf_t),
            accent_text: lerp_rgba(g.accent_text, o.accent_text, surf_t),
            accent_soft_top: lerp_rgba(g.accent_soft_top, o.accent_soft_top, surf_t),
            accent_soft_bottom: lerp_rgba(g.accent_soft_bottom, o.accent_soft_bottom, surf_t),
            accent_stroke: lerp_rgba(g.accent_stroke, o.accent_stroke, surf_t),
            accent_text_on: lerp_rgba(g.accent_text_on, o.accent_text_on, surf_t),

            danger: lerp_rgba(g.danger, o.danger, surf_t),
        }
    }

    fn with_accent_for_mode(cfg: &AppConfig, accent: RgbColor, mode: AppearanceMode) -> Self {

        let frost = cfg.glass_frost.clamp(0.0, 1.0);

        let lum = relative_luminance(
            accent.r as f32 / 255.0,
            accent.g as f32 / 255.0,
            accent.b as f32 / 255.0,
        );
        // Contrast threshold where dark ink outperforms white ink on solid accent fills.
        let accent_text_on = if lum > 0.34 {
            rgba(12, 14, 18, 0.96)
        } else {
            rgba(248, 250, 252, 0.98)
        };

        if mode == AppearanceMode::OledBlack {
            return Self {
                oled_t: 1.0,
                shell_sheen_top: rgba(0, 0, 0, 1.0),
                shell_sheen_bottom: rgba(0, 0, 0, 1.0),
                shell_highlight_top: rgba(0, 0, 0, 0.0),
                shell_highlight_bottom: rgba(0, 0, 0, 0.0),
                rim_top: rgba(0, 0, 0, 0.0),
                rim_outer: rgba(0, 0, 0, 0.0),
                rim_inner: rgba(0, 0, 0, 0.0),

                // Borderless floating text on pure #000000 (no glass cards)
                card_top: rgba(0, 0, 0, 0.0),
                card_bottom: rgba(0, 0, 0, 0.0),
                card_hover_top: rgba(255, 255, 255, 0.065),
                card_hover_bottom: rgba(255, 255, 255, 0.065),
                card_rim_top: rgba(0, 0, 0, 0.0),
                card_rim_bottom: rgba(0, 0, 0, 0.0),
                card_catchlight: rgba(0, 0, 0, 0.0),

                // Subtle flat matte wells & active capsules so controls remain tactile
                surface_sunken: rgba(255, 255, 255, 0.075),
                surface_sunken_rim: rgba(255, 255, 255, 0.11),
                nav_dock_bg: rgba(0, 0, 0, 0.0),
                nav_dock_rim: rgba(0, 0, 0, 0.0),

                nav_pill_active_top: rgba(255, 255, 255, 0.085),
                nav_pill_active_bottom: rgba(255, 255, 255, 0.085),
                nav_pill_hover: rgba(255, 255, 255, 0.06),

                text_primary: rgba(255, 255, 255, 0.98),
                text_secondary: rgba(208, 212, 220, 0.86),
                text_muted: rgba(158, 164, 176, 0.84),

                accent: rgb_with_alpha(accent, 0.98),
                accent_text: readable_accent_text(accent, 0.98),
                accent_soft_top: rgb_with_alpha(accent, 0.16),
                accent_soft_bottom: rgb_with_alpha(accent, 0.16),
                accent_stroke: rgb_with_alpha(accent, 0.42),
                accent_text_on,

                danger: rgba(242, 95, 92, 0.96),
            };
        }

        Self {
            oled_t: 0.0,
            // Deep smoked iOS/macOS-style dark liquid glass
            shell_sheen_top: rgba(20, 24, 34, 0.28),
            shell_sheen_bottom: rgba(7, 9, 14, 0.48 + frost * 0.18),
            shell_highlight_top: rgba(255, 255, 255, 0.065),
            shell_highlight_bottom: rgba(255, 255, 255, 0.0),
            rim_top: rgba(255, 255, 255, 0.16),
            rim_outer: rgba(255, 255, 255, 0.04),
            rim_inner: rgba(255, 255, 255, 0.055),

            // Elevated dark-tinted glass cards with crisp specular top catchlight
            card_top: rgba(28, 32, 43, 0.56),
            card_bottom: rgba(14, 17, 24, 0.72 + frost * 0.10),
            card_hover_top: rgba(42, 48, 64, 0.68),
            card_hover_bottom: rgba(23, 27, 37, 0.78),
            card_rim_top: rgba(255, 255, 255, 0.13),
            card_rim_bottom: rgba(255, 255, 255, 0.035),
            card_catchlight: rgba(255, 255, 255, 0.18),

            // Sunken wells & navigation dock
            surface_sunken: rgba(6, 8, 13, 0.44),
            surface_sunken_rim: rgba(255, 255, 255, 0.06),
            nav_dock_bg: rgba(8, 10, 16, 0.36),
            nav_dock_rim: rgba(255, 255, 255, 0.075),

            nav_pill_active_top: rgba(58, 65, 84, 0.76),
            nav_pill_active_bottom: rgba(34, 39, 53, 0.82),
            nav_pill_hover: rgba(255, 255, 255, 0.06),

            text_primary: rgba(246, 248, 252, 0.97),
            text_secondary: rgba(206, 214, 228, 0.88),
            text_muted: rgba(168, 178, 198, 0.84),

            accent: rgb_with_alpha(accent, 0.96),
            accent_text: readable_accent_text(accent, 0.96),
            accent_soft_top: rgb_with_alpha(accent, 0.24),
            accent_soft_bottom: rgb_with_alpha(accent, 0.09),
            accent_stroke: rgb_with_alpha(accent, 0.50),
            accent_text_on,

            danger: rgba(242, 95, 92, 0.96),
        }
    }

    /// Scales every token alpha by `alpha` (`0.0..=1.0`) for zero-overhead view crossfades.
    pub fn with_alpha(mut self, alpha: f32) -> Self {
        let a = alpha.clamp(0.0, 1.0);
        if (a - 1.0).abs() < 0.001 {
            return self;
        }
        let scale = |c: &mut D2D1_COLOR_F| c.a *= a;
        scale(&mut self.shell_sheen_top);
        scale(&mut self.shell_sheen_bottom);
        scale(&mut self.shell_highlight_top);
        scale(&mut self.shell_highlight_bottom);
        scale(&mut self.rim_top);
        scale(&mut self.rim_outer);
        scale(&mut self.rim_inner);
        scale(&mut self.card_top);
        scale(&mut self.card_bottom);
        scale(&mut self.card_hover_top);
        scale(&mut self.card_hover_bottom);
        scale(&mut self.card_rim_top);
        scale(&mut self.card_rim_bottom);
        scale(&mut self.card_catchlight);
        scale(&mut self.surface_sunken);
        scale(&mut self.surface_sunken_rim);
        scale(&mut self.nav_dock_bg);
        scale(&mut self.nav_dock_rim);
        scale(&mut self.nav_pill_active_top);
        scale(&mut self.nav_pill_active_bottom);
        scale(&mut self.nav_pill_hover);
        scale(&mut self.text_primary);
        scale(&mut self.text_secondary);
        scale(&mut self.text_muted);
        scale(&mut self.accent);
        scale(&mut self.accent_text);
        scale(&mut self.accent_soft_top);
        scale(&mut self.accent_soft_bottom);
        scale(&mut self.accent_stroke);
        scale(&mut self.accent_text_on);
        scale(&mut self.danger);
        self
    }
}

/// Shared layout geometry constants in logical DIPs.
pub mod metrics {
    pub const SPLIT_SIZE: (f32, f32) = (840.0, 496.0);
    pub const SETTINGS_SIZE: (f32, f32) = (720.0, 566.0);
    pub const FOCUS_SUBVIEW_SIZE: (f32, f32) = (684.0, 344.0);
    /// Hidden top tuck above y=0 in Notch posture so DWM's top rounded corners sit off-screen,
    /// leaving the visible notch 100% flush with the top bezel.
    pub const NOTCH_TOP_BLEED: f32 = 10.0;
    /// Top gap in Floating Pill posture.
    pub const FLOATING_TOP_GAP: f32 = 10.0;

    /// Sleek, compact notch dimensions when idle (Time + Battery on laptops, Time on desktops).
    pub const COMPACT_WIDTH: f32 = 172.0;
    pub const COMPACT_DESKTOP_WIDTH: f32 = 112.0;
    pub const COMPACT_HEIGHT: f32 = 24.0;
    /// Compact battery event pill dimensions (plugged in / unplugged / low-battery warning).
    pub const COMPACT_BATTERY_BANNER_WIDTH: f32 = 258.0;
    pub const COMPACT_BATTERY_BANNER_HEIGHT: f32 = 38.0;
    /// Compact focus timer notification pill dimensions (break start / break end / complete).
    pub const COMPACT_FOCUS_BANNER_WIDTH: f32 = 304.0;
    pub const COMPACT_FOCUS_BANNER_HEIGHT: f32 = 42.0;
    /// Compact Now Playing pill dimensions when active media is detected.
    pub const COMPACT_MEDIA_WIDTH: f32 = 344.0;
    pub const COMPACT_MEDIA_HEIGHT: f32 = 38.0;
    pub const COMPACT_TIMER_WIDTH: f32 = 208.0;
    pub const COMPACT_TIMER_HEIGHT: f32 = COMPACT_MEDIA_HEIGHT;
    /// Compact live activity page dimensions (matches Focus/Media rhythm).
    pub const COMPACT_ACTIVITY_WIDTH: f32 = 286.0;
    pub const COMPACT_ACTIVITY_HEIGHT: f32 = 42.0;
    /// Compact transient live event banner dimensions.
    pub const COMPACT_APPROVAL_WIDTH: f32 = 460.0;
    pub const COMPACT_APPROVAL_HEIGHT: f32 = 48.0;
    pub const COMPACT_EVENT_BANNER_WIDTH: f32 = 312.0;
    pub const COMPACT_EVENT_BANNER_HEIGHT: f32 = 44.0;
    pub const COMPACT_PAGE_INDICATOR_WIDTH: f32 = 18.0;
    pub const COMPACT_ADJUSTMENT_WIDTH: f32 = 218.0;
    pub const COMPACT_ADJUSTMENT_HEIGHT: f32 = 38.0;
    /// Uniform scale multiplier for the compact notch when hovered.
    pub const COMPACT_MEDIA_HOVER_SCALE: f32 = 1.14;
    pub const NAV_BAR_HEIGHT: f32 = 48.0;
    /// Minimum expanded width so all 9 tabs + utility buttons always stay on one crisp line.
    pub const MIN_EXPANDED_WIDTH: f32 = 656.0;

    /// Top-edge relocation & corner punch-hole tuning constants (DIPs / seconds).
    pub const CORNER_EXCLUSION_MARGIN: f32 = 56.0;
    pub const EXPANDED_EDGE_PAD: f32 = 12.0;
    pub const CORNER_DETENT_PUSH: f32 = 18.0;
    pub const CORNER_DETENT_PULL: f32 = 22.0;
    pub const CENTER_SNAP_THRESHOLD: f32 = 22.0;
    pub const CENTER_SNAP_RELEASE: f32 = 30.0;
    pub const CORNER_HOLD_DETENT_SECS: f32 = 0.18;
    pub const PUNCH_HOLE_DIAMETER: f32 = 24.0;
    pub const PUNCH_HOLE_TOP_PAD: f32 = 6.0;
    pub const PUNCH_HOLE_SIDE_PAD: f32 = 8.0;
    pub const PUNCH_HOLE_RING_STROKE: f32 = 1.5;
    pub const PUNCH_HOLE_RING_INSET: f32 = 1.5;
    pub const DRAG_GRACE_SECS: f32 = 0.15;
    pub const DRAG_UNLOCK_SECS: f32 = 1.15;
    pub const DRAG_HYSTERESIS_DIP: f32 = 6.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_accents_lift_for_readable_text_while_bright_accents_stay_unchanged() {
        let dark_red = RgbColor { r: 140, g: 38, b: 18 };
        let lifted = readable_accent_text(dark_red, 0.96);
        assert!(
            relative_luminance(lifted.r, lifted.g, lifted.b) >= 0.275,
            "dark accent text should lift to readable luminance"
        );
        assert!(lifted.r > lifted.g && lifted.g > lifted.b, "hue order should stay intact");

        let bright_gold = RgbColor { r: 224, g: 204, b: 132 };
        let kept = readable_accent_text(bright_gold, 0.96);
        assert!((kept.r - bright_gold.r as f32 / 255.0).abs() < 0.001);
        assert!((kept.g - bright_gold.g as f32 / 255.0).abs() < 0.001);
    }

    #[test]
    fn accent_text_on_uses_linearized_luminance() {
        let cfg = AppConfig::default();
        let dark = ThemeTokens::with_accent(&cfg, RgbColor { r: 140, g: 38, b: 18 });
        assert!(dark.accent_text_on.r > 0.9, "dark accent fills need light text");
        let bright = ThemeTokens::with_accent(&cfg, RgbColor { r: 224, g: 204, b: 132 });
        assert!(bright.accent_text_on.r < 0.1, "bright accent fills need dark text");
    }
}
