//! Frame timings: how long each part of putting a picture on the screen takes, and how long the pointer waited. Rolled
//! up every few seconds into a short report for the log and for Settings > About (and the optional readout).
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Phase {
    /// The desktop's own drawing (windows' frames, taskbar, panels) on the processor.
    Shell = 0,
    /// Putting that and the apps' frames together on the graphics card.
    Compose = 1,
    /// Handing the picture to the screen.
    Present = 2,
    /// From the pointer moving to the screen being told about it.
    Pointer = 3,
}
const NAMES: [&str; 4] = ["Desktop drawing", "Composing", "Showing", "Pointer wait"];
const EVERY: Duration = Duration::from_secs(5);

pub struct Times {
    samples: [Vec<f32>; 4],
    since: Instant,
    /// The last report, one line per part.
    pub report: Vec<String>,
    /// Turns of the display loop a second, as last counted (set by the compositor just before a report).
    pub wakeups: f32,
}

impl Default for Times {
    fn default() -> Times {
        Times { samples: Default::default(), since: Instant::now(), report: vec![], wakeups: 0.0 }
    }
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted.get(((sorted.len() as f32 - 1.0) * p).round() as usize).copied().unwrap_or(0.0)
}

impl Times {
    pub fn add(&mut self, phase: Phase, d: Duration) {
        let v = &mut self.samples[phase as usize];
        if v.len() < 5000 {
            v.push(d.as_secs_f32() * 1000.0);
        }
    }
    pub fn since_roll(&self) -> f32 {
        self.since.elapsed().as_secs_f32()
    }
    /// The report now (by hand and in tests).
    pub fn force_roll(&mut self) {
        self.since = Instant::now() - EVERY;
        self.roll();
    }
    /// Once every few seconds: the report for what happened since the last one (nothing when nothing was drawn).
    pub fn roll(&mut self) -> bool {
        if self.since.elapsed() < EVERY {
            return false;
        }
        self.since = Instant::now();
        let mut lines = vec![];
        for (name, v) in NAMES.iter().zip(self.samples.iter_mut()) {
            if v.is_empty() {
                continue;
            }
            v.sort_by(|a, b| a.total_cmp(b));
            lines.push(format!("{name}: {:.1} ms typical, 95% under {:.1}, slowest {:.1} ({} times)", percentile(v, 0.5), percentile(v, 0.95), v[v.len() - 1], v.len()));
            v.clear();
        }
        if self.wakeups > 0.0 {
            lines.push(format!("Wake-ups: {:.0} a second", self.wakeups));
        }
        let changed = lines != self.report && !lines.is_empty();
        if !lines.is_empty() {
            self.report = lines;
        }
        changed
    }
}

/// How far animations step for the frame about to be drawn, given the time since the last drawing (`raw_ms`), the
/// screen's refresh period, and whether the last frame was part of an animation.
///
/// Every frame reaches the screen on a refresh, so what the eye sees advances by whole refresh periods: stepping by the
/// loop's own, jittery measure of time makes motion uneven (a frame drawn 2 ms late moves 2 ms further, then the next
/// one 2 ms less). After a rest, the first frame of an animation steps one period instead of all the idle time, so
/// motion starts smoothly instead of with a jump.
pub fn paced_dt(raw_ms: f32, period_ms: f32, was_animating: bool) -> f32 {
    if !(period_ms.is_finite() && period_ms > 1.0) {
        return raw_ms.min(50.0);
    }
    if !was_animating {
        return period_ms;
    }
    let periods = (raw_ms / period_ms).round().clamp(1.0, (50.0 / period_ms).floor().max(1.0));
    periods * period_ms
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_report_names_typical_and_slowest() {
        let mut t = Times::default();
        for ms in [1, 2, 3, 4, 100] {
            t.add(Phase::Shell, Duration::from_millis(ms));
        }
        t.since = Instant::now() - EVERY;
        assert!(t.roll());
        assert!(t.report.len() == 1 && t.report[0].contains("3.0 ms typical") && t.report[0].contains("slowest 100.0"), "{:?}", t.report);
        assert!(!t.roll(), "not again at once");
    }

    #[test]
    fn animation_steps_are_whole_refresh_periods() {
        let p = 1000.0 / 60.0;
        assert_eq!(super::paced_dt(15.1, p, true), p, "a frame drawn a little early still shows one refresh later");
        assert_eq!(super::paced_dt(18.9, p, true), p, "or a little late");
        assert_eq!(super::paced_dt(31.0, p, true), 2.0 * p, "a missed refresh counts twice");
        assert_eq!(super::paced_dt(400.0, p, true), 3.0 * p, "never more than 50 ms");
        assert_eq!(super::paced_dt(2000.0, p, false), p, "after a rest an animation starts with one step");
        assert_eq!(super::paced_dt(7.0, 1000.0 / 144.0, true), 1000.0 / 144.0);
        assert_eq!(super::paced_dt(80.0, 0.0, true), 50.0, "unknown refresh: as measured, at most 50 ms");
    }
}
