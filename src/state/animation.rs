const SELECTION_LEAD_STIFFNESS: f32 = 680.0;
const SELECTION_LEAD_DAMPING: f32 = 46.0;
const SELECTION_TRAIL_STIFFNESS: f32 = 340.0;
const SELECTION_TRAIL_DAMPING: f32 = 32.0;
pub(super) const SETTINGS_SELECTION_EPSILON: f32 = 0.0015;

/// Dual-edge selection indicator where the leading edge heading toward the
/// target travels slightly faster than the trailing edge, producing a smooth
/// elastic stretch on every move and reversal.
#[derive(Debug, Clone, Copy)]
pub struct StretchyPill {
    pub start: Spring,
    pub end: Spring,
}

impl StretchyPill {
    pub const fn new(start: f32, end: f32) -> Self {
        Self {
            start: Spring::new(start),
            end: Spring::new(end),
        }
    }

    pub fn set(&mut self, start: f32, end: f32) {
        self.start.set(start);
        self.end.set(end);
    }

    pub fn is_moving(&self, target_start: f32, target_end: f32, eps: f32) -> bool {
        self.start.is_moving(target_start, eps) || self.end.is_moving(target_end, eps)
    }

    pub fn step(&mut self, target_start: f32, target_end: f32, dt: f32, eps: f32) -> bool {
        let delta_center = (target_start + target_end) - (self.start.value + self.end.value);
        let (sk, sd, ek, ed) = if delta_center >= 0.0 {
            (
                SELECTION_TRAIL_STIFFNESS,
                SELECTION_TRAIL_DAMPING,
                SELECTION_LEAD_STIFFNESS,
                SELECTION_LEAD_DAMPING,
            )
        } else {
            (
                SELECTION_LEAD_STIFFNESS,
                SELECTION_LEAD_DAMPING,
                SELECTION_TRAIL_STIFFNESS,
                SELECTION_TRAIL_DAMPING,
            )
        };
        let moved_start = self.start.step(target_start, dt, sk, sd, eps);
        let moved_end = self.end.step(target_end, dt, ek, ed, eps);
        moved_start || moved_end
    }

    pub fn span(&self) -> (f32, f32) {
        (self.start.value, self.end.value.max(self.start.value))
    }

    pub fn center_slot(&self) -> f32 {
        (self.start.value + self.end.value - 1.0) * 0.5
    }
}

/// Damped harmonic spring for natural, smooth UI motion across any refresh rate.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
}

impl Spring {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    pub fn set(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
    }

    pub fn is_moving(&self, target: f32, eps: f32) -> bool {
        (target - self.value).abs() > eps || self.velocity.abs() > eps * 8.0
    }

    /// Advances the spring toward `target` using sub-stepped semi-implicit Euler integration.
    pub fn step(
        &mut self,
        target: f32,
        dt: f32,
        stiffness: f32,
        damping: f32,
        eps: f32,
    ) -> bool {
        if !self.is_moving(target, eps) {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }
        let steps = ((dt / 0.006).ceil() as u32).clamp(1, 16);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let accel = stiffness * (target - self.value) - damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        if !self.is_moving(target, eps) {
            self.value = target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Spring-driven liquid slider state: weighted fill level plus a velocity-coupled
/// meniscus wave so drags, scroll steps, and hardware keys feel like dense liquid.
#[derive(Debug, Clone, Copy)]
pub struct FluidSliderState {
    pub level: Spring,
    /// Symmetric crest/trough deflection (`-1.0..=1.0`, positive = center crests up).
    pub wave: Spring,
    /// Subtle horizontal slosh tilt (`-1.0..=1.0`) for organic asymmetry during quick flicks.
    pub tilt: Spring,
    /// Current fill speed (`units/sec`) used to drive subtle internal specular shimmer.
    pub speed: f32,
    /// Phase (`0..2π`) advancing only while the slider is moving.
    pub shimmer_phase: f32,
    /// Last frame's level velocity for impulse injection.
    prev_vel: f32,
}

impl FluidSliderState {
    pub const fn new(initial: f32) -> Self {
        Self {
            level: Spring::new(initial),
            wave: Spring::new(0.0),
            tilt: Spring::new(0.0),
            speed: 0.0,
            shimmer_phase: 0.0,
            prev_vel: 0.0,
        }
    }

    pub fn is_moving(&self, target: f32) -> bool {
        self.level.is_moving(target, 0.0012)
            || self.wave.is_moving(0.0, 0.004)
            || self.tilt.is_moving(0.0, 0.004)
            || self.speed > 0.02
    }

    /// Advances the fluid slider physics. Returns `true` while any component is still moving.
    pub fn step(&mut self, target: f32, dt: f32, dragging: bool, oled_t: f32) -> bool {
        let dt_c = dt.clamp(0.0, 0.05);
        if dt_c <= 0.0 {
            return self.is_moving(target);
        }

        // Slightly stiffer while actively dragging so pointer tracking stays snappy.
        let (lvl_k, lvl_d) = if dragging {
            (720.0, 44.0)
        } else {
            (400.0, 32.0)
        };
        let mut moving = self.level.step(target, dt_c, lvl_k, lvl_d, 0.0012);

        // Compute acceleration/velocity impulse into the meniscus wave.
        let vel = self.level.velocity;
        let dv = vel - self.prev_vel;
        self.prev_vel = vel;

        // Dragging up (vel > 0) crests the center upward; stopping adds a subtle reverse ripple.
        let impulse = (vel * 0.68 + dv * 0.14).clamp(-5.2, 5.2);
        self.wave.velocity += impulse * 22.0 * dt_c;
        self.tilt.velocity += (dv * 0.22).clamp(-3.8, 3.8) * 16.0 * dt_c;
        self.wave.value = self.wave.value.clamp(-1.45, 1.45);
        self.tilt.value = self.tilt.value.clamp(-1.0, 1.0);

        // Keep OLED crisp and responsive, just slightly tighter than Liquid Glass.
        let oled = oled_t.clamp(0.0, 1.0);
        let wave_k = 175.0 + oled * 18.0;
        let wave_d = 9.2 + oled * 1.4;
        let tilt_k = 135.0 + oled * 15.0;
        let tilt_d = 8.4 + oled * 1.0;

        moving |= self.wave.step(0.0, dt_c, wave_k, wave_d, 0.004);
        moving |= self.tilt.step(0.0, dt_c, tilt_k, tilt_d, 0.004);

        let target_speed = vel.abs().clamp(0.0, 4.0);
        self.speed += (target_speed - self.speed) * (1.0 - (-12.0 * dt_c).exp());
        if self.speed < 0.015 {
            self.speed = 0.0;
        } else {
            moving = true;
            self.shimmer_phase =
                (self.shimmer_phase + dt_c * (2.6 + self.speed * 1.4)) % std::f32::consts::TAU;
        }

        moving
    }
}

/// Smoothly damped pixel scroll offset for a scrollable list or panel.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScrollState {
    pub target: f32,
    pub anim: f32,
    pub max: f32,
}

impl ScrollState {
    pub const fn new() -> Self {
        Self {
            target: 0.0,
            anim: 0.0,
            max: 0.0,
        }
    }

    pub fn step(&mut self, factor: f32) -> bool {
        let prev = self.anim;
        self.anim += (self.target - self.anim) * factor;
        if (self.anim - self.target).abs() <= 0.25 {
            self.anim = self.target;
        }
        (self.anim - prev).abs() > 0.01
    }
}
