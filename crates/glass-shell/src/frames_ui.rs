//! The optional readout of frame timings at the top right of the screen.
use super::*;

impl Desktop {
    pub(super) fn draw_frame_readout(&mut self, c: &mut Canvas) {
        if let Some(s) = self.recording_secs {
            // a recording is going on: a red dot and the time, so that it is never forgotten
            let label = format!("{:02}:{:02}", s / 60, s % 60);
            let w = c.text_width(&label, 13.0, true) + 40.0;
            let screen = self.primary();
            let r = Rect::new(screen.right() - w - 12.0, screen.y + 12.0, w, 28.0);
            c.fill_rrect(r, 14.0, [0, 0, 0, 200]);
            c.fill_circle(r.x + 16.0, r.y + 14.0, 5.0, [235, 64, 64, 255]);
            c.text(r.x + 28.0, r.y + 19.0, &label, 13.0, true, [255, 255, 255, 255]);
        }
        if !self.settings.show_frame_times {
            return;
        }
        let t = self.tokens.clone();
        let lines: Vec<String> = if self.frame_report.is_empty() { vec!["Measuring…".into()] } else { self.frame_report.iter().map(|l| l.split(", slowest").next().unwrap_or(l).to_string()).collect() };
        let w = lines.iter().map(|l| c.text_width(l, 12.0, false)).fold(0.0, f32::max) + 24.0;
        let h = lines.len() as f32 * 18.0 + 16.0;
        let screen = self.primary();
        let r = Rect::new(screen.right() - w - 12.0, screen.y + 12.0, w, h);
        c.fill_rrect(r, 10.0, [0, 0, 0, 190]);
        for (i, l) in lines.iter().enumerate() {
            c.text(r.x + 12.0, r.y + 22.0 + i as f32 * 18.0, l, 12.0, false, [255, 255, 255, 255]);
        }
        let _ = t;
    }
}
