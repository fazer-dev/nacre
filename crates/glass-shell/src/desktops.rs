//! Virtual desktops and the overview (Super+Tab). Windows of the other desktops are parked: they are not drawn, not
//! hit-tested and not in the taskbar until you switch to their desktop.
use super::*;

pub const MAX_DESKTOPS: usize = 8;
const OVERVIEW_CARD_W: f32 = 250.0;

/// "Desktop 2" pill shown for a moment after switching.
#[derive(Clone, Debug)]
pub struct DeskOsd {
    pub desk: usize,
    pub age: f32,
}
const DESK_OSD_MS: f32 = 1300.0;

impl Desktop {
    pub fn desktop_count(&self) -> usize {
        self.settings.desktops.clamp(1, MAX_DESKTOPS)
    }
    /// Keep the parked lists in step with the setting; windows of removed desktops move to the last one kept.
    pub(super) fn ensure_desks(&mut self) {
        let n = self.desktop_count();
        if self.parked.len() != n {
            while self.parked.len() > n {
                let extra = self.parked.pop().unwrap_or_default();
                // fold into the last desktop that stays; the current desktop's windows live in `self.windows`
                let keep = self.parked.len().saturating_sub(1);
                if self.cur_desk == keep || self.parked.is_empty() {
                    self.windows.extend(extra);
                } else {
                    self.parked[keep].extend(extra);
                }
            }
            self.parked.resize_with(n, Vec::new);
        }
        if self.cur_desk >= n {
            let to = n - 1;
            self.switch_desktop(to);
        }
    }
    /// Windows on desktop `d` (the current desktop's live list, or the parked one).
    pub fn windows_on(&self, d: usize) -> &[Window] {
        if d == self.cur_desk {
            &self.windows
        } else {
            self.parked.get(d).map(|v| v.as_slice()).unwrap_or(&[])
        }
    }
    pub fn switch_desktop(&mut self, n: usize) {
        let n = n.min(self.desktop_count() - 1);
        if n == self.cur_desk {
            return;
        }
        self.parked.resize_with(self.desktop_count(), Vec::new);
        let leaving = std::mem::take(&mut self.windows);
        self.parked[self.cur_desk] = leaving;
        self.windows = std::mem::take(&mut self.parked[n]);
        self.cur_desk = n;
        // transient interaction state belongs to the desktop we left
        self.drag = None;
        self.ctx = None;
        self.switcher = None;
        self.snap_preview = None;
        self.snap_win = None;
        self.ui.focus = None;
        self.desk_osd = Some(DeskOsd { desk: n, age: 0.0 });
    }
    /// Step to the next (+1) or previous (-1) desktop, wrapping around.
    pub fn step_desktop(&mut self, dir: i32) {
        let n = self.desktop_count() as i32;
        if n > 1 {
            let to = (self.cur_desk as i32 + dir).rem_euclid(n) as usize;
            self.switch_desktop(to);
        }
    }
    /// Send window `wid` to desktop `n`.
    pub fn move_window_to_desktop(&mut self, wid: u32, n: usize) {
        let n = n.min(self.desktop_count() - 1);
        if n == self.cur_desk {
            return;
        }
        let Some(i) = self.windows.iter().position(|w| w.id == wid) else { return };
        let w = self.windows.remove(i);
        self.parked.resize_with(self.desktop_count(), Vec::new);
        self.parked[n].push(w);
        self.ui.focus = None;
        self.desk_osd = Some(DeskOsd { desk: n, age: 0.0 });
    }
    /// Move the active window to the next/previous desktop and follow it there.
    pub fn move_top_window_desktop(&mut self, dir: i32) {
        let n = self.desktop_count() as i32;
        let Some(i) = self.top_index() else { return };
        if n < 2 {
            return;
        }
        let (wid, to) = (self.windows[i].id, (self.cur_desk as i32 + dir).rem_euclid(n) as usize);
        self.move_window_to_desktop(wid, to);
        self.switch_desktop(to);
    }
    /// Which desktop has the window with this id (live or parked)?
    pub fn desktop_of_window(&self, wid: u32) -> Option<usize> {
        (0..self.desktop_count()).find(|&d| self.windows_on(d).iter().any(|w| w.id == wid))
    }
    /// A running hosted app on another desktop (by predicate on its client id): switch there and raise it.
    pub fn reveal_external_elsewhere(&mut self, pred: impl Fn(u32) -> bool) -> bool {
        let found = (0..self.desktop_count()).filter(|&d| d != self.cur_desk).find_map(|d| {
            self.windows_on(d).iter().find(|w| matches!(w.app, AppKind::External(id) if pred(id))).map(|w| (d, w.id))
        });
        let Some((d, wid)) = found else { return false };
        self.switch_desktop(d);
        self.raise_window(wid);
        true
    }
    /// A built-in app window on another desktop: switch there and raise it.
    pub fn reveal_kind_elsewhere(&mut self, kind: AppKind) -> bool {
        let found = (0..self.desktop_count()).filter(|&d| d != self.cur_desk).find_map(|d| self.windows_on(d).iter().rev().find(|w| w.app == kind && !w.closing).map(|w| (d, w.id)));
        let Some((d, wid)) = found else { return false };
        self.switch_desktop(d);
        self.raise_window(wid);
        true
    }
    pub(super) fn raise_window(&mut self, wid: u32) {
        if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
            let mut w = self.windows.remove(i);
            w.minimized = false;
            self.windows.push(w);
        }
    }
    pub fn toggle_overview(&mut self) {
        self.overview = !self.overview;
        if self.overview {
            self.launcher_open = false;
            self.qs_open = false;
            self.calendar_open = false;
            self.power_open = false;
            self.ctx = None;
            self.widgets.edit = false;
        }
    }
    /// Is something drawn over the desktop that owns the pointer (windows must not react)?
    pub(super) fn modal_overlay(&self) -> bool {
        self.widgets.edit || self.overview
    }

    // ------------------------------------------------------------------ drawing
    pub(super) fn draw_desk_osd(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let Some(o) = self.desk_osd.as_mut() else { return false };
        o.age += dt;
        if o.age > DESK_OSD_MS {
            self.desk_osd = None;
            return false;
        }
        let o = self.desk_osd.clone().unwrap();
        let t = self.tokens.clone();
        let n = self.desktop_count();
        let e = (o.age / 140.0).min(1.0) * (1.0 - ((o.age - (DESK_OSD_MS - 300.0)) / 300.0).clamp(0.0, 1.0));
        let wb = self.work_bounds();
        let w = 150.0 + n as f32 * 18.0;
        let r = Rect::new(wb.x + (wb.w - w) / 2.0, wb.bottom() - 96.0 + (1.0 - e) * 10.0, w, 52.0);
        c.begin_layer(Rect::new(r.x - 30.0, r.y - 30.0, r.w + 60.0, r.h + 60.0), e);
        c.soft_shadow(r, 26.0, 18.0, 0.55);
        c.glass(r, 26.0, &t);
        c.text(r.x + 22.0, r.y + 32.0, &format!("Desktop {}", o.desk + 1), 15.0, true, t.text);
        for k in 0..n {
            let (cx, cy) = (r.right() - 22.0 - (n - 1 - k) as f32 * 18.0, r.y + 26.0);
            if k == o.desk {
                c.fill_circle(cx, cy, 5.0, t.text);
            } else {
                c.fill_circle(cx, cy, 3.5, t.wash(90));
            }
        }
        c.end_layer();
        true
    }

    /// The overview: every desktop as a card with its windows in miniature. Click a card to go there, a window to jump to it.
    pub(super) fn draw_overview(&mut self, c: &mut Canvas) -> bool {
        if !self.overview {
            return false;
        }
        let t = self.tokens.clone();
        let wb = self.work_bounds();
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 120]);
        let n = self.desktop_count();
        let per_row = ((wb.w - 40.0) / (OVERVIEW_CARD_W + 24.0)).floor().clamp(1.0, n as f32) as usize;
        let main = self.primary();
        let card_h = OVERVIEW_CARD_W * main.h / main.w.max(1.0);
        let rows = n.div_ceil(per_row);
        let total_w = per_row.min(n) as f32 * (OVERVIEW_CARD_W + 24.0) - 24.0;
        let total_h = rows as f32 * (card_h + 54.0) - 30.0;
        let (x0, y0) = (wb.x + (wb.w - total_w) / 2.0, wb.y + (wb.h - total_h) / 2.0);
        let k = OVERVIEW_CARD_W / main.w.max(1.0);
        let (mx, my) = (self.ui.mx, self.ui.my);
        let mut go: Option<(usize, Option<u32>)> = None;
        for d in 0..n {
            let (col, row) = (d % per_row, d / per_row);
            let card = Rect::new(x0 + col as f32 * (OVERVIEW_CARD_W + 24.0), y0 + row as f32 * (card_h + 54.0) + 26.0, OVERVIEW_CARD_W, card_h);
            let current = d == self.cur_desk;
            let hover = card.contains(mx, my);
            c.text(card.x + 4.0, card.y - 8.0, &format!("Desktop {}", d + 1), 14.0, true, if current { t.text } else { t.text_dim });
            c.soft_shadow(card, 14.0, 14.0, 0.5);
            c.fill_rrect(card, 14.0, [14, 16, 26, 235]);
            if let Some(wp) = self.wallpaper.as_ref() {
                // the desktop in miniature: the wallpaper under the windows
                let kk = card.w * c.scale() / wp.width() as f32;
                c.draw_image_k(card.x, card.y, wp, kk, 14.0);
                c.fill_rrect(card, 14.0, [0, 0, 0, if current { 20 } else { 70 }]);
            }
            c.push_clip_rounded(card, 14.0);
            let wins: Vec<(u32, AppKind, Rect, bool)> = self.windows_on(d).iter().filter(|w| !w.closing).map(|w| (w.id, w.app, w.rect, w.minimized)).collect();
            // icons of windows on this desktop match the ones in their title bars
            for (wid, app, r, min) in wins {
                if min {
                    continue;
                }
                let mr = Rect::new(card.x + (r.x - main.x) * k, card.y + (r.y - main.y) * k, (r.w * k).max(8.0), (r.h * k).max(8.0));
                let wh = mr.contains(mx, my);
                c.fill_rrect(mr, 4.0, if wh { t.wash(60) } else { t.wash(34) });
                c.stroke_rrect(mr.inset(0.5), 4.0, 1.0, if wh { t.accent } else { t.wash(60) });
                let ir = Rect::new(mr.x + 4.0, mr.y + 3.0, 12.0, 12.0);
                if mr.w > 22.0 && mr.h > 20.0 {
                    match self.windows.iter().position(|w| w.id == wid) {
                        Some(i) => self.draw_window_icon(c, ir, i),
                        None => app_icon(c, ir, app_icon_of(app)),
                    }
                }
                if wh && self.ui.clicked {
                    go = Some((d, Some(wid)));
                }
            }
            c.pop_clip();
            c.stroke_rrect(card.inset(0.5), 14.0, if current { 2.5 } else { 1.0 }, if current { t.accent } else if hover { t.wash(120) } else { t.wash(50) });
            if hover && self.ui.clicked && go.is_none() {
                go = Some((d, None));
            }
        }
        c.text(wb.x + wb.w / 2.0 - 120.0, wb.bottom() - 24.0, "Super+Ctrl+Left / Right to switch  ·  Esc to close", 12.0, false, t.text_dim);
        if let Some((d, wid)) = go {
            self.switch_desktop(d);
            if let Some(w) = wid {
                self.raise_window(w);
            }
            self.overview = false;
            self.ui.clicked = false;
        } else if self.ui.clicked {
            self.overview = false; // click on the backdrop
            self.ui.clicked = false;
        }
        c.end_layer();
        true
    }
}
