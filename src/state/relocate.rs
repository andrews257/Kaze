use super::Spring;
use crate::config::NotchAnchor;
use crate::theme::metrics;
use std::time::Instant;

/// Lifecycle phase of the compact notch hold-to-unlock drag gesture.
#[derive(Debug, Clone, Copy)]
pub enum NotchDragPhase {
    Idle,
    Charging {
        started: Instant,
        down_dip: (f32, f32),
        down_screen_x: f32,
    },
    Dragging {
        grab_offset_dip: f32,
        target_center_x_dip: f32,
        last_center_x_dip: f32,
    },
}

/// Spring-driven fluid drag state shared by **Mercury Surf** (Top Notch)
/// and **Tethered Gel Droplet** (Floating Pill).
#[derive(Debug, Clone, Copy)]
pub struct NotchDragState {
    pub phase: NotchDragPhase,
    /// `0.0..=1.0` glow charge buildup between `DRAG_GRACE_SECS` and `DRAG_UNLOCK_SECS`.
    pub charge: f32,
    /// `1.0 -> 0.0` crisp rim/scale flash when unlocking drag.
    pub unlock_flash: f32,
    /// Rendered horizontal center in monitor DIPs while dragging/settling.
    pub current_center_x: Spring,
    pub center_initialized: bool,
    /// Smoothed horizontal drag velocity (DIP/s) driving wakes, tilt, and swing.
    pub vel_x: f32,
    /// Previous frame's horizontal velocity for reversal/acceleration impulses.
    prev_vel_x: f32,

    // Top Notch ("Mercury Surf") springs
    /// Signed wake intensity (`-1..1`): negative drags left (wake right), positive drags right (wake left).
    pub wake: Spring,
    /// Bottom-edge horizontal lag in DIPs (positive when moving right -> bottom drags left).
    pub shear: Spring,
    /// Extra downward sag in DIPs (`0..~8`).
    pub sag: Spring,
    /// Viscous squash (`0..1`) when pushing against a corner exclusion boundary.
    pub squash: Spring,

    // Floating Pill ("Tethered Gel Droplet") springs
    /// Grab lift/pop (`0..1`) for scale and shadow depth.
    pub lift: Spring,
    /// Horizontal capsule squash & stretch (`-1..1`).
    pub stretch: Spring,
    /// Damped pendulum angle in radians.
    pub swing_angle: Spring,
    /// Top tether anchor offset relative to pill center (DIPs).
    pub tether_anchor_dx: Spring,
    /// Elastic glass thread opacity (`0..1`).
    pub tether_alpha: Spring,
    /// Subtle fading top-edge guide rail opacity (`0..1`).
    pub guide_alpha: Spring,
    /// True while dragging and magnetically locked to exact monitor center (`offset = 0.5`).
    pub center_locked: bool,
    /// Subtle vertical centerline tick opacity (`0..1`) shown while locked to center.
    pub center_guide_alpha: Spring,

    /// Active preview anchor while crossing the magnetic corner detent during drag.
    pub preview_anchor: NotchAnchor,
    pub preview_offset: f32,
    /// Elapsed time pressing into a corner exclusion stop (for hold-to-detent).
    pub detent_elapsed: f32,
    /// Direction currently pushing against stop (`-1` left, `+1` right, `0` none).
    pub detent_dir: i8,
    /// Tracks whether the pointer physically moved after unlock.
    pub dragged_since_unlock: bool,
}

impl Default for NotchDragState {
    fn default() -> Self {
        Self::new()
    }
}

