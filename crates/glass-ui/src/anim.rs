//! Animation primitives. Time is supplied by the caller so tests are deterministic.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    pub t: f32, // 0..=1 progress
    pub dur_ms: f32,
    pub reverse: bool,
}
impl Tween {
    pub fn new(dur_ms: f32) -> Self {
        Self { t: 0.0, dur_ms, reverse: false }
    }
    pub fn done_at(dur_ms: f32, end: f32) -> Self {
        Self { t: end, dur_ms, reverse: false }
    }
    /// Advance by dt milliseconds toward `target` (0 or 1). `instant` snaps (reduced motion).
    pub fn step(&mut self, dt_ms: f32, target: f32, instant: bool) {
        if instant || self.dur_ms <= 0.0 {
            self.t = target;
            return;
        }
        let d = dt_ms / self.dur_ms;
        if self.t < target {
            self.t = (self.t + d).min(target);
        } else {
            self.t = (self.t - d).max(target);
        }
    }
    pub fn eased(&self) -> f32 {
        ease_out_cubic(self.t)
    }
    pub fn animating(&self, target: f32) -> bool {
        (self.t - target).abs() > 1e-4
    }
}
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How windows appear, leave and minimize.
pub mod effect {
    /// Grows out of (and shrinks into) its taskbar icon.
    pub const GENIE: usize = 0;
    /// Scales gently about its own centre.
    pub const ZOOM: usize = 1;
    pub const FADE: usize = 2;
    pub const SLIDE: usize = 3;
    /// A bigger, springy scale.
    pub const POP: usize = 4;
    pub const NONE: usize = 5;
    pub const NAMES: [&str; 6] = ["From the taskbar", "Zoom", "Fade", "Slide up", "Pop", "None"];
}
/// What a taskbar icon does under the pointer.
pub mod hover {
    pub const MAGNIFY: usize = 0;
    pub const LIFT: usize = 1;
    pub const GLOW: usize = 2;
    pub const NONE: usize = 3;
    pub const NAMES: [&str; 4] = ["Magnify", "Lift", "Glow", "None"];
}

/// An animation pack: a name, what it feels like, window effect, speed, bounciness, hover effect, press feedback.
pub const PACKS: [(&str, &str, usize, f32, f32, usize, bool); 6] = [
    ("Glass", "Fluid and lively: windows flow from the taskbar", effect::GENIE, 1.0, 1.0, hover::MAGNIFY, true),
    ("Snappy", "Quick and tight, no overshoot to wait for", effect::ZOOM, 1.6, 0.35, hover::LIFT, true),
    ("Bouncy", "Playful, springy pops", effect::POP, 0.9, 2.0, hover::MAGNIFY, true),
    ("Calm", "Slow, soft fades", effect::FADE, 0.65, 0.0, hover::GLOW, false),
    ("Slide", "Windows rise into place", effect::SLIDE, 1.15, 0.7, hover::LIFT, true),
    ("Minimal", "Nothing moves; changes are immediate", effect::NONE, 2.0, 0.0, hover::NONE, false),
];

