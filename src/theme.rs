use crate::config::{AppConfig, RgbColor};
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

/// Centralized visual tokens for Athena's translucent frosted glassmorphism surfaces.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    /// Subtle D2D sheen drawn over the live DWM Acrylic blur (kept low-alpha so background glows through).
    pub shell_sheen_top: D2D1_COLOR_F,
    pub shell_sheen_bottom: D2D1_COLOR_F,
    pub rim_top: D2D1_COLOR_F,
    pub rim_outer: D2D1_COLOR_F,

    // Glassmorphism card/button gradient layers
    pub card_top: D2D1_COLOR_F,
    pub card_bottom: D2D1_COLOR_F,
    pub card_hover_top: D2D1_COLOR_F,
    pub card_hover_bottom: D2D1_COLOR_F,
    pub card_rim_top: D2D1_COLOR_F,
    pub card_rim_bottom: D2D1_COLOR_F,

    pub nav_pill_active_top: D2D1_COLOR_F,
    pub nav_pill_active_bottom: D2D1_COLOR_F,
    pub nav_pill_hover: D2D1_COLOR_F,

    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,

    pub accent: D2D1_COLOR_F,
    pub accent_soft_top: D2D1_COLOR_F,
    pub accent_soft_bottom: D2D1_COLOR_F,
    pub accent_stroke: D2D1_COLOR_F,
    pub accent_text_on: D2D1_COLOR_F,

    pub danger: D2D1_COLOR_F,
}

impl ThemeTokens {
    pub fn from_config(cfg: &AppConfig) -> Self {
        let frost = cfg.glass_frost.clamp(0.0, 1.0);

        let lum = 0.2126 * (cfg.accent.r as f32 / 255.0)
            + 0.7152 * (cfg.accent.g as f32 / 255.0)
            + 0.0722 * (cfg.accent.b as f32 / 255.0);
        let accent_text_on = if lum > 0.56 {
            rgba(12, 14, 18, 0.96)
        } else {
            rgba(248, 250, 252, 0.98)
        };

        Self {
            // Deep smoked iOS/macOS-style dark liquid glass (no milky white wash)
            shell_sheen_top: rgba(18, 21, 28, 0.24),
            shell_sheen_bottom: rgba(8, 9, 13, 0.42 + frost * 0.18),
            rim_top: rgba(255, 255, 255, 0.12),
            rim_outer: rgba(255, 255, 255, 0.035),

            // Dark-tinted glass cards with a delicate specular top hairline
            card_top: rgba(26, 29, 38, 0.58),
            card_bottom: rgba(14, 16, 22, 0.72 + frost * 0.10),
            card_hover_top: rgba(38, 43, 56, 0.68),
            card_hover_bottom: rgba(22, 25, 34, 0.78),
            card_rim_top: rgba(255, 255, 255, 0.105),
            card_rim_bottom: rgba(255, 255, 255, 0.03),

            nav_pill_active_top: rgba(52, 58, 74, 0.70),
            nav_pill_active_bottom: rgba(34, 38, 50, 0.76),
            nav_pill_hover: rgba(255, 255, 255, 0.055),

            text_primary: rgba(246, 248, 252, 0.96),
            text_secondary: rgba(206, 214, 228, 0.86),
            text_muted: rgba(154, 164, 184, 0.76),

            accent: rgb_with_alpha(cfg.accent, 0.95),
            accent_soft_top: rgb_with_alpha(cfg.accent, 0.22),
            accent_soft_bottom: rgb_with_alpha(cfg.accent, 0.09),
            accent_stroke: rgb_with_alpha(cfg.accent, 0.46),
            accent_text_on,

            danger: rgba(242, 95, 92, 0.95),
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
        scale(&mut self.rim_top);
        scale(&mut self.rim_outer);
        scale(&mut self.card_top);
        scale(&mut self.card_bottom);
        scale(&mut self.card_hover_top);
        scale(&mut self.card_hover_bottom);
        scale(&mut self.card_rim_top);
        scale(&mut self.card_rim_bottom);
        scale(&mut self.nav_pill_active_top);
        scale(&mut self.nav_pill_active_bottom);
        scale(&mut self.nav_pill_hover);
        scale(&mut self.text_primary);
        scale(&mut self.text_secondary);
        scale(&mut self.text_muted);
        scale(&mut self.accent);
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
    /// Hidden top tuck above y=0 in Notch posture so DWM's top rounded corners sit off-screen,
    /// leaving the visible notch 100% flush with the top bezel.
    pub const NOTCH_TOP_BLEED: f32 = 10.0;
    /// Top gap in Floating Pill posture.
    pub const FLOATING_TOP_GAP: f32 = 10.0;

    /// Sleek, thin, blank glass notch dimensions when idle.
    pub const COMPACT_WIDTH: f32 = 148.0;
    pub const COMPACT_HEIGHT: f32 = 16.0;
    /// Compact Now Playing pill dimensions when active media is detected.
    pub const COMPACT_MEDIA_WIDTH: f32 = 296.0;
    pub const COMPACT_MEDIA_HEIGHT: f32 = 36.0;
    pub const NAV_BAR_HEIGHT: f32 = 46.0;
    /// Minimum expanded width so all 8 tabs + utility buttons always stay on one crisp line.
    pub const MIN_EXPANDED_WIDTH: f32 = 656.0;
}
