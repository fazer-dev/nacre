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
}
