//! Snipping: Super+Shift+S freezes the screen and lets you choose what to keep: an area, a window or a whole screen.
//! The result is saved to Pictures and put on the clipboard (by the display session, which takes it with `take_shot`).
use super::*;
use std::sync::Arc;
use tiny_skia::IntRect;

/// A snip in progress: the frozen screen (in physical pixels), what is being chosen, and the area being dragged.
pub struct Snip {
    frozen: Arc<Pixmap>,
    mode: usize,
    drag: Option<((f32, f32), (f32, f32))>,
}
const MODES: [&str; 3] = ["Area", "Window", "Screen"];

impl Desktop {
    /// Freeze the screen as `frame` (what is on it, without this overlay) and start choosing.
    pub fn begin_snip(&mut self, frame: Pixmap) {
        self.snip = Some(Snip { frozen: Arc::new(frame), mode: 0, drag: None });
        // nothing else keeps the keyboard or the pointer
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.ctx = None;
        self.drag = None;
    }
    /// The picture a finished snip chose, once.
    pub fn take_shot(&mut self) -> Option<Pixmap> {
        self.shot_done.take()
    }
    pub fn snip_open(&self) -> bool {
        self.snip.is_some()
    }
    pub fn snip_cancel(&mut self) {
        self.snip = None;
    }
    /// The pointer for the overlay, when it is open.
    pub(super) fn snip_cursor(&self) -> Option<&'static str> {
        self.snip.as_ref().map(|s| if s.mode == 0 { "crosshair" } else { "pointer" })
    }
    /// Keep `r` (logical units) of the frozen screen.
    fn snip_finish(&mut self, r: Rect) {
        let Some(s) = self.snip.take() else { return };
        let k = self.scale;
        let (pw, ph) = (s.frozen.width() as i32, s.frozen.height() as i32);
        let (x0, y0) = (((r.x * k).round() as i32).clamp(0, pw), ((r.y * k).round() as i32).clamp(0, ph));
        let (x1, y1) = (((r.right() * k).round() as i32).clamp(0, pw), ((r.bottom() * k).round() as i32).clamp(0, ph));
        if let Some(pm) = IntRect::from_xywh(x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32).and_then(|ir| s.frozen.clone_rect(ir)) {
            self.shot_done = Some(pm);
        }
    }
    /// Enter keeps what is outlined, when something is.
    pub fn snip_enter(&mut self) {
        if let Some(r) = self.snip_outline() {
            self.snip_finish(r);
        }
    }
    /// What would be kept now: the area being dragged, or the window or screen under the pointer.
    fn snip_outline(&self) -> Option<Rect> {
        let s = self.snip.as_ref()?;
        let (mx, my) = (self.ui.mx, self.ui.my);
        match s.mode {
            0 => s.drag.map(|(a, b)| Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())).filter(|r| r.w >= 4.0 && r.h >= 4.0),
            1 => self.topmost_at(mx, my).map(|i| self.windows[i].rect),
            _ => Some(self.screen_at(mx, my)),
        }
    }
    pub(super) fn draw_snip(&mut self, c: &mut Canvas) {
        let Some(s) = self.snip.as_ref() else { return };
        let (frozen, mut mode, mut drag) = (s.frozen.clone(), s.mode, s.drag);
        let t = self.tokens.clone();
        let (mx, my) = (self.ui.mx, self.ui.my);
        // the toolbar
        let (bw, gap) = (92.0, 8.0);
        let width = MODES.len() as f32 * (bw + gap) + 44.0 + 20.0;
        let screen = self.primary();
        let bar = Rect::new(screen.x + (screen.w - width) / 2.0, screen.y + 18.0, width, 52.0);
        let over_bar = bar.contains(mx, my);
        // the frozen screen, dimmed
        c.draw_image(0, 0, &frozen);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 110]);
        // choosing (this frame's pointer: pressed starts an area, let go ends it)
        if mode == 0 {
            if self.ui.clicked && !over_bar {
                drag = Some(((mx, my), (mx, my)));
            } else if let Some((a, _)) = drag {
                if self.ui.down {
                    drag = Some((a, (mx, my)));
                }
            }
        }
        if let Some(s) = self.snip.as_mut() {
            s.drag = drag;
        }
        let outline = self.snip_outline();
        if let Some(r) = outline {
            // the chosen part shows as it is
            c.push_clip(r);
            c.draw_image(0, 0, &frozen);
            c.pop_clip();
            c.stroke_rrect(r.inset(-1.0), 0.0, 2.0, [255, 255, 255, 235]);
            let label = format!("{} × {}", (r.w * self.scale).round(), (r.h * self.scale).round());
            let w = c.text_width(&label, 12.0, true) + 20.0;
            let lr = Rect::new(r.x, (r.y - 30.0).max(screen.y + 4.0), w, 24.0);
            c.fill_rrect(lr, 12.0, [0, 0, 0, 190]);
            c.text(lr.x + 10.0, lr.y + 16.5, &label, 12.0, true, [255, 255, 255, 255]);
        }
        let mut done: Option<Rect> = None;
        if mode == 0 {
            if self.ui.released && drag.is_some() {
                match outline {
                    Some(r) => done = Some(r),
                    None => {
                        if let Some(s) = self.snip.as_mut() {
                            s.drag = None;
                        }
                    }
                }
            }
        } else if self.ui.clicked && !over_bar {
            done = outline;
        }
        // the toolbar on top
        c.soft_shadow(bar, 16.0, 20.0, 0.6);
        c.glass(bar, t.rad(16.0), &t);
        let mut x = bar.x + 10.0;
        let mut quit = false;
        for (i, name) in MODES.iter().enumerate() {
            if self.ui.button(c, &t, 9830 + i as u32, Rect::new(x, bar.y + 10.0, bw, 32.0), name, mode == i) {
                mode = i;
            }
            x += bw + gap;
        }
        if self.ui.button(c, &t, 9840, Rect::new(x, bar.y + 10.0, 44.0, 32.0), "✕", false) {
            quit = true;
        }
        if let Some(s) = self.snip.as_mut() {
            if s.mode != mode {
                (s.mode, s.drag) = (mode, None);
            }
        }
        if quit {
            self.snip = None;
        } else if let Some(r) = done {
            self.snip_finish(r);
        }
        self.settings_busy = true;
    }
}
