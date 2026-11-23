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