impl NotchDragState {
    pub const fn new() -> Self {
        Self {
            phase: NotchDragPhase::Idle,
            charge: 0.0,
            unlock_flash: 0.0,
            current_center_x: Spring::new(0.0),
            center_initialized: false,
            vel_x: 0.0,
            prev_vel_x: 0.0,
            wake: Spring::new(0.0),
            shear: Spring::new(0.0),
            sag: Spring::new(0.0),
            squash: Spring::new(0.0),
            lift: Spring::new(0.0),
            stretch: Spring::new(0.0),
            swing_angle: Spring::new(0.0),
            tether_anchor_dx: Spring::new(0.0),
            tether_alpha: Spring::new(0.0),
            guide_alpha: Spring::new(0.0),
            center_locked: false,
            center_guide_alpha: Spring::new(0.0),
            preview_anchor: NotchAnchor::Edge,
            preview_offset: 0.5,
            detent_elapsed: 0.0,
            detent_dir: 0,
            dragged_since_unlock: false,
        }
    }

    pub fn is_charging(&self) -> bool {
        matches!(self.phase, NotchDragPhase::Charging { .. })
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.phase, NotchDragPhase::Dragging { .. })
    }

    pub fn is_visual_active(&self) -> bool {
        self.is_charging()
            || self.is_dragging()
            || self.charge > 0.004
            || self.unlock_flash > 0.004
            || self.wake.is_moving(0.0, 0.005)
            || self.shear.is_moving(0.0, 0.05)
            || self.sag.is_moving(0.0, 0.05)
            || self.squash.is_moving(0.0, 0.005)
            || self.lift.is_moving(0.0, 0.005)
            || self.stretch.is_moving(0.0, 0.005)
            || self.swing_angle.is_moving(0.0, 0.002)
            || self.tether_alpha.is_moving(0.0, 0.005)
            || self.guide_alpha.is_moving(0.0, 0.005)
            || self.center_guide_alpha.is_moving(0.0, 0.005)
    }

    pub fn begin_charge(&mut self, down_dip: (f32, f32), down_screen_x: f32, now: Instant) {
        self.phase = NotchDragPhase::Charging {
            started: now,
            down_dip,
            down_screen_x,
        };
        self.charge = 0.0;
        self.dragged_since_unlock = false;
        self.detent_elapsed = 0.0;
        self.detent_dir = 0;
    }

    pub fn cancel(&mut self) {
        self.phase = NotchDragPhase::Idle;
        self.charge = 0.0;
        self.detent_elapsed = 0.0;
        self.detent_dir = 0;
        self.center_locked = false;
        self.dragged_since_unlock = false;
    }

    /// Cancels charging if the pointer moves past click hysteresis before unlock.
    /// Returns `true` if charging was canceled.
    pub fn check_charge_hysteresis(&mut self, dip_x: f32, dip_y: f32) -> bool {
        if let NotchDragPhase::Charging { down_dip, .. } = self.phase {
            if (dip_x - down_dip.0).hypot(dip_y - down_dip.1) > metrics::DRAG_HYSTERESIS_DIP {
                self.cancel();
                return true;
            }
        }
        false
    }

    /// Updates drag target center in monitor DIPs from cursor screen X.
    pub fn update_drag_pointer(
        &mut self,
        cursor_mon_x_dip: f32,
        mon_w_dips: f32,
        compact_w_dips: f32,
        dt_hint: f32,
    ) {
        let NotchDragPhase::Dragging {
            grab_offset_dip,
            target_center_x_dip,
            last_center_x_dip,
        } = &mut self.phase
        else {
            return;
        };

        let raw_cx = cursor_mon_x_dip - *grab_offset_dip;
        let (min_cx, max_cx) = sliding_center_bounds(mon_w_dips, compact_w_dips);

        // Magnetic corner detent logic
        if raw_cx < min_cx {
            self.center_locked = false;
            let push = min_cx - raw_cx;
            self.detent_dir = -1;
            self.detent_elapsed += dt_hint.max(0.0);
            if push >= metrics::CORNER_DETENT_PUSH
                || self.detent_elapsed >= metrics::CORNER_HOLD_DETENT_SECS
            {
                self.preview_anchor = NotchAnchor::CornerLeft;
                self.preview_offset = 0.0;
            } else {
                self.preview_anchor = NotchAnchor::Edge;
                self.preview_offset = 0.0;
            }
            let squash_t = (push / metrics::CORNER_DETENT_PUSH).clamp(0.0, 1.0);
            self.squash.velocity += (squash_t - self.squash.value) * 14.0;
        } else if raw_cx > max_cx {
            self.center_locked = false;
            let push = raw_cx - max_cx;
            self.detent_dir = 1;
            self.detent_elapsed += dt_hint.max(0.0);
            if push >= metrics::CORNER_DETENT_PUSH
                || self.detent_elapsed >= metrics::CORNER_HOLD_DETENT_SECS
            {
                self.preview_anchor = NotchAnchor::CornerRight;
                self.preview_offset = 1.0;
            } else {
                self.preview_anchor = NotchAnchor::Edge;
                self.preview_offset = 1.0;
            }
            let squash_t = (push / metrics::CORNER_DETENT_PUSH).clamp(0.0, 1.0);
            self.squash.velocity += (squash_t - self.squash.value) * 14.0;
        } else {
            // Pull back past inward threshold to cleanly detach from corner preview.
            let stay_left = self.preview_anchor == NotchAnchor::CornerLeft
                && raw_cx < min_cx + metrics::CORNER_DETENT_PULL;
            let stay_right = self.preview_anchor == NotchAnchor::CornerRight
                && raw_cx > max_cx - metrics::CORNER_DETENT_PULL;
            if !stay_left && !stay_right {
                self.preview_anchor = NotchAnchor::Edge;
                self.detent_elapsed = 0.0;
                self.detent_dir = 0;
                let center_cx = mon_w_dips * 0.5;
                let snap_thresh = if self.center_locked {
                    metrics::CENTER_SNAP_RELEASE
                } else {
                    metrics::CENTER_SNAP_THRESHOLD
                };
                if (raw_cx - center_cx).abs() <= snap_thresh {
                    if !self.center_locked {
                        self.center_locked = true;
                        self.unlock_flash = self.unlock_flash.max(0.72);
                        self.sag.velocity += 24.0;
                        self.lift.velocity += 3.2;
                    }
                    self.preview_offset = 0.5;
                } else {
                    self.center_locked = false;
                    let span = (max_cx - min_cx).max(1.0);
                    self.preview_offset = ((raw_cx - min_cx) / span).clamp(0.0, 1.0);
                }
            }
        }

        let clamped_cx = match self.preview_anchor {
            NotchAnchor::CornerLeft => metrics::PUNCH_HOLE_SIDE_PAD + compact_w_dips * 0.5,
            NotchAnchor::CornerRight => {
                mon_w_dips - metrics::PUNCH_HOLE_SIDE_PAD - compact_w_dips * 0.5
            }
            NotchAnchor::Edge => {
                if (self.preview_offset - 0.5).abs() < 0.0005 {
                    mon_w_dips * 0.5
                } else {
                    raw_cx.clamp(min_cx, max_cx)
                }
            }
        };
        if (clamped_cx - *last_center_x_dip).abs() > 0.5 {
            self.dragged_since_unlock = true;
        }
        *last_center_x_dip = clamped_cx;
        *target_center_x_dip = clamped_cx;
    }

    /// Steps hold-to-unlock charge and fluid drag springs.
    /// Returns `(unlocked_now, still_animating)`.
    pub fn step(
        &mut self,
        now: Instant,
        dt: f32,
        anchor: NotchAnchor,
        offset: f32,
        mon_w_dips: f32,
        compact_w_dips: f32,
        floating_style: bool,
    ) -> (bool, bool) {
        let mut unlocked_now = false;
        let mut moving = false;

        match self.phase {
            NotchDragPhase::Charging {
                started,
                down_screen_x,
                ..
            } => {
                let elapsed = now.saturating_duration_since(started).as_secs_f32();
                if elapsed >= metrics::DRAG_UNLOCK_SECS {
                    let current_cx = notch_center_x(anchor, offset, mon_w_dips, compact_w_dips);
                    let grab_offset = down_screen_x - current_cx;
                    self.phase = NotchDragPhase::Dragging {
                        grab_offset_dip: grab_offset,
                        target_center_x_dip: current_cx,
                        last_center_x_dip: current_cx,
                    };
                    self.current_center_x.set(current_cx);
                    self.center_initialized = true;
                    self.charge = 0.0;
                    self.unlock_flash = 1.0;
                    self.preview_anchor = anchor;
                    self.preview_offset = offset;
                    // Tactile unlock impulse
                    if floating_style {
                        self.lift.velocity += 6.5;
                    } else {
                        self.sag.velocity += 48.0;
                    }
                    unlocked_now = true;
                } else if elapsed > metrics::DRAG_GRACE_SECS {
                    let raw = (elapsed - metrics::DRAG_GRACE_SECS)
                        / (metrics::DRAG_UNLOCK_SECS - metrics::DRAG_GRACE_SECS);
                    self.charge = (raw * raw * (3.0 - 2.0 * raw)).clamp(0.0, 1.0);
                } else {
                    self.charge = 0.0;
                }
                moving = true;
            }
            NotchDragPhase::Dragging { .. } => {
                self.charge = 0.0;
                moving = true;
            }
            NotchDragPhase::Idle => {
                if self.charge > 0.004 {
                    self.charge = (self.charge - dt * 5.0).max(0.0);
                    moving = true;
                } else {
                    self.charge = 0.0;
                }
            }
        }

        if self.unlock_flash > 0.004 {
            self.unlock_flash = (self.unlock_flash - dt * 3.8).max(0.0);
            moving = true;
        } else {
            self.unlock_flash = 0.0;
        }

        let target_cx = match self.phase {
            NotchDragPhase::Dragging {
                target_center_x_dip, ..
            } => target_center_x_dip,
            _ => notch_center_x(anchor, offset, mon_w_dips, compact_w_dips),
        };
        if !self.center_initialized {
            self.current_center_x.set(target_cx);
            self.center_initialized = true;
        } else {
            let (k, d) = if self.is_dragging() {
                (680.0, 44.0)
            } else {
                (380.0, 32.0)
            };
            moving |= self.current_center_x.step(target_cx, dt, k, d, 0.15);
        }

        let inst_vel = self.current_center_x.velocity;
        let dv = inst_vel - self.prev_vel_x;
        self.prev_vel_x = inst_vel;
        self.vel_x += (inst_vel - self.vel_x) * (1.0 - (-20.0 * dt).exp());
        let speed_norm = (self.vel_x.abs() / 1100.0).clamp(0.0, 1.0);
        let signed_norm = (self.vel_x / 900.0).clamp(-1.0, 1.0);
        let dragging = self.is_dragging();

        // Top Notch ("Mercury Surf") physics
        let wake_target = if dragging && !floating_style {
            signed_norm
        } else {
            0.0
        };
        let shear_target = if dragging && !floating_style {
            (self.vel_x * 0.012).clamp(-14.0, 14.0)
        } else {
            0.0
        };
        let sag_target = if dragging && !floating_style {
            5.0 + speed_norm * 3.0
        } else {
            0.0
        };
        moving |= self.wake.step(wake_target, dt, 190.0, 16.0, 0.005);
        moving |= self.shear.step(shear_target, dt, 240.0, 18.0, 0.05);
        moving |= self.sag.step(sag_target, dt, 220.0, 18.0, 0.05);
        moving |= self.squash.step(0.0, dt, 260.0, 20.0, 0.005);

        // Floating Pill ("Tethered Gel Droplet") physics
        let lift_target = if dragging && floating_style { 1.0 } else { 0.0 };
        let stretch_target = if dragging && floating_style {
            signed_norm * 0.85
        } else {
            0.0
        };
        let swing_target = if dragging && floating_style {
            (-signed_norm * 0.068).clamp(-0.085, 0.085)
        } else {
            0.0
        };
        let tether_target = if dragging && floating_style { 1.0 } else { 0.0 };
        let guide_target = if dragging && floating_style { 1.0 } else { 0.0 };
        let anchor_dx_target = if dragging && floating_style {
            (self.vel_x * 0.032).clamp(-34.0, 34.0)
        } else {
            0.0
        };
        if dragging && floating_style {
            self.swing_angle.velocity += (-dv * 0.00045).clamp(-1.4, 1.4);
            self.stretch.velocity += (dv * 0.0008).clamp(-2.5, 2.5);
        }
        moving |= self.lift.step(lift_target, dt, 280.0, 22.0, 0.005);
        moving |= self.stretch.step(stretch_target, dt, 260.0, 19.0, 0.005);
        moving |= self.swing_angle.step(swing_target, dt, 150.0, 11.5, 0.002);
        moving |= self.tether_anchor_dx.step(anchor_dx_target, dt, 180.0, 16.0, 0.1);
        moving |= self.tether_alpha.step(tether_target, dt, 260.0, 28.0, 0.005);
        moving |= self.guide_alpha.step(guide_target, dt, 220.0, 26.0, 0.005);
        let center_target = if dragging && self.center_locked { 1.0 } else { 0.0 };
        moving |= self.center_guide_alpha.step(center_target, dt, 280.0, 26.0, 0.005);

        (unlocked_now, moving || self.is_visual_active())
    }
}

