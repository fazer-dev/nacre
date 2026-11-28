//! Immediate-mode widgets shared by the shell and every app.
use crate::{canvas::Canvas, tokens::Tokens, Rect};

/// Pointer/keyboard state for one frame. Widgets read it and return interactions.
#[derive(Clone, Debug, Default)]
pub struct Ui {
    pub mx: f32,
    pub my: f32,
    pub down: bool,
    pub clicked: bool, // press edge this frame
    pub released: bool,
    pub typed: String,
    pub backspace: bool,
    pub focus: Option<u32>, // keyboard-focused widget id
    pub tab: bool,
    pub nav_up: bool,
    pub nav_down: bool,
    pub nav_left: bool,
    pub nav_right: bool,
    pub nav_home: bool,
    pub nav_end: bool,
    pub activate: bool, // Enter/Space
    /// Widget id currently being dragged (slider).
    pub active: Option<u32>,
    /// Focusable widget ids registered during the current window draw (for Tab order).
    pub ids: Vec<u32>,
}

impl Ui {
    pub fn hover(&self, r: Rect) -> bool {
        r.contains(self.mx, self.my)
    }
    pub fn end_frame(&mut self) {
        self.clicked = false;
        self.released = false;
        self.typed.clear();
        self.backspace = false;
        self.tab = false;
        self.nav_up = false;
        self.nav_down = false;
        self.nav_left = false;
        self.nav_right = false;
        self.nav_home = false;
        self.nav_end = false;
        self.activate = false;
    }

    fn focus_ring(&self, c: &mut Canvas, id: u32, r: Rect, t: &Tokens) {
        if self.focus == Some(id) {
            c.stroke_rrect(r.inset(-2.0), t.radius_control + 2.0, 2.0, t.accent);
        }
    }

    pub fn button(&mut self, c: &mut Canvas, t: &Tokens, id: u32, r: Rect, label: &str, primary: bool) -> bool {
        self.ids.push(id);
        let hov = self.hover(r);
        let fill = if primary { t.accent } else if hov { t.control_hover } else { t.control_fill };
        c.fill_rrect(r, t.radius_control, fill);
        if !primary {
            c.stroke_rrect(r.inset(0.5), t.radius_control, 1.0, t.wash(40));
        }
        let tc = if primary { t.accent_text } else { t.text };
        let w = c.text_width(label, 14.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 5.0, label, 14.0, true, tc);
        self.focus_ring(c, id, r, t);
        let pressed = (hov && self.clicked) || (self.focus == Some(id) && self.activate);
        if pressed {
            crate::sound::cue(crate::sound::Sfx::Tap);
        }
        pressed
    }

    /// Returns the new value.
    pub fn toggle(&mut self, c: &mut Canvas, t: &Tokens, id: u32, r: Rect, value: bool) -> bool {
        self.ids.push(id);
        let track = Rect::new(r.x, r.y, 44.0, 26.0);
        let hit = Rect::new(r.x, r.y, r.w.max(44.0), 26.0);
        let mut v = value;
        if (self.hover(hit) && self.clicked) || (self.focus == Some(id) && self.activate) {
            v = !v;
            crate::sound::cue(if v { crate::sound::Sfx::ToggleOn } else { crate::sound::Sfx::ToggleOff });
        }
        c.fill_rrect(track, 13.0, if v { t.accent } else { t.wash(60) });
        let kx = if v { track.x + 20.0 } else { track.x + 2.0 };
        c.fill_circle(kx + 11.0, track.y + 13.0, 11.0, [255, 255, 255, 255]);
        self.focus_ring(c, id, track, t);
        v
    }

    /// Horizontal slider, value in [min,max].
    pub fn slider(&mut self, c: &mut Canvas, t: &Tokens, id: u32, r: Rect, value: f32, min: f32, max: f32) -> f32 {
        self.ids.push(id);
        let mut v = value;
        let hit = Rect::new(r.x - 8.0, r.y - 8.0, r.w + 16.0, r.h + 16.0);
        if self.hover(hit) && self.clicked {
            self.active = Some(id);
        }
        if self.active == Some(id) {
            if self.down {
                v = min + ((self.mx - r.x) / r.w).clamp(0.0, 1.0) * (max - min);
            } else {
                self.active = None;
            }
        }
        if self.focus == Some(id) {
            let step = (max - min) / 20.0;
            if self.typed.contains('+') {
                v = (v + step).min(max);
            }
            if self.typed.contains('-') {
                v = (v - step).max(min);
            }
        }
        // a tick for each noticeable step while it moves
        if (v - value).abs() > (max - min) * 0.004 {
            crate::sound::cue(crate::sound::Sfx::Slide);
        }
        let f = ((v - min) / (max - min)).clamp(0.0, 1.0);
        let cy = r.y + r.h / 2.0;
        c.fill_rrect(Rect::new(r.x, cy - 3.0, r.w, 6.0), 3.0, t.wash(55));
        c.fill_rrect(Rect::new(r.x, cy - 3.0, r.w * f, 6.0), 3.0, t.accent);
        c.fill_circle(r.x + r.w * f, cy, 9.0, [255, 255, 255, 255]);
        self.focus_ring(c, id, Rect::new(r.x - 9.0, cy - 9.0, r.w + 18.0, 18.0), t);
        v
    }

    pub fn label(&self, c: &mut Canvas, t: &Tokens, x: f32, baseline: f32, s: &str, size: f32, dim: bool) {
        c.text(x, baseline, s, size, false, if dim { t.text_dim } else { t.text });
    }
}
