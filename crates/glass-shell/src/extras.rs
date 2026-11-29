//! Conveniences familiar from macOS and Windows: the Alt+Tab switcher, volume/brightness pop-ups, the calendar +
//! notification centre, desktop and title-bar menus, taskbar tooltips, the low-battery alert and Super-key shortcuts.
//! A child module of `desktop`.
use super::*;
use crate::services::Cmd;
use chrono::{Datelike, Local, NaiveDate};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OsdKind {
    Volume,
    Brightness,
}
#[derive(Clone, Debug)]
pub struct Osd {
    pub kind: OsdKind,
    /// 0..1
    pub value: f32,
    pub muted: bool,
    pub age: f32,
}
pub const OSD_MS: f32 = 1700.0;

#[derive(Clone, Debug)]
pub struct HistItem {
    pub title: String,
    pub body: String,
    pub app: String,
    pub ext_id: Option<u32>,
    pub at: chrono::DateTime<Local>,
    /// Where it leads when clicked.
    pub target: super::notify_ui::Target,
}
pub const HISTORY_MAX: usize = 50;

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|n| n.pred_opt()).map(|d| d.day()).unwrap_or(30)
}
/// Month shown for `offset` months from `today`: (year, month).
pub fn month_at(today: NaiveDate, offset: i32) -> (i32, u32) {
    let total = today.year() * 12 + today.month0() as i32 + offset;
    (total.div_euclid(12), total.rem_euclid(12) as u32 + 1)
}
/// Grid of a month: weeks starting on Sunday; `None` for blank cells.
pub fn month_grid(y: i32, m: u32) -> Vec<Option<u32>> {
    let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap();
    let lead = first.weekday().num_days_from_sunday() as usize;
    let mut v: Vec<Option<u32>> = vec![None; lead];
    v.extend((1..=days_in_month(y, m)).map(Some));
    while v.len() % 7 != 0 {
        v.push(None);
    }
    v
}
pub(super) fn ago(at: chrono::DateTime<Local>) -> String {
    let s = (Local::now() - at).num_seconds().max(0);
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

impl Desktop {
    // ------------------------------------------------------------------ Alt+Tab switcher
    /// Window ids, most recently used first.
    pub fn switcher_list(&self) -> Vec<u32> {
        self.windows.iter().rev().filter(|w| !w.closing).map(|w| w.id).collect()
    }
    /// Alt+Tab (forward) / Alt+Shift+Tab (backward): open the switcher or move the selection.
    pub fn key_switcher(&mut self, forward: bool) {
        if self.input_captured() || self.kiosk {
            return;
        }
        let n = self.switcher_list().len();
        if n < 2 {
            return;
        }
        self.launcher_open = false;
        self.qs_open = false;
        self.calendar_open = false;
        self.power_open = false;
        self.switcher = Some(match self.switcher {
            None => {
                if forward {
                    1
                } else {
                    n - 1
                }
            }
            Some(i) => {
                if forward {
                    (i + 1) % n
                } else {
                    (i + n - 1) % n
                }
            }
        });
    }
    /// Alt released (or a card clicked): bring the selected window to the front.
    pub fn switcher_commit(&mut self) {
        let Some(i) = self.switcher.take() else { return };
        let list = self.switcher_list();
        if let Some(&id) = list.get(i) {
            if let Some(k) = self.windows.iter().position(|w| w.id == id) {
                let mut w = self.windows.remove(k);
                w.minimized = false;
                self.windows.push(w);
            }
        }
    }
    pub fn switcher_card(&self, k: usize, n: usize) -> Rect {
        let (cw, ch, gap) = (132.0, 124.0, 12.0);
        let total = n as f32 * cw + (n as f32 - 1.0) * gap + 40.0;
        let s = self.screen_at(self.ui.mx, self.ui.my);
        let w = total.min(s.w - 40.0);
        let x0 = s.x + (s.w - w) / 2.0 + 20.0;
        let y = s.y + s.h / 2.0 - ch / 2.0;
        Rect::new(x0 + k as f32 * (cw + gap), y, cw, ch)
    }
    /// The installed application a hosted window belongs to (by app id / class), if any.
    pub(super) fn installed_idx_of_window(&self, wi: usize) -> Option<usize> {
        let AppKind::External(eid) = self.windows.get(wi)?.app else { return None };
        (0..self.installed.len()).find(|&i| self.app_matches(i, eid))
    }
    pub(super) fn window_icon(&self, i: usize) -> Icon {
        match self.windows[i].app {
            AppKind::External(id) => self.externals.get(&id).and_then(|e| glass_ui::icons::for_app(&e.app_id)).unwrap_or(Icon::Generic),
            a => app_icon_of(a),
        }
    }
    pub(super) fn draw_switcher(&mut self, c: &mut Canvas) {
        let Some(sel) = self.switcher else { return };
        let list = self.switcher_list();
        if list.len() < 2 {
            self.switcher = None;
            return;
        }
        let t = self.tokens.clone();
        let n = list.len().min(7);
        // visible window of at most 7 cards, kept around the selection
        let start = sel.saturating_sub(n - 1).min(list.len() - n);
        let panel = Rect::new(self.switcher_card(0, n).x - 20.0, self.switcher_card(0, n).y - 20.0, self.switcher_card(n - 1, n).right() - self.switcher_card(0, n).x + 40.0, 124.0 + 40.0);
        c.begin_layer(Rect::new(panel.x - 30.0, panel.y - 30.0, panel.w + 60.0, panel.h + 60.0), 1.0);
        c.soft_shadow(panel, 24.0, 24.0, 0.7);
        c.glass(panel, t.rad(24.0), &t);
        for k in 0..n {
            let idx = start + k;
            let Some(wi) = self.windows.iter().position(|w| w.id == list[idx]) else { continue };
            let card = self.switcher_card(k, n);
            let hov = card.contains(self.ui.mx, self.ui.my);
            if idx == sel {
                c.fill_rrect(card, 16.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
                c.stroke_rrect(card.inset(1.0), 15.0, 2.0, [t.accent[0], t.accent[1], t.accent[2], 230]);
            } else if hov {
                c.fill_rrect(card, 16.0, t.wash(24));
            }
            let ic = Rect::new(card.x + (card.w - 56.0) / 2.0, card.y + 16.0, 56.0, 56.0);
            self.draw_window_icon(c, ic, wi);
            if self.windows[wi].minimized {
                c.fill_rrect(ic, 14.0, [10, 14, 28, 110]);
            }
            let title = self.window_title(wi);
            let title = c.ellipsize(&title, 13.0, idx == sel, card.w - 16.0);
            let tw = c.text_width(&title, 13.0, idx == sel);
            c.text(card.x + (card.w - tw) / 2.0, card.y + 98.0, &title, 13.0, idx == sel, t.text);
        }
        c.end_layer();
    }
    /// Click on a switcher card.
    pub(super) fn switcher_click(&mut self) -> bool {
        let Some(_) = self.switcher else { return false };
        let list = self.switcher_list();
        let n = list.len().min(7);
        let start = self.switcher.unwrap().saturating_sub(n - 1).min(list.len() - n);
        let (mx, my) = (self.ui.mx, self.ui.my);
        if let Some(k) = (0..n).find(|&k| self.switcher_card(k, n).contains(mx, my)) {
            self.switcher = Some(start + k);
            self.switcher_commit();
        } else {
            self.switcher = None;
        }
        self.ui.clicked = false;
        true
    }

    // ------------------------------------------------------------------ volume / brightness pop-up
    pub fn show_osd(&mut self, kind: OsdKind, value: f32, muted: bool) {
        self.osd = Some(Osd { kind, value: value.clamp(0.0, 1.0), muted, age: 0.0 });
    }
    /// Volume keys: step the volume and show the pop-up.
    pub fn key_volume(&mut self, delta: i32) {
        let Some((v, _)) = self.sys.volume else { return };
        let cur = self.pending_volume.map(|(p, _)| p).unwrap_or(v);
        let nv = (cur as i32 + delta).clamp(0, 100) as u8;
        self.volume_changed(nv, cur);
        self.show_osd(OsdKind::Volume, nv as f32 / 100.0, false);
    }
    pub fn key_mute(&mut self) {
        let Some((v, m)) = self.sys.volume else { return };
        self.svc(Cmd::SetMute(!m));
        self.show_osd(OsdKind::Volume, v as f32 / 100.0, !m);
    }
    pub fn key_brightness(&mut self, delta: i32) {
        let Some((cur, max)) = self.sys.brightness else { return };
        let step = ((max as f32) * 0.05).max(1.0) as i32;
        let nv = (cur as i32 + delta.signum() * step).clamp(0, max as i32) as u32;
        self.svc(Cmd::SetBrightness(nv));
        self.show_osd(OsdKind::Brightness, nv as f32 / max.max(1) as f32, false);
    }
    pub(super) fn draw_osd(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let Some(o) = self.osd.as_mut() else { return false };
        o.age += dt;
        if o.age > OSD_MS {
            self.osd = None;
            return false;
        }
        let o = self.osd.clone().unwrap();
        let t = self.tokens.clone();
        let e = (o.age / 140.0).min(1.0) * (1.0 - ((o.age - (OSD_MS - 300.0)) / 300.0).clamp(0.0, 1.0));
        let wb = self.work_bounds();
        let r = Rect::new(wb.x + (wb.w - 260.0) / 2.0, wb.bottom() - 96.0 + (1.0 - e) * 10.0, 260.0, 58.0);
        c.begin_layer(Rect::new(r.x - 30.0, r.y - 30.0, r.w + 60.0, r.h + 60.0), e);
        c.soft_shadow(r, 29.0, 18.0, 0.55);
        c.glass(r, 29.0, &t);
        let (cx, cy) = (r.x + 32.0, r.y + r.h / 2.0);
        match o.kind {
            OsdKind::Volume => taskbar::speaker(c, cx - 10.0, cy - 7.0, o.muted || o.value <= 0.0, (o.value * 100.0) as u8, t.text),
            OsdKind::Brightness => {
                c.fill_circle(cx, cy, 5.0, t.text);
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    c.line(cx + a.cos() * 8.0, cy + a.sin() * 8.0, cx + a.cos() * 11.0, cy + a.sin() * 11.0, 1.8, t.text);
                }
            }
        }
        let track = Rect::new(r.x + 62.0, cy - 3.0, r.w - 62.0 - 24.0, 6.0);
        c.fill_rrect(track, 3.0, t.wash(60));
        let v = if o.muted { 0.0 } else { o.value };
        if v > 0.0 {
            c.fill_rrect(Rect::new(track.x, track.y, (track.w * v).max(6.0), 6.0), 3.0, t.text);
        }
        c.end_layer();
        true
    }

    // ------------------------------------------------------------------ calendar + notification centre
    pub fn toggle_calendar(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        self.calendar_open = !self.calendar_open;
        self.power_open = false;
        self.cal_month = 0;
        self.qs_open = false;
        self.launcher_open = false;
        self.power_pending = None;
    }
    pub fn calendar_rect(&self) -> Rect {
        let wb = self.work_bounds();
        let avail = (wb.h - 24.0).max(300.0);
        let want: f32 = 56.0 + 28.0 + 6.0 * 38.0 + 20.0 + 40.0 + 4.0 * 56.0 + 24.0;
        self.qs_anchor(352.0, want.min(avail))
    }
    /// Rows of notification history that fit under the calendar.
    fn history_rows(&self, panel: Rect) -> usize {
        let fixed = 56.0 + 28.0 + 6.0 * 38.0 + 20.0 + 40.0 + 24.0;
        (((panel.h - fixed) / 56.0).floor() as isize).clamp(1, 4) as usize
    }
    /// Row `k` of the notification list under the calendar (newest first), if it is shown.
    pub fn history_row_rect(&self, k: usize) -> Option<Rect> {
        let r = self.calendar_rect();
        let ny = r.y + 76.0 + 6.0 * 38.0 + 14.0;
        (k < self.history_rows(r).min(self.history.len())).then(|| Rect::new(r.x + 16.0, ny + 40.0 + k as f32 * 56.0, r.w - 32.0, 50.0))
    }
    pub(super) fn draw_calendar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = self.calendar_rect();
        c.begin_layer(r.inset(-44.0), 1.0);
        c.soft_shadow(r, 22.0, 22.0, 0.7);
        c.glass(r, t.rad(22.0), &t);
        let today = Local::now().date_naive();
        let (y, m) = month_at(today, self.cal_month);
        let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let x0 = r.x + 16.0;
        // header: month + year, prev / next / today
        c.text(x0 + 4.0, r.y + 36.0, &format!("{} {}", names[m as usize - 1], y), 18.0, true, t.text);
        let (prev, next, now) = (Rect::new(r.right() - 16.0 - 28.0 * 3.0 - 8.0, r.y + 14.0, 28.0, 28.0), Rect::new(r.right() - 16.0 - 28.0, r.y + 14.0, 28.0, 28.0), Rect::new(r.right() - 16.0 - 28.0 * 2.0 - 4.0, r.y + 14.0, 28.0, 28.0));
        for (rect, id, glyph) in [(prev, 9101u32, 0), (now, 9102, 1), (next, 9103, 2)] {
            let hov = rect.contains(self.ui.mx, self.ui.my);
            if hov {
                c.fill_rrect(rect, 8.0, t.wash(28));
            }
            if self.ui.focus == Some(id) {
                c.stroke_rrect(rect.inset(-1.0), 9.0, 2.0, t.text);
            }
            self.ui.ids.push(id);
            let (cx, cy) = (rect.x + 14.0, rect.y + 14.0);
            match glyph {
                0 => c.polyline(&[(cx + 3.0, cy - 6.0), (cx - 3.0, cy), (cx + 3.0, cy + 6.0)], 2.0, t.text),
                2 => c.polyline(&[(cx - 3.0, cy - 6.0), (cx + 3.0, cy), (cx - 3.0, cy + 6.0)], 2.0, t.text),
                _ => c.fill_circle(cx, cy, 4.0, t.text),
            }
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                match glyph {
                    0 => self.cal_month -= 1,
                    2 => self.cal_month += 1,
                    _ => self.cal_month = 0,
                }
            }
        }
        // weekday header and day grid
        let cw = (r.w - 32.0) / 7.0;
        for (k, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
            let w = c.text_width(d, 12.0, true);
            c.text(x0 + k as f32 * cw + (cw - w) / 2.0, r.y + 66.0, d, 12.0, true, t.text_dim);
        }
        for (k, day) in month_grid(y, m).iter().enumerate() {
            let Some(day) = day else { continue };
            let (col, row) = (k % 7, k / 7);
            let cell = Rect::new(x0 + col as f32 * cw, r.y + 76.0 + row as f32 * 38.0, cw, 38.0);
            let is_today = (y, m, *day) == (today.year(), today.month(), today.day());
            let (cx, cy) = (cell.x + cell.w / 2.0, cell.y + 19.0);
            if is_today {
                c.fill_circle(cx, cy, 15.0, t.accent);
            } else if cell.contains(self.ui.mx, self.ui.my) {
                c.fill_circle(cx, cy, 15.0, t.wash(24));
            }
            let s = day.to_string();
            let w = c.text_width(&s, 14.0, is_today);
            c.text(cx - w / 2.0, cy + 5.0, &s, 14.0, is_today, if is_today { [255, 255, 255, 255] } else if col == 0 || col == 6 { t.text_dim } else { t.text });
        }
        // notification history
        let ny = r.y + 76.0 + 6.0 * 38.0 + 14.0;
        c.fill_rrect(Rect::new(x0, ny - 6.0, r.w - 32.0, 1.0), 0.0, t.wash(30));
        c.text(x0 + 4.0, ny + 22.0, "Notifications", 14.0, true, t.text);
        let clear = Rect::new(r.right() - 16.0 - 84.0, ny + 4.0, 84.0, 28.0);
        if !self.history.is_empty() && self.ui.button(c, &t, 9104, clear, "Clear all", false) {
            self.history.clear();
        }
        let rows = self.history_rows(r);
        if self.history.is_empty() {
            c.text(x0 + 4.0, ny + 64.0, "No notifications", 13.0, false, t.text_dim);
        }
        let hist: Vec<HistItem> = self.history.iter().rev().take(rows).cloned().collect();
        let mut chosen = None;
        for (k, h) in hist.iter().enumerate() {
            let row = Rect::new(x0, ny + 40.0 + k as f32 * 56.0, r.w - 32.0, 50.0);
            // one that leads somewhere can be clicked
            let leads = !h.target.is_empty();
            let over = leads && row.contains(self.ui.mx, self.ui.my);
            c.fill_rrect(row, 12.0, t.wash(if over { 32 } else { 16 }));
            if over && self.ui.clicked {
                chosen = Some(h.clone());
            }
            c.fill_rrect(Rect::new(row.x + 10.0, row.y + 12.0, 3.0, row.h - 24.0), 1.5, t.accent);
            let when = ago(h.at);
            let ww = c.text_width(&when, 11.0, false);
            c.text(row.right() - 12.0 - ww, row.y + 20.0, &when, 11.0, false, t.text_dim);
            let title = c.ellipsize(&h.title, 13.0, true, row.w - 40.0 - ww);
            c.text(row.x + 24.0, row.y + 20.0, &title, 13.0, true, t.text);
            let body = c.ellipsize(&h.body, 12.0, false, row.w - 40.0);
            c.text(row.x + 24.0, row.y + 39.0, &body, 12.0, false, t.text_dim);
        }
        if self.history.len() > rows {
            let more = format!("+{} more", self.history.len() - rows);
            c.text(x0 + 4.0, r.bottom() - 10.0, &more, 11.0, false, t.text_dim);
        }
        c.end_layer();
        if let Some(h) = chosen {
            self.ui.clicked = false;
            if self.open_notification(h.ext_id, &h.target, &h.app) {
                self.calendar_open = false;
            }
        }
    }

    // ------------------------------------------------------------------ taskbar tooltips
    pub(super) fn update_tooltip(&mut self, dt: f32) -> bool {
        let (mx, my) = (self.ui.mx, self.ui.my);
        let blocked = self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.drag.is_some() || self.switcher.is_some();
        let hovered = if blocked || !self.dock_rect().contains(mx, my) { None } else { (0..self.dock_slots().len()).find(|&i| self.dock_item(i).contains(mx, my)) };
        match hovered {
            Some(i) => {
                if self.tip.0 != Some(i) {
                    self.tip = (Some(i), 0.0);
                }
                self.tip.1 += dt;
            }
            None => self.tip = (None, 0.0),
        }
        hovered.is_some()
    }
    pub fn tooltip_text(&self, slot: usize) -> Option<String> {
        Some(match *self.dock_slots().get(slot)? {
            DockSlot::Launcher => "Applications".into(),
            DockSlot::App(a) => APPS[a].name.into(),
            DockSlot::Pinned(p) => self.installed.get(p)?.name.clone(),
            DockSlot::Window(id) => {
                let i = self.windows.iter().position(|w| w.id == id)?;
                self.window_title(i)
            }
        })
    }
    pub(super) fn draw_tooltip(&mut self, c: &mut Canvas) {
        let (Some(i), ms) = self.tip else { return };
        if ms < 450.0 {
            return;
        }
        let Some(text) = self.tooltip_text(i) else { return };
        let t = self.tokens.clone();
        let text = c.ellipsize(&text, 13.0, true, 260.0);
        let w = c.text_width(&text, 13.0, true) + 28.0;
        let item = self.dock_item(i);
        let (tw, th) = (w, 30.0);
        let g = 14.0;
        let (mut x, mut y) = match self.bar_pos() {
            1 => (item.right() + g, item.y + (item.h - th) / 2.0),
            3 => (item.x - g - tw, item.y + (item.h - th) / 2.0),
            2 => (item.x + (item.w - tw) / 2.0, item.bottom() + g),
            _ => (item.x + (item.w - tw) / 2.0, item.y - g - th),
        };
        let screen = self.screen_of(item);
        x = x.clamp(screen.x + 6.0, (screen.right() - tw - 6.0).max(screen.x + 6.0));
        y = y.clamp(screen.y + 6.0, (screen.bottom() - th - 6.0).max(screen.y + 6.0));
        let r = Rect::new(x, y, tw, th);
        c.begin_layer(Rect::new(r.x - 20.0, r.y - 20.0, r.w + 40.0, r.h + 40.0), ((ms - 450.0) / 120.0).min(1.0));
        c.soft_shadow(r, 10.0, 10.0, 0.5);
        c.glass(r, 10.0, &t);
        c.text(r.x + 14.0, r.y + 20.0, &text, 13.0, true, t.text);
        c.end_layer();
    }

    // ------------------------------------------------------------------ battery alert
    pub fn check_battery(&mut self) {
        match self.sys.battery {
            Some((p, false)) if p <= 15 && !self.low_batt_warned => {
                self.low_batt_warned = true;
                self.notify("Battery low", &format!("{p}% remaining. Plug in soon."));
            }
            Some((p, ch)) if ch || p > 25 => self.low_batt_warned = false,
            _ => {}
        }
    }

    // ------------------------------------------------------------------ Super-key shortcuts
    /// Super+Left / Right: snap the top window to a half. Super+Up maximizes; Super+Down restores, then minimizes.
    pub fn key_snap_arrow(&mut self, dir: char) {
        if self.input_captured() || self.kiosk {
            return;
        }
        let Some(i) = self.top_index() else { return };
        match dir {
            'l' => self.snap_window(i, 0, 0),
            'r' => self.snap_window(i, 0, 1),
            'u' => {
                if self.windows[i].restore.is_none() {
                    self.toggle_maximize_at(i);
                } else {
                    // snapped: grow to the whole work area, keeping the size to restore to
                    self.windows[i].rect = self.work_area_in(self.screen_of(self.windows[i].rect));
                    self.snapped.remove(&self.windows[i].id);
                    self.notify_resized(i);
                }
            }
            _ => {
                if self.windows[i].restore.is_some() {
                    self.toggle_maximize_at(i);
                } else {
                    self.minimize_at(i);
                }
            }
        }
    }
    /// Super+<letter>. Returns true when the combination is ours.
    pub fn super_shortcut(&mut self, key: &str) -> bool {
        if self.input_captured() || self.kiosk {
            return true; // swallowed: no shortcut works on the lock screen or in a kiosk session
        }
        match key.to_ascii_lowercase().as_str() {
            "d" => self.toggle_show_desktop(),
            "e" => {
                if let Some(i) = self.installed.iter().position(|a| a.id == "glass-files.desktop" || a.wm_class == "glass-files") {
                    self.activate_dock_slot(DockSlot::Pinned(i));
                } else {
                    self.notify("Files is not installed", "Install the glass-files package.");
                }
            }
            "i" => self.open_settings_page(P_NETWORK),
            "a" => self.toggle_quick_settings(),
            "n" => self.toggle_calendar(),
            "w" => self.toggle_widget_edit(),
            "s" => self.new_note_somewhere(),
            "t" => self.key_dock_focus(),
            "tab" => self.toggle_overview(),
            "desk-" => self.step_desktop(-1),
            "desk+" => self.step_desktop(1),
            "movedesk-" => self.move_top_window_desktop(-1),
            "movedesk+" => self.move_top_window_desktop(1),
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() && d != "0" && ((d.as_bytes()[0] - b'1') as usize) < self.desktop_count() => self.switch_desktop((d.as_bytes()[0] - b'1') as usize),
            " " => self.toggle_launcher(),
            "l" => self.lock_now(),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------------ desktop / title-bar menus
    fn open_ctx_at(&mut self, items: Vec<(String, CtxAct)>, x: f32, y: f32) {
        if items.is_empty() {
            return;
        }
        let (w, h) = (232.0, items.len() as f32 * 36.0 + 12.0);
        let (x, y) = self.keep_on_screen(x, y, w, h, 8.0);
        self.ctx = Some(CtxMenu { rect: Rect::new(x, y, w, h), items });
        self.ctx_anim = Spring::new(0.0, SPRING_POP);
        self.ctx_anim.target = 1.0;
    }
    pub(super) fn desktop_menu(&mut self, x: f32, y: f32) {
        let mode = if self.tokens.dark { "Switch to light mode" } else { "Switch to dark mode" };
        let items = vec![
            ("New sticky note".to_string(), CtxAct::NewSticky(x, y)),
            ("Open Notes".to_string(), CtxAct::OpenApp(AppKind::Notes)),
            ("Edit widgets".to_string(), CtxAct::EditWidgets),
            ("Appearance…".to_string(), CtxAct::Page(P_APPEARANCE)),
            (mode.to_string(), CtxAct::ToggleTheme),
            ("Taskbar settings…".to_string(), CtxAct::Page(P_TASKBAR)),
            ("Settings".to_string(), CtxAct::Page(P_NETWORK)),
            ("Task Manager".to_string(), CtxAct::OpenApp(AppKind::Tasks)),
            ("Log out".to_string(), CtxAct::Logout),
        ];
        let mut items = items;
        if let Some(app) = self.installed.iter().find(|a| a.id == "glass-feedback.desktop") {
            items.insert(items.len() - 1, ("Write feedback…".to_string(), CtxAct::Launch(crate::apps::launch_argv(app))));
        }
        self.open_ctx_at(items, x, y);
    }
    /// Right-click on a part of the taskbar with no app.
    pub(super) fn bar_menu(&mut self, x: f32, y: f32) {
        let items = vec![("Task Manager".to_string(), CtxAct::OpenApp(AppKind::Tasks)), ("Taskbar settings…".to_string(), CtxAct::Page(P_TASKBAR))];
        self.open_ctx_at(items, x, y);
    }
    pub(super) fn widget_menu(&mut self, i: usize, x: f32, y: f32) {
        let p = &self.widgets.items[i];
        let names = ["Small", "Medium", "Large"];
        let mut items: Vec<(String, CtxAct)> = vec![];
        let n = p.w.sizes().len();
        if n > 1 {
            for s in 0..n {
                if crate::desktop::widgets::preset(p.w.sizes()[s]) != (p.width, p.height) {
                    items.push((format!("Make {}", names[s.min(2)].to_lowercase()), CtxAct::WidgetSize(i, s)));
                }
            }
        }
        for (k, name) in p.w.styles().iter().enumerate() {
            if k != p.w.style() {
                items.push((format!("Style: {name}"), CtxAct::WidgetStyle(i, k)));
            }
        }
        if p.w.card_choice() {
            items.push((if p.w.bare() { "Show card".into() } else { "Hide card".into() }, CtxAct::WidgetCard(i)));
        }
        if p.w.shortcut().is_some() {
            items.insert(0, ("Edit shortcut…".into(), CtxAct::EditShortcut(i)));
        }
        let bold = p.letters.bold.unwrap_or(self.settings.widget_bold);
        let size = p.letters.size.unwrap_or(self.settings.widget_text);
        items.push(("Font…".into(), CtxAct::WidgetFont(i)));
        if size < glass_ui::settings::WIDGET_TEXT.1 - 0.01 {
            items.push(("Larger text".into(), CtxAct::WidgetText(i, true)));
        }
        if size > glass_ui::settings::WIDGET_TEXT.0 + 0.01 {
            items.push(("Smaller text".into(), CtxAct::WidgetText(i, false)));
        }
        items.push((if bold { "Normal weight".into() } else { "Bold text".into() }, CtxAct::WidgetBold(i)));
        if !p.letters.is_default() {
            items.push(("Default lettering".into(), CtxAct::WidgetLettersReset(i)));
        }
        match p.w.note() {
            // a note's own actions come first
            Some(id) => {
                let mut all = vec![
                    ("Edit note".to_string(), CtxAct::EditSticky(id)),
                    ("Colour…".to_string(), CtxAct::StickyColours(id)),
                    ("Copy text".to_string(), CtxAct::CopySticky(id)),
                    ("Duplicate".to_string(), CtxAct::DuplicateSticky(id)),
                ];
                if self.widgets.edit {
                    // while editing widgets a note is moved and resized, not written in
                    all.retain(|a| matches!(a.1, CtxAct::DuplicateSticky(_) | CtxAct::CopySticky(_)));
                }
                all.append(&mut items);
                items = all;
                items.push(("Delete note".to_string(), CtxAct::DeleteSticky(id)));
            }
            None => items.push(("Remove widget".to_string(), CtxAct::RemoveWidget(i))),
        }
        let done = if self.widgets.edit { "Done editing" } else { "Move and resize widgets" };
        items.push((done.to_string(), CtxAct::EditWidgets));
        self.open_ctx_at(items, x, y);
    }
    /// Right-click on the empty desktop while editing widgets.
    pub(super) fn widget_editor_menu(&mut self, x: f32, y: f32) {
        let mut items: Vec<(String, CtxAct)> = self.widgets.registry.kinds().into_iter().filter_map(|k| self.widgets.registry.create(k).map(|w| (format!("Add {}", w.title().to_lowercase()), CtxAct::AddWidget(w.kind())))).collect();
        items.push(("Done editing".to_string(), CtxAct::EditWidgets));
        self.open_ctx_at(items, x, y);
    }
    pub(super) fn title_menu(&mut self, wid: u32, x: f32, y: f32) {
        let Some(w) = self.windows.iter().find(|w| w.id == wid) else { return };
        let items = vec![
            (if w.restore.is_some() { "Restore" } else { "Maximize" }.to_string(), CtxAct::ToggleMax(wid)),
            ("Minimize".to_string(), CtxAct::Minimize(wid)),
            ("Snap left".to_string(), CtxAct::Snap(wid, 0, 0)),
            ("Snap right".to_string(), CtxAct::Snap(wid, 0, 1)),
        ];
        let mut items = items;
        for d in 0..self.desktop_count() {
            if d != self.cur_desk {
                items.push((format!("Move to Desktop {}", d + 1), CtxAct::MoveToDesktop(wid, d)));
            }
        }
        if let Some(i) = self.windows.iter().position(|w| w.id == wid) {
            if self.window_app_key(i).is_some() {
                let on = self.has_electric(i);
                items.push((if on { "Electric border: off" } else { "Electric border: on" }.to_string(), CtxAct::Electric(wid, !on)));
            }
        }
        items.push(("Close".to_string(), CtxAct::Close(wid)));
        self.open_ctx_at(items, x, y);
    }
}

// ---------------------------------------------------------------------- launcher: calculator and web addresses
/// Evaluate `+ - * / ^ %` with parentheses and unary minus. `None` for anything that is not an arithmetic expression
/// (plain numbers and text are not "calculations"), for division by zero and for non-finite results.
pub fn eval_expr(q: &str) -> Option<f64> {
    let q = q.trim();
    if q.is_empty() || !q.chars().any(|c| c.is_ascii_digit()) || !q.chars().any(|c| "+-*/^%(×÷".contains(c)) {
        return None;
    }
    if q.chars().any(|c| !(c.is_ascii_digit() || " .+-*/^%()×÷x,".contains(c))) {
        return None;
    }
    let chars: Vec<char> = q.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        '×' | 'x' => '*',
        '÷' => '/',
        ',' => '.',
        c => c,
    }).collect();
    struct P {
        c: Vec<char>,
        i: usize,
    }
    impl P {
        fn peek(&self) -> Option<char> {
            self.c.get(self.i).copied()
        }
        fn expr(&mut self) -> Option<f64> {
            let mut v = self.term()?;
            while let Some(op @ ('+' | '-')) = self.peek() {
                self.i += 1;
                let r = self.term()?;
                v = if op == '+' { v + r } else { v - r };
            }
            Some(v)
        }
        fn term(&mut self) -> Option<f64> {
            let mut v = self.power()?;
            while let Some(op @ ('*' | '/' | '%')) = self.peek() {
                self.i += 1;
                let r = self.power()?;
                v = match op {
                    '*' => v * r,
                    '/' => {
                        if r == 0.0 {
                            return None;
                        }
                        v / r
                    }
                    _ => {
                        if r == 0.0 {
                            return None;
                        }
                        v % r
                    }
                };
            }
            Some(v)
        }
        fn power(&mut self) -> Option<f64> {
            let base = self.unary()?;
            if self.peek() == Some('^') {
                self.i += 1;
                let e = self.power()?; // right associative
                return Some(base.powf(e));
            }
            Some(base)
        }
        fn unary(&mut self) -> Option<f64> {
            match self.peek()? {
                '-' => {
                    self.i += 1;
                    Some(-self.unary()?)
                }
                '+' => {
                    self.i += 1;
                    self.unary()
                }
                _ => self.atom(),
            }
        }
        fn atom(&mut self) -> Option<f64> {
            if self.peek()? == '(' {
                self.i += 1;
                let v = self.expr()?;
                if self.peek()? != ')' {
                    return None;
                }
                self.i += 1;
                return Some(v);
            }
            let start = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '.') {
                self.i += 1;
            }
            self.c[start..self.i].iter().collect::<String>().parse::<f64>().ok()
        }
    }
    let mut p = P { c: chars, i: 0 };
    let v = p.expr()?;
    (p.i == p.c.len() && v.is_finite()).then_some(v)
}
/// 14 -> "14", 0.1+0.2 -> "0.3", large values keep full precision without trailing zeros.
pub fn format_number(v: f64) -> String {
    if v.abs() >= 1e15 || (v != 0.0 && v.abs() < 1e-9) {
        return format!("{v:e}");
    }
    let s = format!("{:.10}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" { "0".into() } else { s.to_string() }
}
/// "example.com/page", "www.x.org" or "https://…" typed in the launcher: the https URL to open, if it looks like an address.
pub fn as_web_address(q: &str) -> Option<String> {
    let q = q.trim();
    if q.is_empty() || q.contains(char::is_whitespace) || q.len() > 2000 {
        return None;
    }
    let lower = q.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(q.to_string());
    }
    let host = q.split(['/', '?', '#']).next()?;
    let labels: Vec<&str> = host.split('.').collect();
    let tld_ok = labels.last().map(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or(false);
    let chars_ok = host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    (labels.len() >= 2 && labels.iter().all(|l| !l.is_empty()) && tld_ok && chars_ok).then(|| format!("https://{q}"))
}

#[cfg(test)]
mod calc_tests {
    use super::*;

    #[test]
    fn arithmetic() {
        let cases: &[(&str, f64)] = &[("2+3*4", 14.0), ("(2+3)*4", 20.0), ("2^3^2", 512.0), ("-3+5", 2.0), ("10/4", 2.5), ("7 % 4", 3.0), ("1.5*2", 3.0), ("2×3", 6.0), ("9÷3", 3.0), ("-(2+3)", -5.0), ("2*-3", -6.0), ("0,5+0,25", 0.75)];
        for (q, want) in cases {
            let got = eval_expr(q).unwrap_or_else(|| panic!("{q} did not evaluate"));
            assert!((got - want).abs() < 1e-9, "{q} = {got}, want {want}");
        }
    }
    #[test]
    fn not_calculations() {
        for q in ["", "42", "hello", "files", "2+", "(2+3", "2+3)", "1/0", "5%0", "abc+1", "3..4+1", "1 2", "Notes 2"] {
            assert!(eval_expr(q).is_none(), "{q:?} must not be a calculation");
        }
    }
    #[test]
    fn number_formatting() {
        assert_eq!(format_number(14.0), "14");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(2.5), "2.5");
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
    }
    #[test]
    fn web_addresses() {
        assert_eq!(as_web_address("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(as_web_address("www.rust-lang.org/learn?x=1").as_deref(), Some("https://www.rust-lang.org/learn?x=1"));
        assert_eq!(as_web_address("https://a.b/c").as_deref(), Some("https://a.b/c"));
        for q in ["settings", "my notes.txt", "a.b", "1.2", "notes.", ".com", "two words.com", ""] {
            assert!(as_web_address(q).is_none(), "{q:?}");
        }
    }
    #[test]
    fn month_grid_math() {
        let g = month_grid(2026, 11);
        assert_eq!(g.iter().flatten().count(), 30);
        assert_eq!(g.iter().position(|d| *d == Some(1)), Some(0), "Nov 1 2026 is a Sunday");
        assert_eq!(month_at(chrono::NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(), 2), (2027, 1));
    }
}