/// Allowed horizontal center range `(min_cx, max_cx)` in monitor DIPs for top-edge sliding.
pub fn sliding_center_bounds(mon_w_dips: f32, shell_w_dips: f32) -> (f32, f32) {
    let margin = metrics::CORNER_EXCLUSION_MARGIN;
    let half = shell_w_dips * 0.5;
    let min_cx = margin + half;
    let max_cx = mon_w_dips - margin - half;
    if min_cx > max_cx {
        let mid = mon_w_dips * 0.5;
        (mid, mid)
    } else {
        (min_cx, max_cx)
    }
}

/// Computes the compact shell's horizontal center X in monitor DIPs.
pub fn notch_center_x(
    anchor: NotchAnchor,
    offset: f32,
    mon_w_dips: f32,
    compact_w_dips: f32,
) -> f32 {
    match anchor {
        NotchAnchor::CornerLeft => metrics::PUNCH_HOLE_SIDE_PAD + compact_w_dips * 0.5,
        NotchAnchor::CornerRight => {
            mon_w_dips - metrics::PUNCH_HOLE_SIDE_PAD - compact_w_dips * 0.5
        }
        NotchAnchor::Edge => {
            let (min_cx, max_cx) = sliding_center_bounds(mon_w_dips, compact_w_dips);
            min_cx + (max_cx - min_cx) * offset.clamp(0.0, 1.0)
        }
    }
}