static SPEED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0
static BOUNCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);
/// The session's animation speed and bounciness (settings), applied by every spring.
pub fn set_motion(speed: f32, bounce: f32) {
    SPEED.store(speed.clamp(0.25, 3.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
    BOUNCE.store(bounce.clamp(0.0, 2.5).to_bits(), std::sync::atomic::Ordering::Relaxed);
}
fn motion() -> (f32, f32) {
    let get = |a: &std::sync::atomic::AtomicU32| f32::from_bits(a.load(std::sync::atomic::Ordering::Relaxed));
    (get(&SPEED), get(&BOUNCE))
}
/// The scale of a pop-up (menu, panel) at animation position `x`, for a window effect; `from` is the usual starting scale.
pub fn popup_scale(effect_id: usize, from: f32, x: f32) -> f32 {
    let from = match effect_id {
        effect::FADE | effect::NONE => 1.0,
        effect::POP => 1.0 - (1.0 - from) * 2.2,
        _ => from,
    };
    from + (1.0 - from) * x.clamp(0.0, 1.06)
}

/// Damped spring. Changing `target` mid-flight keeps position AND velocity, so interrupted
/// animations (open then immediately close, hover in/out) stay smooth instead of jumping.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    /// Natural frequency in rad/s (higher = faster).
    pub omega: f32,
    /// Damping ratio: <1 overshoots slightly (lively), 1 = critically damped (no overshoot).
    pub zeta: f32,
}

/// Lively but controlled: ~1 overshoot of about 3%, settles in roughly 0.35 s.
pub const SPRING_POP: (f32, f32) = (26.0, 0.72);
/// No overshoot, for things that must not bounce past their end (closing, fades).
pub const SPRING_SMOOTH: (f32, f32) = (30.0, 1.0);
/// Quick and playful, for hover magnification.
pub const SPRING_HOVER: (f32, f32) = (38.0, 0.6);

impl Spring {
    pub fn new(x: f32, (omega, zeta): (f32, f32)) -> Self {
        Self { x, v: 0.0, target: x, omega, zeta }
    }
    /// Advance by `dt_ms`. `instant` snaps to the target (reduced motion).
    pub fn step(&mut self, dt_ms: f32, instant: bool) {
        if instant {
            self.x = self.target;
            self.v = 0.0;
            return;
        }
        // Fixed 4 ms substeps keep the semi-implicit Euler integration stable at any frame time.
        let mut left = (dt_ms / 1000.0).clamp(0.0, 2.0);
        let (speed, bounce) = motion();
        let omega = self.omega * speed;
        // bounciness scales how far a lively spring is from critical damping
        let zeta = if self.zeta < 1.0 { (1.0 - (1.0 - self.zeta) * bounce).clamp(0.25, 1.0) } else { self.zeta };
        let (k, c) = (omega * omega, 2.0 * zeta * omega);
        while left > 0.0 {
            let h = left.min(0.004);
            let a = -k * (self.x - self.target) - c * self.v;
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
        if !self.animating() {
            self.x = self.target;
            self.v = 0.0;
        }
    }
    pub fn animating(&self) -> bool {
        (self.x - self.target).abs() > 1e-3 || self.v.abs() > 1e-2
    }
    /// Position clamped to 0..=1 (for alpha/blend factors that must not overshoot).
    pub fn unit(&self) -> f32 {
        self.x.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod spring_tests {
    use super::*;

    fn run(s: &mut Spring, ms: f32) -> f32 {
        let mut peak = s.x;
        let mut t = 0.0;
        while t < ms {
            s.step(16.667, false);
            peak = peak.max(s.x);
            t += 16.667;
        }
        peak
    }

    #[test]
    fn converges_and_settles() {
        let mut s = Spring::new(0.0, SPRING_POP);
        s.target = 1.0;
        run(&mut s, 1500.0);
        assert!(!s.animating() && s.x == 1.0 && s.v == 0.0);
    }

    #[test]
    fn underdamped_overshoots_critical_does_not() {
        let mut pop = Spring::new(0.0, SPRING_POP);
        pop.target = 1.0;
        assert!(run(&mut pop, 1000.0) > 1.005, "SPRING_POP should overshoot slightly");
        let mut smooth = Spring::new(0.0, SPRING_SMOOTH);
        smooth.target = 1.0;
        assert!(run(&mut smooth, 1000.0) <= 1.001, "critically damped must not overshoot");
    }

    #[test]
    fn retargeting_keeps_position_and_velocity() {
        let mut s = Spring::new(0.0, SPRING_POP);
        s.target = 1.0;
        run(&mut s, 100.0);
        let (x, v) = (s.x, s.v);
        assert!(v > 0.5, "should be moving fast mid-flight, v={v}");
        s.target = 0.0; // interrupt
        assert_eq!((s.x, s.v), (x, v), "retargeting must not reset state");
        s.step(16.667, false);
        assert!((s.x - x).abs() < 0.2, "no position jump after retarget");
        run(&mut s, 1500.0);
        assert!(s.x == 0.0);
    }

    #[test]
    fn stable_at_huge_frame_times_and_instant_snaps() {
        let mut s = Spring::new(0.0, SPRING_HOVER);
        s.target = 1.0;
        s.step(5000.0, false);
        assert!(s.x.is_finite() && (s.x - 1.0).abs() < 1e-3);
        let mut r = Spring::new(0.0, SPRING_POP);
        r.target = 1.0;
        r.step(16.0, true);
        assert!(r.x == 1.0 && !r.animating());
    }
}
