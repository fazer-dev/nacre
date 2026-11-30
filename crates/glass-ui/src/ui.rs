//! Immediate-mode widgets shared by the shell and every app.
use crate::{canvas::Canvas, tokens::Tokens, Rect};

/// The look of every slider in Nacre: the track, the filled part up to `f` (0 to 1), a travelling wave of strength
/// `amp` while it is being adjusted, and the knob.
pub fn draw_slider(c: &mut Canvas, t: &Tokens, r: Rect, f: f32, amp: f32) {
    let f = f.clamp(0.0, 1.0);
    let cy = r.y + r.h / 2.0;
    c.fill_rrect(Rect::new(r.x, cy - 3.0, r.w, 6.0), 3.0, t.wash(55));
    if amp > 0.0 {
        crate::effects::wave(c, r.x, r.x + r.w * f, cy, amp, crate::effects::clock(), t.accent);
    } else {
        c.fill_rrect(Rect::new(r.x, cy - 3.0, r.w * f, 6.0), 3.0, t.accent);
    }
    c.fill_circle(r.x + r.w * f, cy, 9.0 + 1.5 * amp, [255, 255, 255, 255]);
}

/// One thing done to a text box with the keyboard.
#[derive(Clone, Debug, PartialEq)]
pub enum TextEdit {
    Type(String),
    Key(crate::edit::Key, crate::edit::Mods),
}

/// Pointer/keyboard state for one frame. Widgets read it and return interactions.
#[derive(Clone, Debug, Default)]
pub struct Ui {
    /// Where controls asked whether the pointer was on them this frame: the pointer is a hand there.
    pub clickable: std::cell::RefCell<Vec<Rect>>,
    pub mx: f32,
    pub my: f32,
    pub down: bool,
    pub clicked: bool, // press edge this frame
    pub released: bool,
    pub typed: String,
    pub backspace: bool,
    /// The typing and editing keys, in the order they came, for the text box that has the keyboard.
    pub edits: Vec<TextEdit>,
    pub focus: Option<u32>, // keyboard-focused widget id
    pub tab: bool,
    pub nav_up: bool,
    pub nav_down: bool,
    pub nav_left: bool,
    pub nav_right: bool,
    pub nav_home: bool,
    pub nav_end: bool,
    pub activate: bool, // Enter/Space
    /// Sliders show a moving wave while they are adjusted; which one does, how strongly, and since when.
    pub waves: bool,
    wave: Option<(u32, f32, std::time::Instant)>,
    /// Widget id currently being dragged (slider).
    pub active: Option<u32>,
    /// Focusable widget ids registered during the current window draw (for Tab order).
    pub ids: Vec<u32>,
}

impl Ui {
    pub fn hover(&self, r: Rect) -> bool {
        let mut seen = self.clickable.borrow_mut();
        if seen.len() < 2000 {
            seen.push(r);
        }
        r.contains(self.mx, self.my)
    }
    pub fn end_frame(&mut self) {
        self.clicked = false;
        self.released = false;
        self.typed.clear();
        self.backspace = false;
        self.edits.clear();
        self.tab = false;
        self.nav_up = false;
        self.nav_down = false;
        self.nav_left = false;
        self.nav_right = false;
        self.nav_home = false;
        self.nav_end = false;
        self.activate = false;
    }

    /// A wave is moving: keep drawing frames.
    pub fn waving(&self) -> bool {
        // one not drawn for a moment belongs to something that has been closed
        self.wave.is_some_and(|w| w.2.elapsed() < std::time::Duration::from_millis(300))
    }
    /// How strong the wave of slider `id` is, `adjusting` saying whether it is being moved now.
    pub fn wave_of(&mut self, id: u32, adjusting: bool) -> f32 {
        if !self.waves {
            self.wave = None;
            return 0.0;
        }
        let now = std::time::Instant::now();
        let (mut amp, dt) = match self.wave {
            Some((at, amp, then)) if at == id => (amp, now.duration_since(then).as_secs_f32().min(0.05)),
            // another slider's wave is not taken over unless this one is being moved
            _ if !adjusting => return 0.0,
            _ => (0.25, 0.0),
        };
        amp = if adjusting { (amp + dt * 8.0).min(1.0) } else { amp - dt * 2.4 };
        if amp <= 0.0 {
            self.wave = None;
            return 0.0;
        }
        self.wave = Some((id, amp, now));
        amp
    }

    fn focus_ring(&self, c: &mut Canvas, id: u32, r: Rect, t: &Tokens) {
        if self.focus == Some(id) {
            c.stroke_rrect(r.inset(-2.0), t.radius_control + 2.0, 2.0, t.accent);
        }
    }

    pub fn button(&mut self, c: &mut Canvas, t: &Tokens, id: u32, r: Rect, label: &str, primary: bool) -> bool {
        c.cursor_area(r, "pointer");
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
        c.cursor_area(r, "pointer");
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
        c.cursor_area(r, "pointer");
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
        // dragged, or stepped with the keyboard just now
        let adjusting = self.active == Some(id) || (v - value).abs() > f32::EPSILON;
        let amp = self.wave_of(id, adjusting);
        draw_slider(c, t, r, f, amp);
        self.focus_ring(c, id, Rect::new(r.x - 9.0, cy - 9.0, r.w + 18.0, 18.0), t);
        v
    }

    pub fn label(&self, c: &mut Canvas, t: &Tokens, x: f32, baseline: f32, s: &str, size: f32, dim: bool) {
        c.text(x, baseline, s, size, false, if dim { t.text_dim } else { t.text });
    }
}