/// Computes the shell's left X in monitor DIPs with **monotonic** anchor-preserving clamping on expand.
/// Interpolates directly from compact start X to the final clamped expanded X using `shell_w_dips`
/// so neither edge ever hits an invisible wall mid-animation or changes direction (zero stutter).
pub fn target_shell_x_dips(
    anchor: NotchAnchor,
    offset: f32,
    mon_w_dips: f32,
    compact_w_dips: f32,
    shell_w_dips: f32,
    final_panel_w_dips: f32,
    expand_progress: f32,
    override_center_x: Option<f32>,
) -> f32 {
    if let Some(cx) = override_center_x {
        let pad = if anchor == NotchAnchor::Edge { metrics::EXPANDED_EDGE_PAD } else { metrics::PUNCH_HOLE_SIDE_PAD };
        let min_x = pad;
        let max_x = (mon_w_dips - pad - shell_w_dips).max(min_x);
        return (cx - shell_w_dips * 0.5).clamp(min_x, max_x);
    }

    // Both directions share the same outside edge throughout a corner morph.
    if anchor != NotchAnchor::Edge {
        let pad = metrics::PUNCH_HOLE_SIDE_PAD
            + (metrics::EXPANDED_EDGE_PAD - metrics::PUNCH_HOLE_SIDE_PAD)
                * expand_progress.clamp(0.0, 1.0);
        let max_x = (mon_w_dips - shell_w_dips).max(0.0);
        return match anchor {
            NotchAnchor::CornerLeft => pad.min(max_x),
            NotchAnchor::CornerRight => (max_x - pad).max(0.0),
            NotchAnchor::Edge => unreachable!(),
        };
    }

    if expand_progress <= 0.001 {
        let cx = notch_center_x(anchor, offset, mon_w_dips, shell_w_dips);
        let min_x = metrics::EXPANDED_EDGE_PAD;
        let max_x = (mon_w_dips - metrics::EXPANDED_EDGE_PAD - shell_w_dips).max(min_x);
        return (cx - shell_w_dips * 0.5).clamp(min_x, max_x);
    }

    let end_anchor_cx = notch_center_x(anchor, offset, mon_w_dips, compact_w_dips);
    if expand_progress >= 0.999 {
        let min_x = metrics::EXPANDED_EDGE_PAD;
        let max_x = (mon_w_dips - metrics::EXPANDED_EDGE_PAD - shell_w_dips).max(min_x);
        return (end_anchor_cx - shell_w_dips * 0.5).clamp(min_x, max_x);
    }

    let start_x = {
        let cx = notch_center_x(anchor, offset, mon_w_dips, compact_w_dips);
        let min_x = metrics::EXPANDED_EDGE_PAD;
        let max_x = (mon_w_dips - metrics::EXPANDED_EDGE_PAD - compact_w_dips).max(min_x);
        (cx - compact_w_dips * 0.5).clamp(min_x, max_x)
    };

    let end_min_x = metrics::EXPANDED_EDGE_PAD;
    let end_max_x = (mon_w_dips - metrics::EXPANDED_EDGE_PAD - final_panel_w_dips).max(end_min_x);
    let end_x = (end_anchor_cx - final_panel_w_dips * 0.5).clamp(end_min_x, end_max_x);

    let denom = final_panel_w_dips - compact_w_dips;
    let t = if denom.abs() > 0.5 {
        ((shell_w_dips - compact_w_dips) / denom).clamp(0.0, 1.0)
    } else {
        expand_progress.clamp(0.0, 1.0)
    };
    let interp_x = start_x + (end_x - start_x) * t;
    let cur_max_x = (mon_w_dips - shell_w_dips).max(0.0);
    interp_x.clamp(0.0, cur_max_x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_center_maps_continuously_and_respects_corner_exclusion() {
        let mon_w = 1920.0;
        let cw = 172.0;
        let (min_cx, max_cx) = sliding_center_bounds(mon_w, cw);
        assert_eq!(min_cx, metrics::CORNER_EXCLUSION_MARGIN + cw * 0.5);
        assert_eq!(max_cx, mon_w - metrics::CORNER_EXCLUSION_MARGIN - cw * 0.5);
        assert!((notch_center_x(NotchAnchor::Edge, 0.5, mon_w, cw) - mon_w * 0.5).abs() < 0.01);
        assert!((notch_center_x(NotchAnchor::Edge, 0.0, mon_w, cw) - min_cx).abs() < 0.01);
        assert!((notch_center_x(NotchAnchor::Edge, 1.0, mon_w, cw) - max_cx).abs() < 0.01);
    }

    #[test]
    fn expanded_panel_clamps_inward_without_clipping_screen_edges() {
        let mon_w = 1920.0;
        let exp_w = 730.0;
        let left_x = target_shell_x_dips(
            NotchAnchor::CornerLeft,
            0.0,
            mon_w,
            24.0,
            exp_w,
            exp_w,
            1.0,
            None,
        );
        assert_eq!(left_x, metrics::EXPANDED_EDGE_PAD);

        // Near-left edge expands monotonically from Frame 0 with zero direction reversal.
        let mut prev_x = target_shell_x_dips(
            NotchAnchor::Edge,
            0.0,
            mon_w,
            172.0,
            172.0,
            exp_w,
            0.0,
            None,
        );
        let mut prev_r = prev_x + 172.0;
        for step in 1..=10 {
            let w = 172.0 + (exp_w - 172.0) * (step as f32 / 10.0);
            let x = target_shell_x_dips(
                NotchAnchor::Edge,
                0.0,
                mon_w,
                172.0,
                w,
                exp_w,
                step as f32 / 10.0,
                None,
            );
            assert!(x <= prev_x + 0.01, "left edge must move monotonically");
            assert!(x + w >= prev_r - 0.01, "right edge must move monotonically");
            prev_x = x;
            prev_r = x + w;
        }
        assert_eq!(prev_x, metrics::EXPANDED_EDGE_PAD);

        let right_x = target_shell_x_dips(
            NotchAnchor::CornerRight,
            1.0,
            mon_w,
            24.0,
            exp_w,
            exp_w,
            1.0,
            None,
        );
        assert_eq!(right_x, mon_w - metrics::EXPANDED_EDGE_PAD - exp_w);

        let near_left = target_shell_x_dips(
            NotchAnchor::Edge,
            0.0,
            mon_w,
            172.0,
            exp_w,
            exp_w,
            1.0,
            None,
        );
        assert_eq!(near_left, metrics::EXPANDED_EDGE_PAD);

        let center_x = target_shell_x_dips(
            NotchAnchor::Edge,
            0.5,
            mon_w,
            172.0,
            exp_w,
            exp_w,
            1.0,
            None,
        );
        assert!((center_x - (mon_w - exp_w) * 0.5).abs() < 0.01);
    }

    #[test]
    fn corner_bloom_and_expansion_keep_the_outside_edge_anchored() {
        let monitor = 1920.0;
        for width in [24.0, 76.0, 172.0, 400.0] {
            let left = target_shell_x_dips(
                NotchAnchor::CornerLeft, 0.0, monitor, 24.0, width, width, 0.0, None,
            );
            let right = target_shell_x_dips(
                NotchAnchor::CornerRight, 1.0, monitor, 24.0, width, width, 0.0, None,
            );
            assert_eq!(left, metrics::PUNCH_HOLE_SIDE_PAD);
            assert!((right + width - (monitor - metrics::PUNCH_HOLE_SIDE_PAD)).abs() < 0.01);
        }
        for progress in [0.0, 0.2, 0.5, 0.8, 1.0] {
            let width = 24.0 + 706.0 * progress;
            let opening = target_shell_x_dips(
                NotchAnchor::CornerRight, 1.0, monitor, 24.0, width, 730.0, progress, None,
            );
            let closing = target_shell_x_dips(
                NotchAnchor::CornerRight, 1.0, monitor, 24.0, width, width, progress, None,
            );
            assert_eq!(opening, closing);
        }
    }

    #[test]
    fn corner_detent_snaps_on_push_and_detaches_on_inward_pull() {
        let mut drag = NotchDragState::new();
        drag.phase = NotchDragPhase::Dragging {
            grab_offset_dip: 0.0,
            target_center_x_dip: 142.0,
            last_center_x_dip: 142.0,
        };
        let mon_w = 1920.0;
        let cw = 172.0;
        let (min_cx, _) = sliding_center_bounds(mon_w, cw);

        // Push gently inside exclusion limit -> still Edge
        drag.update_drag_pointer(min_cx - 8.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_anchor, NotchAnchor::Edge);

        // Push past detent threshold -> snaps to CornerLeft
        drag.update_drag_pointer(min_cx - metrics::CORNER_DETENT_PUSH - 2.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_anchor, NotchAnchor::CornerLeft);

        // Pull slightly inward (< pull threshold) -> stays sticky in CornerLeft
        drag.update_drag_pointer(min_cx + 10.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_anchor, NotchAnchor::CornerLeft);

        // Pull firmly inward (> pull threshold) -> detaches back to Edge
        drag.update_drag_pointer(min_cx + metrics::CORNER_DETENT_PULL + 5.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_anchor, NotchAnchor::Edge);

        // Dragging near monitor center auto-aligns cleanly to offset 0.5
        drag.update_drag_pointer(mon_w * 0.5 + metrics::CENTER_SNAP_THRESHOLD - 2.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_anchor, NotchAnchor::Edge);
        assert_eq!(drag.preview_offset, 0.5);
        assert!(drag.center_locked);
        assert!(drag.unlock_flash >= 0.7);

        // Moving slightly outside snap-in threshold (< release threshold) stays locked to center
        drag.update_drag_pointer(mon_w * 0.5 + metrics::CENTER_SNAP_THRESHOLD + 4.0, mon_w, cw, 0.016);
        assert_eq!(drag.preview_offset, 0.5);
        assert!(drag.center_locked);

        // Pulling firmly past release threshold cleanly unlocks from center
        drag.update_drag_pointer(mon_w * 0.5 + metrics::CENTER_SNAP_RELEASE + 4.0, mon_w, cw, 0.016);
        assert!(!drag.center_locked);
        assert!(drag.preview_offset > 0.5);
    }

    #[test]
    fn compact_lyric_resize_near_edge_never_teleports() {
        let mon_w = 1920.0;
        // Left edge: pill is still 360 wide while target lyric jumped to 640.
        let x_before = target_shell_x_dips(
            NotchAnchor::Edge,
            0.0,
            mon_w,
            360.0,
            360.0,
            360.0,
            0.0,
            None,
        );
        let x_frame0 = target_shell_x_dips(
            NotchAnchor::Edge,
            0.0,
            mon_w,
            640.0,
            360.0,
            360.0,
            0.0,
            None,
        );
        assert!((x_before - metrics::CORNER_EXCLUSION_MARGIN).abs() < 0.01);
        assert_eq!(x_before, x_frame0);

        // Right edge: outside right edge stays anchored as width springs 360 -> 640.
        let mut prev_right: Option<f32> = None;
        for w in [360.0, 420.0, 500.0, 580.0, 640.0] {
            let x = target_shell_x_dips(
                NotchAnchor::Edge,
                1.0,
                mon_w,
                640.0,
                w,
                w,
                0.0,
                None,
            );
            let right = x + w;
            assert!((right - (mon_w - metrics::CORNER_EXCLUSION_MARGIN)).abs() < 0.01);
            if let Some(pr) = prev_right {
                assert!((right - pr).abs() < 0.01);
            }
            prev_right = Some(right);
        }
    }

    #[test]
    fn expanded_tab_switch_near_edge_is_continuous() {
        let mon_w = 1920.0;
        let compact_w = 172.0;
        for offset in [0.0, 0.25, 0.75, 1.0] {
            // Narrow -> wide: frame 0 (still 540 wide) must not jump when final_panel_w jumps to 760.
            let x_settled_narrow = target_shell_x_dips(
                NotchAnchor::Edge,
                offset,
                mon_w,
                compact_w,
                540.0,
                540.0,
                1.0,
                None,
            );
            let x_frame0_wide = target_shell_x_dips(
                NotchAnchor::Edge,
                offset,
                mon_w,
                compact_w,
                540.0,
                760.0,
                1.0,
                None,
            );
            assert!(
                (x_settled_narrow - x_frame0_wide).abs() < 0.001,
                "offset={offset}: narrow->wide frame 0 jumped {x_settled_narrow} -> {x_frame0_wide}"
            );

            // Wide -> narrow: frame 0 (still 760 wide) must not jump when final_panel_w jumps to 540.
            let x_settled_wide = target_shell_x_dips(
                NotchAnchor::Edge,
                offset,
                mon_w,
                compact_w,
                760.0,
                760.0,
                1.0,
                None,
            );
            let x_frame0_narrow = target_shell_x_dips(
                NotchAnchor::Edge,
                offset,
                mon_w,
                compact_w,
                760.0,
                540.0,
                1.0,
                None,
            );
            assert!(
                (x_settled_wide - x_frame0_narrow).abs() < 0.001,
                "offset={offset}: wide->narrow frame 0 jumped {x_settled_wide} -> {x_frame0_narrow}"
            );
        }
    }
}
