//! Taskbar window previews: rest the pointer on an app in the taskbar and its name appears with a picture of each of its
//! windows; click one to bring it forward, or close it from there. An app without windows shows just its name (the tooltip).
use super::*;
use std::sync::Arc;

/// How long the pointer rests before the previews open, and how long they stay after it leaves.
const OPEN_MS: f32 = 350.0;
const LINGER_MS: f32 = 280.0;
/// Thumbnails of Glass's own windows are drawn again this often while shown.
const REFRESH_MS: f32 = 900.0;
const CARD_W: f32 = 188.0;
const CARD_H: f32 = 146.0;

#[derive(Default)]
pub struct Peek {
    /// The taskbar slot the pointer rests on, and for how long.
    slot: Option<usize>,
    rest_ms: f32,
    away_ms: f32,
    /// The slot whose previews are open.
    pub open: Option<usize>,
    /// Where the previews were drawn last frame.
    pub rect: Option<Rect>,
    thumbs: std::collections::HashMap<u32, (f32, Arc<Pixmap>)>,
}

impl Desktop {
    /// The windows (indices) that belong to a taskbar slot, back to front.
    pub fn slot_windows(&self, slot: usize) -> Vec<usize> {
        let live = |k: &usize| !self.windows[*k].closing;
        match self.dock_slots().get(slot) {
            Some(DockSlot::App(a)) => (0..self.windows.len()).filter(|&k| self.windows[k].app == APPS[*a].kind).filter(live).collect(),
            Some(DockSlot::Pinned(p)) => self.windows_of(*p).into_iter().filter(live).collect(),
            Some(DockSlot::Window(id)) => self.windows.iter().position(|w| w.id == *id).into_iter().filter(live).collect(),
            _ => vec![],
        }
    }
    /// Decide which previews are open. Returns true only while a delay is running: previews that are simply open need no
    /// further frames (the once-a-second redraw refreshes their pictures).
    pub(super) fn update_peek(&mut self, dt: f32) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        let blocked = self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.drag.is_some() || self.switcher.is_some() || self.overview || self.dropdown.is_some();
        if blocked {
            self.peek = Peek::default();
            return false;
        }
        let hovered = if self.dock_rect().contains(mx, my) { (0..self.dock_slots().len()).find(|&i| self.dock_item(i).contains(mx, my)) } else { None };
        let over_previews = self.peek.rect.is_some_and(|r| r.inset(-14.0).contains(mx, my));
        match hovered {
            Some(i) if !self.slot_windows(i).is_empty() => {
                if self.peek.slot != Some(i) {
                    self.peek.slot = Some(i);
                    // moving along the taskbar switches at once when previews are already open
                    self.peek.rest_ms = if self.peek.open.is_some() { OPEN_MS } else { 0.0 };
                }
                self.peek.rest_ms += dt;
                self.peek.away_ms = 0.0;
                if self.peek.rest_ms >= OPEN_MS {
                    self.peek.open = Some(i);
                }
            }
            _ if over_previews && hovered.is_none() => self.peek.away_ms = 0.0,
            _ => {
                self.peek.slot = None;
                self.peek.away_ms += dt;
                if self.peek.away_ms >= LINGER_MS || hovered.is_some() {
                    self.peek.open = None;
                    self.peek.rect = None;
                    self.peek.thumbs.clear();
                }
            }
        }
        if self.peek.open.is_some_and(|i| self.slot_windows(i).is_empty()) {
            self.peek = Peek::default();
        }
        (self.peek.slot.is_some() && self.peek.open != self.peek.slot) || (self.peek.open.is_some() && self.peek.away_ms > 0.0)
    }
    /// A picture of one of Glass's own windows, drawn off screen without touching any state.
    fn render_thumbnail(&mut self, i: usize, w: u32, h: u32, scale: f32) -> Option<Pixmap> {
        let mut c = Canvas::new(w.max(1), h.max(1));
        c.set_font_family(&self.settings.font_family);
        c.set_scale(scale);
        let saved = (std::mem::take(&mut self.srects), std::mem::take(&mut self.sp), self.set_content_h, self.settings.clone(), self.settings_dirty, self.sec_info.clone(), self.set_scroll, self.tokens.clone());
        let (mx, my, clicked) = (self.ui.mx, self.ui.my, self.ui.clicked);
        let ids = std::mem::take(&mut self.ui.ids);
        let typed = std::mem::take(&mut self.ui.typed);
        let edits = std::mem::take(&mut self.ui.edits);
        let rect = self.windows[i].rect;
        (self.ui.mx, self.ui.my, self.ui.clicked) = (-1000.0, -1000.0, false);
        self.windows[i].rect = Rect::new(0.0, 0.0, rect.w, rect.h);
        self.tokens.opaque = true; // there is nothing behind it to see through
        self.draw_window(&mut c, i, true, 1.0);
        self.windows[i].rect = rect;
        self.srects = saved.0;
        self.sp = saved.1;
        self.set_content_h = saved.2;
        self.settings = saved.3;
        self.settings_dirty = saved.4;
        self.sec_info = saved.5;
        self.set_scroll = saved.6;
        self.tokens = saved.7;
        self.ui.ids = ids;
        self.ui.typed = typed;
        self.ui.edits = edits;
        (self.ui.mx, self.ui.my, self.ui.clicked) = (mx, my, clicked);
        Some(c.pm)
    }
    /// The previews cover other things: while the pointer is on them, nothing underneath may hover or take the click.
    pub(super) fn hold_pointer_over_peek(&mut self) -> Option<(f32, f32, bool)> {
        let r = self.peek.rect.filter(|_| self.peek.open.is_some())?;
        if !r.contains(self.ui.mx, self.ui.my) {
            return None;
        }
        let held = (self.ui.mx, self.ui.my, self.ui.clicked);
        (self.ui.mx, self.ui.my, self.ui.clicked) = (-1000.0, -1000.0, false);
        Some(held)
    }
    pub(super) fn restore_peek_pointer(&mut self, held: Option<(f32, f32, bool)>) {
        if let Some((x, y, clicked)) = held {
            (self.ui.mx, self.ui.my, self.ui.clicked) = (x, y, clicked);
        }
    }
    pub(super) fn draw_peek(&mut self, c: &mut Canvas) {
        let Some(slot) = self.peek.open else { return };
        let wins = self.slot_windows(slot);
        if wins.is_empty() {
            return;
        }
        let t = self.tokens.clone();
        let name = self.tooltip_text(slot).unwrap_or_default();
        let vertical = matches!(self.bar_pos(), 1 | 3);
        let screen = self.primary();
        let room = if vertical { ((screen.h - 80.0) / (CARD_H + 8.0)).floor() } else { ((screen.w - 40.0) / (CARD_W + 8.0)).floor() }.max(1.0) as usize;
        let shown: Vec<usize> = wins.iter().rev().take(room.min(6)).copied().collect();
        let n = shown.len() as f32;
        let head = 30.0;
        let (pw, ph) = if vertical { (CARD_W + 16.0, head + n * (CARD_H + 8.0) + 8.0) } else { (n * (CARD_W + 8.0) + 8.0, head + CARD_H + 16.0) };
        let item = self.dock_item(slot);
        let g = 14.0;
        let (mut x, mut y) = match self.bar_pos() {
            1 => (item.right() + g, item.y + (item.h - ph) / 2.0),
            3 => (item.x - g - pw, item.y + (item.h - ph) / 2.0),
            2 => (item.x + (item.w - pw) / 2.0, item.bottom() + g),
            _ => (item.x + (item.w - pw) / 2.0, item.y - g - ph),
        };
        x = x.clamp(screen.x + 6.0, (screen.right() - pw - 6.0).max(screen.x + 6.0));
        y = y.clamp(screen.y + 6.0, (screen.bottom() - ph - 6.0).max(screen.y + 6.0));
        let r = Rect::new(x, y, pw, ph);
        self.peek.rect = Some(r);
        c.begin_layer(Rect::new(r.x - 30.0, r.y - 30.0, r.w + 60.0, r.h + 60.0), 1.0);
        c.soft_shadow(r, 16.0, 22.0, 0.7);
        c.glass(r, 16.0, &t);
        let title = c.ellipsize(&name, 13.5, true, r.w - 70.0);
        c.text(r.x + 16.0, r.y + 21.0, &title, 13.5, true, t.text);
        if wins.len() > shown.len() {
            let more = format!("+{}", wins.len() - shown.len());
            let w = c.text_width(&more, 12.0, false);
            c.text(r.right() - 14.0 - w, r.y + 21.0, &more, 12.0, false, t.text_dim);
        }
        let mut raise = None;
        let mut close = None;
        for (k, &i) in shown.iter().enumerate() {
            let card = if vertical { Rect::new(r.x + 8.0, r.y + head + k as f32 * (CARD_H + 8.0), CARD_W, CARD_H) } else { Rect::new(r.x + 8.0 + k as f32 * (CARD_W + 8.0), r.y + head + 4.0, CARD_W, CARD_H) };
            let id = self.windows[i].id;
            let hov = card.contains(self.ui.mx, self.ui.my);
            c.fill_rrect(card, 10.0, if hov { t.wash(40) } else { t.wash(16) });
            let wt = self.window_title(i);
            let wt = c.ellipsize(&wt, 12.0, false, card.w - 38.0);
            c.text(card.x + 8.0, card.y + 18.0, &wt, 12.0, false, t.text);
            // the picture, fitted into the card keeping the window's shape
            let area = Rect::new(card.x + 8.0, card.y + 28.0, card.w - 16.0, card.h - 36.0);
            let wr = self.windows[i].rect;
            let ext = match self.windows[i].app {
                AppKind::External(e) => self.externals.get(&e).and_then(|e| e.pm.clone().map(|p| (p, e.bscale))),
                _ => None,
            };
            let (src_w, src_h) = match &ext {
                Some((p, _)) => (p.width() as f32, p.height() as f32),
                None => (wr.w, wr.h),
            };
            let fit = (area.w / src_w).min(area.h / src_h);
            let pic = Rect::new(area.x + (area.w - src_w * fit) / 2.0, area.y + (area.h - src_h * fit) / 2.0, src_w * fit, src_h * fit);
            match ext {
                Some((p, _)) => {
                    c.fill_rrect(pic, 6.0, [18, 20, 30, 255]);
                    p.draw(c, pic.x, pic.y, pic.w * c.scale() / src_w, 6.0);
                }
                None if matches!(self.windows[i].app, AppKind::External(_)) => c.fill_rrect(pic, 6.0, t.wash(30)),
                None => {
                    let (tw, th) = ((pic.w * c.scale()).round() as u32, (pic.h * c.scale()).round() as u32);
                    let stale = self.peek.thumbs.get(&id).is_none_or(|(at, p)| self.clock_ms - at > REFRESH_MS || p.width() != tw.max(1));
                    if stale {
                        if let Some(p) = self.render_thumbnail(i, tw, th, pic.w * c.scale() / wr.w) {
                            self.peek.thumbs.insert(id, (self.clock_ms, Arc::new(p)));
                        }
                    }
                    if let Some((_, p)) = self.peek.thumbs.get(&id) {
                        c.draw_image_k(pic.x, pic.y, &p.clone(), 1.0, 6.0);
                    }
                }
            }
            if self.windows[i].minimized {
                c.fill_rrect(pic, 6.0, [8, 10, 20, 120]);
                let w = c.text_width("Minimized", 11.0, true);
                c.text(pic.x + (pic.w - w) / 2.0, pic.y + pic.h / 2.0 + 4.0, "Minimized", 11.0, true, [255, 255, 255, 230]);
            }
            if hov {
                c.stroke_rrect(card.inset(0.5), 10.0, 1.5, t.accent);
            }
            let x_btn = Rect::new(card.right() - 24.0, card.y + 4.0, 20.0, 20.0);
            self.reg_crop(&format!("peek:{id}"), card);
            self.reg_crop(&format!("peek close:{id}"), x_btn);
            if hov {
                let xh = x_btn.contains(self.ui.mx, self.ui.my);
                c.fill_circle(x_btn.x + 10.0, x_btn.y + 10.0, 9.0, if xh { t.danger } else { t.wash(60) });
                c.line(x_btn.x + 6.5, x_btn.y + 6.5, x_btn.x + 13.5, x_btn.y + 13.5, 1.6, t.text);
                c.line(x_btn.x + 13.5, x_btn.y + 6.5, x_btn.x + 6.5, x_btn.y + 13.5, 1.6, t.text);
                if self.ui.clicked {
                    if xh {
                        close = Some(id);
                    } else {
                        raise = Some(id);
                    }
                    self.ui.clicked = false;
                }
            }
        }
        c.end_layer();
        if let Some(id) = close {
            if let Some(i) = self.windows.iter().position(|w| w.id == id) {
                match self.windows[i].app {
                    AppKind::External(e) => self.events.push(ShellEvent::Close { id: e }),
                    _ => self.windows[i].closing = true,
                }
            }
        }
        if let Some(id) = raise {
            self.raise_window(id);
            self.peek = Peek::default();
        }
    }
}
