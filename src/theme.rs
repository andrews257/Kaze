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

/// Centralized visual tokens for Athena's layered dark liquid-glass surfaces.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub oled_black: bool,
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

    pub fn with_accent(cfg: &AppConfig, accent: RgbColor) -> Self {
        let frost = cfg.glass_frost.clamp(0.0, 1.0);

        let lum = 0.2126 * (accent.r as f32 / 255.0)
            + 0.7152 * (accent.g as f32 / 255.0)
            + 0.0722 * (accent.b as f32 / 255.0);
        let accent_text_on = if lum > 0.56 {
            rgba(12, 14, 18, 0.96)
        } else {
            rgba(248, 250, 252, 0.98)
        };

        if cfg.appearance_mode == AppearanceMode::OledBlack {
            return Self {
                oled_black: true,
                shell_sheen_top: rgba(0, 0, 0, 1.0),
                shell_sheen_bottom: rgba(0, 0, 0, 1.0),
                shell_highlight_top: rgba(0, 0, 0, 0.0),
                shell_highlight_bottom: rgba(0, 0, 0, 0.0),
                rim_top: rgba(255, 255, 255, 0.09),
                rim_outer: rgba(255, 255, 255, 0.045),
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
                text_muted: rgba(142, 148, 160, 0.78),

                accent: rgb_with_alpha(accent, 0.98),
                accent_soft_top: rgb_with_alpha(accent, 0.16),
                accent_soft_bottom: rgb_with_alpha(accent, 0.16),
                accent_stroke: rgb_with_alpha(accent, 0.42),
                accent_text_on,

                danger: rgba(242, 95, 92, 0.96),
            };
        }

        Self {
            oled_black: false,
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
            text_muted: rgba(154, 164, 184, 0.78),

            accent: rgb_with_alpha(accent, 0.96),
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
    pub const COMPACT_WIDTH: f32 = 152.0;
    pub const COMPACT_HEIGHT: f32 = 18.0;
    /// Compact Now Playing pill dimensions when active media is detected.
    pub const COMPACT_MEDIA_WIDTH: f32 = 344.0;
    pub const COMPACT_MEDIA_HEIGHT: f32 = 38.0;
    pub const NAV_BAR_HEIGHT: f32 = 48.0;
    /// Minimum expanded width so all 8 tabs + utility buttons always stay on one crisp line.
    pub const MIN_EXPANDED_WIDTH: f32 = 656.0;
}
