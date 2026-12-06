//! Settings → Displays → Graphics.
use super::*;
use crate::graphics::{self, Check, Report};
use super::settings_ui::row_h;

impl Desktop {
    /// The graphics report, looked up once (and again on request).
    fn graphics_report(&mut self) -> Report {
        if self.graphics.is_none() {
            self.graphics = Some(graphics::report(&graphics::Roots::default()));
        }
        self.graphics.clone().unwrap_or_default()
    }
    fn check_card(&mut self, c: &mut Canvas, checks: &[Check]) {
        self.card(c, row_h() * checks.len() as f32);
        for k in checks {
            let t = self.tokens.clone();
            // the explanation sits under the name, cut before the mark at the right
            let detail = c.ellipsize(&k.detail, 12.0, false, self.sp.w - 70.0);
            let r = self.row_begin(c, k.label, &detail, row_h());
            let (colour, mark) = match k.ok {
                Some(true) => ([60, 190, 120, 255], "✓"),
                Some(false) => ([230, 150, 50, 255], "!"),
                None => (t.wash(110), "i"),
            };
            c.fill_rrect(Rect::new(r.right() - 40.0, r.y + (r.h - 22.0) / 2.0, 22.0, 22.0), 11.0, colour);
            let w = c.text_width(mark, 13.0, true);
            c.text(r.right() - 29.0 - w / 2.0, r.y + r.h / 2.0 + 5.0, mark, 13.0, true, [255, 255, 255, 255]);
            self.reg(k.label, r);
        }
    }
    pub(super) fn page_graphics(&mut self, c: &mut Canvas) {
        let report = self.graphics_report();
        self.caption(c, "This desktop");
        self.card(c, (row_h() - 6.0) * 2.0);
        let drawn = if self.renderer_info.is_empty() { "unknown".to_string() } else { self.renderer_info.clone() };
        self.row_info(c, "Drawn by", &drawn);
        let glass = match self.settings.glass_quality {
            0 if !self.glass_note.is_empty() => self.glass_note.clone(),
            0 => "Full (chosen automatically)".to_string(),
            1 => "Full".into(),
            2 => "Reduced".into(),
            _ => "Flat".into(),
        };
        self.row_info(c, "Glass quality", &glass);
        self.caption(c, "Graphics cards");
        self.card(c, row_h() * report.cards.len().max(1) as f32);
        if report.cards.is_empty() {
            self.row_info(c, "Graphics card", "None was found");
        }
        for card in &report.cards {
            let sub = format!("Driver: {}  ·  {}", if card.driver.is_empty() { "none" } else { &card.driver }, card.address);
            self.row_begin(c, &card.name, &sub, row_h());
        }
        self.caption(c, "Drivers");
        self.check_card(c, &report.driver);
        self.caption(c, "Games");
        self.check_card(c, &report.games);
        self.caption(c, "Tools");
        let rows = 2 + usize::from(report.nvidia_settings);
        self.card(c, row_h() * rows as f32);
        if report.nvidia_settings && self.row_button(c, "NVIDIA Settings", "Clocks, power mode and colour", "Open", false) {
            self.events.push(ShellEvent::Launch { argv: vec!["nvidia-settings".into()] });
        }
        if self.row_button(c, "Graphics activity", "Use, memory and temperature in Task Manager", "Open", false) {
            self.open_task_manager(1);
        }
        if self.row_button(c, "Check again", "After installing drivers or games", "Check", false) {
            self.graphics = None;
        }
    }
}
