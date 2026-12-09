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
    /// Set by the compositor while a window is being moved: drawing and composing are then also counted apart, with
    /// the bytes sent to the graphics card, since moving a window is where lag shows most.
    pub moving: bool,
    moved: [Vec<f32>; 2],
    moved_mb: Vec<f32>,
    /// The last report's lines about moving a window (kept until another window is moved).
    moved_report: Vec<String>,
    since: Instant,
    /// The last report, one line per part.
    pub report: Vec<String>,
    /// Turns of the display loop a second, as last counted (set by the compositor just before a report).
    pub wakeups: f32,
}

impl Default for Times {
    fn default() -> Times {
        Times { samples: Default::default(), moving: false, moved: Default::default(), moved_mb: vec![], moved_report: vec![], since: Instant::now(), report: vec![], wakeups: 0.0 }
    }
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    sorted.get(((sorted.len() as f32 - 1.0) * p).round() as usize).copied().unwrap_or(0.0)
}

impl Times {
    pub fn add(&mut self, phase: Phase, d: Duration) {
        let v = &mut self.samples[phase as usize];
        let ms = d.as_secs_f32() * 1000.0;
        if v.len() < 5000 {
            v.push(ms);
        }
        if self.moving && (phase as usize) < 2 && self.moved[phase as usize].len() < 5000 {
            self.moved[phase as usize].push(ms);
        }
    }
    /// Bytes of pixels sent to the graphics card for one frame (counted while a window is moved).
    pub fn add_uploaded(&mut self, bytes: u64) {
        if self.moving && self.moved_mb.len() < 5000 {
            self.moved_mb.push(bytes as f32 / 1e6);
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
        if !self.moved[0].is_empty() || !self.moved[1].is_empty() {
            let mut parts = vec![];
            for (name, v) in ["drawing", "composing"].iter().zip(self.moved.iter_mut()) {
                if v.is_empty() {
                    continue;
                }
                v.sort_by(|a, b| a.total_cmp(b));
                parts.push(format!("{name} {:.1} ms typical, 95% under {:.1}", percentile(v, 0.5), percentile(v, 0.95)));
                v.clear();
            }
            if !self.moved_mb.is_empty() {
                self.moved_mb.sort_by(|a, b| a.total_cmp(b));
                parts.push(format!("{:.1} MB sent a frame typical", percentile(&self.moved_mb, 0.5)));
                self.moved_mb.clear();
            }
            self.moved_report = vec![format!("Moving a window: {}", parts.join("; "))];
        }
        lines.extend(self.moved_report.iter().cloned());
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
    fn moving_a_window_is_reported_apart_and_the_line_stays() {
        let mut t = Times::default();
        t.add(Phase::Shell, Duration::from_millis(9));
        t.moving = true;
        for ms in [2, 2, 2] {
            t.add(Phase::Shell, Duration::from_millis(ms));
            t.add(Phase::Compose, Duration::from_millis(1));
            t.add_uploaded(3_000_000);
        }
        t.moving = false;
        t.add_uploaded(50_000_000);
        t.force_roll();
        let moved = t.report.iter().find(|l| l.starts_with("Moving a window")).expect("a line for moving").clone();
        assert!(moved.contains("drawing 2.0 ms") && moved.contains("composing 1.0 ms") && moved.contains("3.0 MB"), "{moved}");
        t.add(Phase::Shell, Duration::from_millis(1));
        t.force_roll();
        assert!(t.report.iter().any(|l| *l == moved), "kept when nothing was moved since: {:?}", t.report);
    }
}
