//! Drawing the calendar and turning the pointer into actions.
use crate::app::{App, Chosen, Dialog, Drag, Field, Form, View};
use crate::google::Error;
use crate::model::{from_local, Event, Occurrence, Repeat, When};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime};
use glass_app::Request;
use glass_ui::edit::Editor;
use glass_ui::{Canvas, Rect, Tokens};

pub const SIDE_W: f32 = 244.0;
const SIDE_FROM: f32 = 760.0;
pub const TOP_H: f32 = 56.0;
/// Height of an hour in week and day views.
pub const HOUR: f32 = 46.0;
const GUTTER: f32 = 58.0;
const CHIP: f32 = 19.0;
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

type Rgba = [u8; 4];
fn alpha(c: [u8; 3], a: u8) -> Rgba {
    [c[0], c[1], c[2], a]
}
/// Black or white, whichever reads on the colour.
fn ink_on(c: [u8; 3]) -> Rgba {
    let l = 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32;
    if l > 150.0 { [16, 18, 26, 255] } else { [255, 255, 255, 255] }
}
fn month_name(d: NaiveDate) -> &'static str {
    MONTHS[d.month0() as usize]
}
fn minutes(t: NaiveDateTime, day: NaiveDate) -> i64 {
    (t - day.and_hms_opt(0, 0, 0).expect("midnight")).num_minutes()
}

/// Share the width between events that overlap: (occurrence, column, columns).
fn columns(mut items: Vec<(usize, i64, i64)>) -> Vec<(usize, usize, usize)> {
    items.sort_by_key(|x| (x.1, -(x.2 - x.1)));
    let mut out = vec![];
    let mut group: Vec<(usize, usize)> = vec![];
    let mut ends: Vec<i64> = vec![];
    let mut group_end = i64::MIN;
    let mut flush = |group: &mut Vec<(usize, usize)>, n: usize| out.extend(group.drain(..).map(|(i, c)| (i, c, n)));
    for (i, a, b) in items {
        // very short events still need room to be seen
        let b = b.max(a + 22);
        if a >= group_end {
            flush(&mut group, ends.len());
            ends.clear();
        }
        let col = ends.iter().position(|&e| e <= a).unwrap_or(ends.len());
        if col == ends.len() {
            ends.push(b);
        } else {
            ends[col] = b;
        }
        group_end = group_end.max(b);
        group.push((i, col));
    }
    flush(&mut group, ends.len());
    out
}

impl App {
    pub fn side_width(&self) -> f32 {
        if self.w >= SIDE_FROM { SIDE_W } else { 0.0 }
    }
    /// Where a control was drawn.
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    /// The names of everything clickable as drawn (tests).
    pub fn controls(&self, prefix: &str) -> Vec<String> {
        self.hits.iter().filter(|h| h.0.starts_with(prefix)).map(|h| h.0.clone()).collect()
    }
    fn modal(&self) -> bool {
        self.dialog.is_some()
    }
    fn over(&self, r: Rect) -> bool {
        r.contains(self.mx, self.my)
    }
    fn button(&mut self, c: &mut Canvas, name: &str, r: Rect, label: &str, style: u8) {
        let t = self.tokens.clone();
        let hover = self.over(r);
        let (fill, ink) = match style {
            // primary
            1 => (t.accent, t.accent_text),
            // chosen segment
            2 => (alpha([t.accent[0], t.accent[1], t.accent[2]], 100), t.text),
            // dangerous
            3 => (t.danger, [30, 8, 8, 255]),
            _ => (t.wash(if hover { 44 } else { 24 }), t.text),
        };
        c.fill_rrect(r, 8.0, fill);
        if hover && style != 0 {
            c.stroke_rrect(r.inset(0.5), 8.0, 1.0, t.wash(120));
        }
        let label = c.ellipsize(label, 13.0, true, r.w - 8.0);
        let w = c.text_width(&label, 13.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, &label, 13.0, true, ink);
        self.hits.push((name.to_string(), r));
    }
    fn arrow(&mut self, c: &mut Canvas, name: &str, r: Rect, forward: bool) {
        let t = self.tokens.clone();
        if self.over(r) {
            c.fill_rrect(r, 7.0, t.wash(40));
        }
        let (x, y, d) = (r.x + r.w / 2.0, r.y + r.h / 2.0, if forward { 1.0 } else { -1.0 });
        c.line(x - 2.5 * d, y - 5.0, x + 2.5 * d, y, 1.8, t.text);
        c.line(x + 2.5 * d, y, x - 2.5 * d, y + 5.0, 1.8, t.text);
        self.hits.push((name.to_string(), r));
    }

    pub(crate) fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = c.logical_size();
        (self.w, self.h) = (w, h);
        let t = self.tokens.clone();
        c.clear();
        let base: Rgba = if t.high_contrast {
            if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        } else {
            let s = t.opaque_surface;
            [s[0], s[1], s[2], if t.opaque { 255 } else { 214 }]
        };
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, base);
        self.hits.clear();
        let side = self.side_width();
        if side > 0.0 {
            self.draw_sidebar(c);
        }
        self.draw_toolbar(c);
        match self.view {
            View::Month => self.draw_month(c),
            View::Week | View::Day => self.draw_week(c),
        }
        if let Some((s, _)) = &self.status {
            let s = c.ellipsize(s, 12.5, false, w - 60.0);
            let sw = c.text_width(&s, 12.5, false);
            let r = Rect::new(w - sw - 34.0, h - 36.0, sw + 22.0, 26.0);
            c.fill_rrect(r, 9.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 248]);
            c.stroke_rrect(r.inset(0.5), 9.0, 1.0, t.wash(60));
            c.text(r.x + 11.0, r.y + 17.5, &s, 12.5, false, t.text);
        }
        if self.modal() {
            self.draw_dialog(c);
        }
    }
    fn sync_line(&self) -> (String, bool) {
        let waiting = self.lock().waiting();
        let unsent = if waiting > 0 { format!(" · {waiting} to send") } else { String::new() };
        if self.syncing() {
            return ("Syncing…".into(), false);
        }
        match &self.sync_error {
            Some(Error::Offline(_)) => (format!("Offline{unsent}"), true),
            Some(Error::SignIn(_)) => ("Sign in again to sync".into(), true),
            Some(e) => (e.to_string(), true),
            None => match self.lock().data.last_sync {
                Some(at) => {
                    let m = (chrono::Utc::now() - at).num_minutes().max(0);
                    let ago = match m {
                        0 => "just now".to_string(),
                        1..=59 => format!("{m} min ago"),
                        60..=1439 => format!("{} h ago", m / 60),
                        _ => at.with_timezone(&Local).format("%-d %b").to_string(),
                    };
                    (format!("Synced {ago}{unsent}"), false)
                }
                None => (format!("Not synced yet{unsent}"), false),
            },
        }
    }
    fn draw_sidebar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let h = self.h;
        c.fill_rrect(Rect::new(0.0, 0.0, SIDE_W, h), 0.0, t.wash(12));
        c.fill_rrect(Rect::new(SIDE_W - 1.0, 0.0, 1.0, h), 0.0, t.wash(30));
        self.button(c, "new", Rect::new(16.0, 12.0, SIDE_W - 32.0, 34.0), "+  New event", 1);
        // the little month
        let sel = self.selected;
        c.text(18.0, 78.0, &format!("{} {}", month_name(sel), sel.year()), 13.5, true, t.text);
        self.arrow(c, "mini:prev", Rect::new(SIDE_W - 66.0, 63.0, 22.0, 22.0), false);
        self.arrow(c, "mini:next", Rect::new(SIDE_W - 40.0, 63.0, 22.0, 22.0), true);
        let cell = (SIDE_W - 24.0) / 7.0;
        for (k, d) in DAYS.iter().enumerate() {
            let w = c.text_width(&d[..1], 11.0, true);
            c.text(12.0 + k as f32 * cell + (cell - w) / 2.0, 102.0, &d[..1], 11.0, true, t.text_dim);
        }
        let first = sel.with_day(1).unwrap_or(sel);
        let start = first - Duration::days(first.weekday().num_days_from_sunday().into());
        for k in 0..42 {
            let day = start + Duration::days(k);
            let r = Rect::new(12.0 + (k % 7) as f32 * cell, 108.0 + (k / 7) as f32 * 25.0, cell, 24.0);
            let dot = Rect::new(r.x + (cell - 22.0) / 2.0, r.y + 1.0, 22.0, 22.0);
            if day == self.today {
                c.fill_rrect(dot, 11.0, t.accent);
            } else if day == sel {
                c.fill_rrect(dot, 11.0, t.wash(56));
            } else if self.over(r) {
                c.fill_rrect(dot, 11.0, t.wash(26));
            }
            let label = day.day().to_string();
            let w = c.text_width(&label, 11.5, false);
            let ink = if day == self.today { t.accent_text } else if day.month() == sel.month() { t.text } else { t.wash(90) };
            c.text(r.x + (cell - w) / 2.0, r.y + 16.0, &label, 11.5, false, ink);
            self.hits.push((format!("mini:{day}"), r));
        }
        // calendars
        let mut y = 280.0;
        c.text(18.0, y, "Calendars", 12.0, true, t.text_dim);
        y += 10.0;
        let calendars = self.lock().data.calendars.clone();
        let google_top = h - 118.0;
        for cal in &calendars {
            let r = Rect::new(10.0, y, SIDE_W - 20.0, 27.0);
            if r.bottom() > google_top - 4.0 {
                c.text(18.0, y + 16.0, "…", 13.0, false, t.text_dim);
                break;
            }
            if self.over(r) {
                c.fill_rrect(r, 7.0, t.wash(22));
            }
            let b = Rect::new(18.0, y + 6.0, 15.0, 15.0);
            if cal.visible {
                c.fill_rrect(b, 4.0, alpha(cal.color, 255));
                let ink = ink_on(cal.color);
                c.line(b.x + 3.5, b.y + 8.0, b.x + 6.5, b.y + 11.0, 1.7, ink);
                c.line(b.x + 6.5, b.y + 11.0, b.x + 11.5, b.y + 4.5, 1.7, ink);
            } else {
                c.stroke_rrect(b.inset(0.7), 4.0, 1.5, alpha(cal.color, 255));
            }
            let name = c.ellipsize(&cal.name, 13.0, false, SIDE_W - 64.0);
            c.text(42.0, y + 18.0, &name, 13.0, false, if cal.visible { t.text } else { t.text_dim });
            self.hits.push((format!("cal:{}", cal.id), r));
            y += 28.0;
        }
        c.fill_rrect(Rect::new(16.0, google_top, SIDE_W - 32.0, 1.0), 0.0, t.wash(36));
        if self.connected() {
            let (line, bad) = self.sync_line();
            c.text(18.0, google_top + 24.0, "Google Calendar", 12.0, true, t.text);
            let line = c.ellipsize(&line, 12.0, false, SIDE_W - 36.0);
            c.text(18.0, google_top + 43.0, &line, 12.0, false, if bad { [235, 150, 60, 255] } else { t.text_dim });
            let again = matches!(self.sync_error, Some(Error::SignIn(_)));
            self.button(c, if again { "connect" } else { "sync" }, Rect::new(16.0, google_top + 54.0, SIDE_W - 32.0, 28.0), if again { "Sign in again" } else { "Sync now" }, if again { 1 } else { 0 });
            self.button(c, "disconnect", Rect::new(16.0, google_top + 86.0, SIDE_W - 32.0, 24.0), "Disconnect", 0);
        } else {
            c.text(18.0, google_top + 30.0, "See your Google events here", 12.0, false, t.text_dim);
            self.button(c, "connect", Rect::new(16.0, google_top + 44.0, SIDE_W - 32.0, 32.0), "Connect Google…", 0);
        }
    }
    fn draw_toolbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let side = self.side_width();
        let width = self.w - side;
        let mut x = side + 14.0;
        self.button(c, "today", Rect::new(x, 13.0, 62.0, 30.0), "Today", 0);
        x += 70.0;
        self.arrow(c, "prev", Rect::new(x, 13.0, 28.0, 30.0), false);
        self.arrow(c, "next", Rect::new(x + 30.0, 13.0, 28.0, 30.0), true);
        x += 68.0;
        // from the right: the views, and a new-event button when the side bar is hidden
        let compact = width < 580.0;
        let seg = if compact { 30.0 } else { 62.0 };
        let mut right = self.w - 14.0 - 3.0 * seg;
        let views_at = right;
        if side == 0.0 {
            right -= 40.0;
            self.button(c, "new", Rect::new(right, 13.0, 32.0, 30.0), "+", 1);
            let bw = if compact { 32.0 } else { 66.0 };
            right -= bw + 6.0;
            if !self.connected() {
                self.button(c, "connect", Rect::new(right, 13.0, bw, 30.0), if compact { "G" } else { "Google…" }, 0);
            } else {
                self.button(c, "sync", Rect::new(right, 13.0, bw, 30.0), if compact { "⟳" } else { "Sync" }, 0);
            }
        }
        for (k, (name, label, view)) in [("view:month", "Month", View::Month), ("view:week", "Week", View::Week), ("view:day", "Day", View::Day)].into_iter().enumerate() {
            let r = Rect::new(views_at + k as f32 * seg, 13.0, seg - 2.0, 30.0);
            let style = if self.view == view { 2 } else { 0 };
            self.button(c, name, r, if compact { &label[..1] } else { label }, style);
        }
        let (a, b) = self.range();
        let short = |d: NaiveDate| &month_name(d)[..3];
        let title = match self.view {
            View::Month => format!("{} {}", month_name(self.selected), self.selected.year()),
            View::Day => self.selected.format("%A, %-d %B %Y").to_string(),
            View::Week if a.month() == b.month() => format!("{} {} – {}, {}", short(a), a.day(), b.day(), a.year()),
            View::Week => format!("{} {} – {} {}, {}", short(a), a.day(), short(b), b.day(), b.year()),
        };
        let room = right - x - 10.0;
        if room > 40.0 {
            // a shorter form before cutting it off
            let title = if c.text_width(&title, 18.0, true) <= room {
                title
            } else if self.view == View::Day {
                format!("{} {}", short(self.selected), self.selected.day())
            } else {
                short(self.selected).to_string()
            };
            let title = c.ellipsize(&title, 18.0, true, room);
            c.text(x, 34.0, &title, 18.0, true, t.text);
        }
    }
    fn colour_of(&self, calendar: &str) -> [u8; 3] {
        self.lock().calendar(calendar).map_or([121, 134, 203], |c| c.color)
    }
    fn is_chosen(&self, e: &Event, day: NaiveDate) -> bool {
        self.chosen.as_ref().is_some_and(|c| c.id == e.id && c.calendar == e.calendar && c.day == day)
    }
    /// A one-line event: a filled bar for all-day ones, a dot and time otherwise.
    fn chip(&mut self, c: &mut Canvas, r: Rect, e: &Event, o: &Occurrence, filled: bool) {
        let t = self.tokens.clone();
        let colour = self.colour_of(&e.calendar);
        let title = if e.title.is_empty() { "No title" } else { &e.title };
        let chosen = self.is_chosen(e, o.start.date());
        let hover = self.over(r) && !self.modal();
        if filled {
            c.fill_rrect(r, 5.0, alpha(colour, 235));
            let s = c.ellipsize(title, 11.5, true, r.w - 12.0);
            c.text(r.x + 6.0, r.y + r.h - 5.5, &s, 11.5, true, ink_on(colour));
        } else {
            if hover || chosen {
                c.fill_rrect(r, 5.0, t.wash(if chosen { 50 } else { 28 }));
            }
            c.fill_circle(r.x + 7.0, r.y + r.h / 2.0, 3.5, alpha(colour, 255));
            let time = if r.w > 96.0 { format!("{} ", self.time_text(o.start)) } else { String::new() };
            let w = c.text_width(&time, 11.0, false);
            c.text(r.x + 14.0, r.y + r.h - 5.5, &time, 11.0, false, t.text_dim);
            let s = c.ellipsize(title, 11.5, false, (r.w - 18.0 - w).max(0.0));
            c.text(r.x + 14.0 + w, r.y + r.h - 5.5, &s, 11.5, false, t.text);
        }
        if chosen {
            c.stroke_rrect(r.inset(0.5), 5.0, 1.5, t.text);
        }
        self.hits.push((format!("event:{}:{}:{}", o.start.date(), e.calendar, e.id), r));
    }
    fn draw_month(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let side = self.side_width();
        let area = Rect::new(side, TOP_H, self.w - side, (self.h - TOP_H).max(0.0));
        let (from, to) = self.range();
        let weeks = ((to - from).num_days() / 7 + 1) as usize;
        let cw = area.w / 7.0;
        let head = 22.0;
        let rh = ((area.h - head) / weeks as f32).max(1.0);
        for (k, d) in DAYS.iter().enumerate() {
            let w = c.text_width(d, 11.5, true);
            c.text(area.x + k as f32 * cw + (cw - w) / 2.0, area.y + 14.0, d, 11.5, true, t.text_dim);
        }
        let (events, list) = self.showing(from, to);
        for week in 0..weeks {
            let monday = from + Duration::days(7 * week as i64);
            let y = area.y + head + week as f32 * rh;
            c.fill_rrect(Rect::new(area.x, y, area.w, 1.0), 0.0, t.wash(28));
            // cells first, so events lie on top
            for k in 0..7 {
                let day = monday + Duration::days(k);
                let r = Rect::new(area.x + k as f32 * cw, y, cw, rh);
                if k > 0 {
                    c.fill_rrect(Rect::new(r.x, r.y, 1.0, r.h), 0.0, t.wash(22));
                }
                if day == self.selected {
                    c.fill_rrect(r.inset(1.5), 6.0, t.wash(18));
                    c.stroke_rrect(r.inset(1.5), 6.0, 1.2, alpha([t.accent[0], t.accent[1], t.accent[2]], 170));
                }
                self.hits.push((format!("day:{day}"), r));
                let label = if day.day() == 1 { format!("{} {}", &month_name(day)[..3], day.day()) } else { day.day().to_string() };
                let w = c.text_width(&label, 12.0, day == self.today);
                let badge = Rect::new(r.x + 5.0, r.y + 3.0, (w + 12.0).max(21.0), 20.0);
                if day == self.today {
                    c.fill_rrect(badge, 10.0, t.accent);
                }
                let ink = if day == self.today { t.accent_text } else if day.month() == self.selected.month() { t.text } else { t.wash(95) };
                c.text(badge.x + (badge.w - w) / 2.0, badge.y + 14.5, &label, 12.0, day == self.today, ink);
                self.hits.push((format!("number:{day}"), badge));
            }
            // lanes: longer events are placed first and keep their row across the week
            let sunday = monday + Duration::days(6);
            let mut here: Vec<&Occurrence> = list.iter().filter(|o| o.days().0 <= sunday && o.days().1 >= monday).collect();
            here.sort_by_key(|o| {
                let (a, b) = o.days();
                (a.max(monday), !(o.all_day || a != b), -(b - a).num_days(), o.start)
            });
            let lanes = ((rh - 27.0) / (CHIP + 1.0)).floor().max(0.0) as usize;
            let mut used: Vec<[bool; 7]> = vec![];
            let mut hidden = [0usize; 7];
            for o in here {
                let (a, b) = o.days();
                let (i, j) = ((a.max(monday) - monday).num_days() as usize, (b.min(sunday) - monday).num_days() as usize);
                let lane = used.iter().position(|l| !l[i..=j].iter().any(|&x| x)).unwrap_or(used.len());
                if lane == used.len() {
                    used.push([false; 7]);
                }
                used[lane][i..=j].iter_mut().for_each(|x| *x = true);
                // the last line is for "+N more" when there are too many
                let crowded = (i..=j).any(|d| list.iter().filter(|o| { let (a, b) = o.days(); a <= monday + Duration::days(d as i64) && b >= monday + Duration::days(d as i64) }).count() > lanes);
                if lane >= lanes || (crowded && lanes > 0 && lane >= lanes - 1) {
                    (i..=j).for_each(|d| hidden[d] += 1);
                    continue;
                }
                let r = Rect::new(area.x + i as f32 * cw + 4.0, y + 25.0 + lane as f32 * (CHIP + 1.0), (j - i + 1) as f32 * cw - 8.0, CHIP);
                let e = events[o.event].clone();
                self.chip(c, r, &e, o, o.all_day || a != b);
            }
            for (k, n) in hidden.iter().enumerate().filter(|(_, n)| **n > 0) {
                let day = monday + Duration::days(k as i64);
                let line = lanes.saturating_sub(1);
                let r = Rect::new(area.x + k as f32 * cw + 4.0, (y + 25.0 + line as f32 * (CHIP + 1.0)).min(y + rh - CHIP), cw - 8.0, CHIP);
                if self.over(r) {
                    c.fill_rrect(r, 5.0, t.wash(30));
                }
                let s = c.ellipsize(&format!("+{n} more"), 11.0, true, r.w - 10.0);
                c.text(r.x + 7.0, r.y + 13.5, &s, 11.0, true, t.text_dim);
                self.hits.push((format!("number:{day}"), r));
            }
        }
    }
    /// The grid of hours: (area, left edge of the days, day width, first day, days).
    fn grid(&self, all_day_rows: usize) -> (Rect, f32, f32, NaiveDate, usize) {
        let side = self.side_width();
        let (from, to) = self.range();
        let n = (to - from).num_days() as usize + 1;
        let top = TOP_H + 28.0 + all_day_rows as f32 * (CHIP + 2.0) + 4.0;
        let area = Rect::new(side, top, self.w - side, (self.h - top).max(0.0));
        let left = side + GUTTER;
        (area, left, ((self.w - left - 8.0) / n as f32).max(1.0), from, n)
    }
    fn draw_week(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (from, to) = self.range();
        let (events, list) = self.showing(from, to);
        let whole = |o: &Occurrence| o.all_day || o.end - o.start >= Duration::hours(24);
        // all-day lanes
        let mut used: Vec<Vec<bool>> = vec![];
        let n = (to - from).num_days() as usize + 1;
        let mut bars = vec![];
        for o in list.iter().filter(|o| whole(o)) {
            let (a, b) = o.days();
            let (i, j) = ((a.max(from) - from).num_days() as usize, (b.min(to) - from).num_days() as usize);
            let lane = used.iter().position(|l| !l[i..=j].iter().any(|&x| x)).unwrap_or(used.len());
            if lane == used.len() {
                used.push(vec![false; n]);
            }
            used[lane][i..=j].iter_mut().for_each(|x| *x = true);
            bars.push((o.clone(), lane, i, j));
        }
        let rows = used.len().min(((self.h * 0.22) / (CHIP + 2.0)) as usize).max(usize::from(!used.is_empty()));
        let (area, left, dw, from, n) = self.grid(rows);
        for k in 0..n {
            let day = from + Duration::days(k as i64);
            let r = Rect::new(left + k as f32 * dw, TOP_H, dw, 26.0);
            let label = if dw >= 74.0 { format!("{} {}", DAYS[day.weekday().num_days_from_sunday() as usize], day.day()) } else { day.day().to_string() };
            let w = c.text_width(&label, 13.0, true);
            let badge = Rect::new(r.x + (dw - w) / 2.0 - 9.0, r.y + 2.0, w + 18.0, 22.0);
            if day == self.today {
                c.fill_rrect(badge, 11.0, t.accent);
            } else if day == self.selected && n > 1 {
                c.fill_rrect(badge, 11.0, t.wash(44));
            }
            c.text(badge.x + 9.0, badge.y + 15.5, &label, 13.0, true, if day == self.today { t.accent_text } else { t.text });
            self.hits.push((format!("number:{day}"), r));
            let strip = Rect::new(r.x, TOP_H + 28.0, dw, area.y - TOP_H - 30.0);
            self.hits.push((format!("allday:{day}"), strip));
        }
        for (o, lane, i, j) in bars {
            if lane >= rows {
                continue;
            }
            let r = Rect::new(left + i as f32 * dw + 2.0, TOP_H + 29.0 + lane as f32 * (CHIP + 2.0), (j - i + 1) as f32 * dw - 4.0, CHIP);
            let e = events[o.event].clone();
            self.chip(c, r, &e, &o, true);
        }
        c.fill_rrect(Rect::new(area.x, area.y - 1.0, area.w, 1.0), 0.0, t.wash(40));
        self.scroll = self.scroll.clamp(0.0, (24.0 * HOUR - area.h + 10.0).max(0.0));
        let scroll = self.scroll;
        c.push_clip(area);
        let y_of = |m: i64| area.y + m as f32 / 60.0 * HOUR - scroll + 5.0;
        for h in 0..=24 {
            let y = y_of(h * 60);
            if y < area.y - 20.0 || y > area.bottom() + 20.0 {
                continue;
            }
            c.fill_rrect(Rect::new(left, y, area.right() - left - 8.0, 1.0), 0.0, t.wash(24));
            if h < 24 {
                let label = if self.h24 { format!("{h:02}:00") } else { format!("{} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "am" } else { "pm" }) };
                let w = c.text_width(&label, 10.5, false);
                c.text(left - 8.0 - w, y + 4.0, &label, 10.5, false, t.text_dim);
            }
        }
        for k in 0..n {
            let day = from + Duration::days(k as i64);
            let x = left + k as f32 * dw;
            c.fill_rrect(Rect::new(x, area.y, 1.0, area.h), 0.0, t.wash(24));
            self.hits.push((format!("slot:{day}"), Rect::new(x, area.y, dw, area.h)));
        }
        for k in 0..n {
            let day = from + Duration::days(k as i64);
            let x = left + k as f32 * dw;
            let today: Vec<(usize, i64, i64)> = list.iter().enumerate().filter(|(_, o)| !whole(o) && o.days().0 <= day && o.days().1 >= day).map(|(i, o)| (i, minutes(o.start, day).max(0), minutes(o.end, day).min(24 * 60))).collect();
            for (i, col, cols) in columns(today.clone()) {
                let o = list[i].clone();
                let e = events[o.event].clone();
                let (_, a, b) = *today.iter().find(|x| x.0 == i).expect("placed");
                let w = (dw - 6.0) / cols as f32;
                let r = Rect::new(x + 3.0 + col as f32 * w, y_of(a) + 1.0, w - 2.0, ((b - a).max(22) as f32 / 60.0 * HOUR - 2.0).max(16.0));
                if r.bottom() < area.y || r.y > area.bottom() {
                    continue;
                }
                let dragged = matches!(self.drag, Some(Drag::Move { event, moved: true, .. } | Drag::Resize { event, .. }) if event == i);
                self.block(c, r, &e, &o, dragged);
                let hit = Rect::new(r.x, r.y.max(area.y), r.w, (r.bottom().min(area.bottom()) - r.y.max(area.y)).max(0.0));
                self.hits.push((format!("event:{}:{}:{}", o.start.date(), e.calendar, e.id), hit));
            }
            if day == self.today {
                let now = Local::now().naive_local();
                let y = y_of(minutes(now, day));
                c.fill_rrect(Rect::new(x, y - 0.8, dw, 1.8), 0.9, t.danger);
                c.fill_circle(x + 1.0, y, 4.0, t.danger);
            }
        }
        // what is being dragged
        let ghost = match self.drag {
            Some(Drag::New { day, from: a, to: b }) => Some((day, a.min(b) as i64, a.max(b) as i64)),
            Some(Drag::Move { event, day, start, moved: true, .. }) => list.get(event).map(|o| (day, start, start + (o.end - o.start).num_minutes())),
            Some(Drag::Resize { event, day, end }) => list.get(event).map(|o| (day, minutes(o.start, day), end)),
            _ => None,
        };
        if let Some((day, a, b)) = ghost {
            let k = (day - from).num_days();
            if (0..n as i64).contains(&k) {
                let r = Rect::new(left + k as f32 * dw + 3.0, y_of(a), dw - 6.0, ((b - a).max(15) as f32 / 60.0 * HOUR).max(12.0));
                c.fill_rrect(r, 6.0, alpha([t.accent[0], t.accent[1], t.accent[2]], 130));
                c.stroke_rrect(r.inset(0.5), 6.0, 1.5, t.accent);
                let at = |m: i64| self.time_text(day.and_hms_opt(0, 0, 0).expect("midnight") + Duration::minutes(m));
                let label = format!("{} – {}", at(a), at(b));
                let label = c.ellipsize(&label, 11.0, true, r.w - 8.0);
                c.text(r.x + 5.0, r.y + 12.0, &label, 11.0, true, t.text);
            }
        }
        c.pop_clip();
    }
    fn block(&mut self, c: &mut Canvas, r: Rect, e: &Event, o: &Occurrence, faded: bool) {
        let t = self.tokens.clone();
        let colour = self.colour_of(&e.calendar);
        let a = if faded { 70 } else { 232 };
        c.fill_rrect(r, 6.0, alpha(colour, a));
        let ink = if faded { t.text_dim } else { ink_on(colour) };
        c.push_clip(r.inset(1.0));
        let title = if e.title.is_empty() { "No title" } else { &e.title };
        let s = c.ellipsize(title, 12.0, true, (r.w - 10.0).max(0.0));
        c.text(r.x + 6.0, r.y + 13.0, &s, 12.0, true, ink);
        let mut when = format!("{} – {}", self.time_text(o.start), self.time_text(o.end));
        if !e.location.is_empty() {
            when.push_str(&format!(" · {}", e.location));
        }
        if r.h >= 30.0 {
            let s = c.ellipsize(&when, 11.0, false, (r.w - 10.0).max(0.0));
            c.text(r.x + 6.0, r.y + 27.0, &s, 11.0, false, ink);
        }
        c.pop_clip();
        if self.is_chosen(e, o.start.date()) {
            c.stroke_rrect(r.inset(0.5), 6.0, 1.8, t.text);
        }
    }

    // ------------------------------------------------------------------ dialogs
    fn text_box(c: &mut Canvas, t: &Tokens, r: Rect, e: &Editor, placeholder: &str, focused: bool) {
        c.fill_rrect(r, 7.0, if t.dark { [0, 0, 0, 80] } else { [255, 255, 255, 255] });
        c.stroke_rrect(r.inset(0.5), 7.0, 1.0, if focused { t.accent } else { t.wash(55) });
        c.push_clip(r.inset(3.0));
        let lines: Vec<&str> = e.text().split('\n').collect();
        let (line, _) = e.position(e.head());
        let visible = (((r.h - 8.0) / 18.0).floor() as usize).max(1);
        let first = (line + 1).saturating_sub(visible);
        let single = r.h < 40.0;
        for (k, s) in lines.iter().enumerate().skip(first).take(visible) {
            let base = if single { r.y + r.h / 2.0 + 4.5 } else { r.y + 18.0 + (k - first) as f32 * 18.0 };
            let (start, end) = (e.line_start(k), e.line_end(k));
            let caret = e.head().clamp(start, end) - start;
            let before = c.text_width(&s[..caret], 13.0, false);
            let shift = if k == line && focused { (before - (r.w - 20.0)).max(0.0) } else { 0.0 };
            let x = r.x + 9.0 - shift;
            let sel = e.primary();
            if focused && !sel.is_empty() && sel.start() <= end && sel.end() >= start {
                let a = c.text_width(&s[..sel.start().clamp(start, end) - start], 13.0, false);
                let b = c.text_width(&s[..sel.end().clamp(start, end) - start], 13.0, false);
                c.fill_rrect(Rect::new(x + a, base - 13.0, (b - a).max(2.0), 17.0), 2.0, alpha([t.accent[0], t.accent[1], t.accent[2]], 110));
            }
            c.text(x, base, s, 13.0, false, t.text);
            if focused && k == line {
                c.fill_rrect(Rect::new(x + before, base - 13.0, 1.5, 17.0), 0.7, t.text);
            }
        }
        if e.text().is_empty() {
            let y = if single { r.y + r.h / 2.0 + 4.5 } else { r.y + 18.0 };
            c.text(r.x + 9.0, y, placeholder, 13.0, false, t.wash(110));
        }
        c.pop_clip();
    }
    fn card(&mut self, c: &mut Canvas, w: f32, h: f32) -> Rect {
        let t = self.tokens.clone();
        // everything behind is out of reach
        self.hits.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 110]);
        let w = w.min(self.w - 16.0);
        let h = h.min(self.h - 12.0);
        let r = Rect::new(((self.w - w) / 2.0).round(), ((self.h - h) / 2.0).round(), w, h);
        c.soft_shadow(r, 16.0, 30.0, 0.9);
        c.fill_rrect(r, 16.0, [t.opaque_surface[0], t.opaque_surface[1], t.opaque_surface[2], 255]);
        c.stroke_rrect(r.inset(0.5), 16.0, 1.0, t.wash(60));
        r
    }
    fn draw_dialog(&mut self, c: &mut Canvas) {
        let Some(d) = self.dialog.take() else { return };
        match &d {
            Dialog::Event(f) => self.draw_form(c, f),
            Dialog::Delete { repeating, title, .. } => {
                let t = self.tokens.clone();
                let r = self.card(c, 430.0, 150.0);
                let s = c.ellipsize(&format!("Delete \"{title}\"?"), 16.0, true, r.w - 40.0);
                c.text(r.x + 20.0, r.y + 36.0, &s, 16.0, true, t.text);
                let sub = if *repeating { "It repeats. Delete this time only, or every time?" } else { "This cannot be undone." };
                let s = c.ellipsize(sub, 13.0, false, r.w - 40.0);
                c.text(r.x + 20.0, r.y + 66.0, &s, 13.0, false, t.text_dim);
                let y = r.bottom() - 48.0;
                if *repeating {
                    self.button(c, "delete:every", Rect::new(r.right() - 116.0, y, 98.0, 32.0), "Every time", 3);
                    self.button(c, "delete:one", Rect::new(r.right() - 224.0, y, 100.0, 32.0), "This time", 1);
                    self.button(c, "cancel", Rect::new(r.right() - 316.0, y, 84.0, 32.0), "Cancel", 0);
                } else {
                    self.button(c, "delete:one", Rect::new(r.right() - 110.0, y, 92.0, 32.0), "Delete", 3);
                    self.button(c, "cancel", Rect::new(r.right() - 202.0, y, 84.0, 32.0), "Cancel", 0);
                }
            }
            Dialog::Connect { path, error } => {
                let t = self.tokens.clone();
                let have = self.account.client().is_some();
                let r = self.card(c, 560.0, 430.0);
                c.text(r.x + 22.0, r.y + 36.0, "Connect Google Calendar", 18.0, true, t.text);
                let steps = [
                    "Once, in the Google Cloud console (console.cloud.google.com):",
                    "1.  Create a project and enable the \"Google Calendar API\".",
                    "2.  Google Auth platform: set up Branding; Audience \"External\".",
                    "3.  Audience: press \"Publish app\" so sign-in lasts.",
                    "4.  Clients: Create client, type \"Desktop app\", download the JSON.",
                    "Then give that file here and sign in. The full guide: docs/CALENDAR.md",
                ];
                for (k, s) in steps.iter().enumerate() {
                    let s = c.ellipsize(s, 13.0, false, r.w - 44.0);
                    c.text(r.x + 22.0, r.y + 68.0 + k as f32 * 22.0, &s, 13.0, false, if k == 0 || k == 5 { t.text_dim } else { t.text });
                }
                c.text(r.x + 22.0, r.y + 222.0, if have { "Client file (already imported; give a path only to replace it)" } else { "Client file you downloaded" }, 12.0, true, t.text_dim);
                let input = Rect::new(r.x + 22.0, r.y + 232.0, r.w - 44.0, 34.0);
                Self::text_box(c, &t, input, path, "~/Downloads/client_secret_….json", !self.signing_in());
                let mut y = r.y + 292.0;
                if self.signing_in() {
                    c.text(r.x + 22.0, y, "Waiting for you to finish in the browser…", 13.0, true, t.text);
                    c.text(r.x + 22.0, y + 20.0, "Google may warn that the app is unverified: it is your own project.", 12.0, false, t.text_dim);
                    if self.sign_in_url.is_some() {
                        self.button(c, "copy-url", Rect::new(r.x + 22.0, y + 34.0, 190.0, 28.0), "Copy the sign-in address", 0);
                    }
                } else if let Some(e) = error {
                    // long messages wrap
                    let mut line = String::new();
                    for word in e.split(' ') {
                        let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                        if c.text_width(&next, 12.5, false) > r.w - 44.0 && !line.is_empty() {
                            c.text(r.x + 22.0, y, &line, 12.5, false, t.danger);
                            y += 18.0;
                            line = word.to_string();
                        } else {
                            line = next;
                        }
                    }
                    let line = c.ellipsize(&line, 12.5, false, r.w - 44.0);
                    c.text(r.x + 22.0, y, &line, 12.5, false, t.danger);
                }
                let y = r.bottom() - 48.0;
                if !self.signing_in() {
                    self.button(c, "signin", Rect::new(r.right() - 190.0, y, 168.0, 32.0), "Sign in with Google", 1);
                }
                self.button(c, "cancel", Rect::new(r.right() - 282.0, y, 84.0, 32.0), "Cancel", 0);
                self.button(c, "console", Rect::new(r.x + 22.0, y, (r.w - 320.0).clamp(80.0, 130.0), 32.0), "Open console", 0);
            }
            Dialog::Disconnect => {
                let t = self.tokens.clone();
                let r = self.card(c, 440.0, 150.0);
                c.text(r.x + 20.0, r.y + 36.0, "Disconnect Google Calendar?", 16.0, true, t.text);
                let s = c.ellipsize("Google events leave this computer; nothing changes at Google.", 13.0, false, r.w - 40.0);
                c.text(r.x + 20.0, r.y + 66.0, &s, 13.0, false, t.text_dim);
                self.button(c, "disconnect:yes", Rect::new(r.right() - 138.0, r.bottom() - 48.0, 120.0, 32.0), "Disconnect", 3);
                self.button(c, "cancel", Rect::new(r.right() - 230.0, r.bottom() - 48.0, 84.0, 32.0), "Cancel", 0);
            }
            Dialog::Notes(notes) => {
                let t = self.tokens.clone();
                let shown = notes.len().min(6);
                let r = self.card(c, 600.0, 118.0 + shown as f32 * 40.0);
                c.text(r.x + 20.0, r.y + 36.0, "Please note", 16.0, true, t.text);
                let mut y = r.y + 66.0;
                for n in notes.iter().take(shown) {
                    // two lines each
                    let words: Vec<&str> = n.split(' ').collect();
                    let mut k = 0;
                    for line in 0..2 {
                        let mut s = String::new();
                        while k < words.len() && c.text_width(&format!("{s} {}", words[k]), 12.5, false) < r.w - 44.0 {
                            s = format!("{s} {}", words[k]);
                            k += 1;
                        }
                        if line == 1 && k < words.len() {
                            s.push('…');
                        }
                        c.text(r.x + 16.0, y + line as f32 * 17.0, &s, 12.5, false, t.text);
                    }
                    y += 40.0;
                }
                self.button(c, "cancel", Rect::new(r.right() - 102.0, r.bottom() - 46.0, 84.0, 32.0), "OK", 1);
            }
        }
        self.dialog = Some(d);
    }
    fn draw_form(&mut self, c: &mut Canvas, f: &Form) {
        let t = self.tokens.clone();
        let r = self.card(c, 520.0, 468.0);
        let x = r.x + 22.0;
        let w = r.w - 44.0;
        // short windows squeeze the rows together
        let k = ((r.h - 70.0) / 398.0).clamp(0.55, 1.0);
        let at = |y: f32| r.y + 16.0 + y * k;
        let bh = (32.0 * k).max(22.0);
        let focus = |field: Field| f.focus == field && !f.read_only;
        let title = Rect::new(x, at(0.0), w, bh + 4.0);
        Self::text_box(c, &t, title, &f.title, "Add a title", focus(Field::Title));
        self.hits.push(("field:title".into(), title));
        // all day
        let y = at(48.0);
        let check = Rect::new(x, y + 4.0, 17.0, 17.0);
        if f.all_day {
            c.fill_rrect(check, 4.0, t.accent);
            c.line(check.x + 4.0, check.y + 9.0, check.x + 7.5, check.y + 12.5, 1.8, t.accent_text);
            c.line(check.x + 7.5, check.y + 12.5, check.x + 13.0, check.y + 5.0, 1.8, t.accent_text);
        } else {
            c.stroke_rrect(check.inset(0.7), 4.0, 1.4, t.wash(150));
        }
        c.text(x + 26.0, y + 17.0, "All day", 13.0, false, t.text);
        self.hits.push(("allday".into(), Rect::new(x, y, 90.0, 25.0)));
        for (row, (label, date, time, df, tf, name)) in [("Starts", &f.start_date, &f.start_time, Field::StartDate, Field::StartTime, "start"), ("Ends", &f.end_date, &f.end_time, Field::EndDate, Field::EndTime, "end")].into_iter().enumerate() {
            let y = at(82.0 + row as f32 * 40.0);
            c.text(x, y + bh / 2.0 + 4.5, label, 13.0, false, t.text_dim);
            let narrow = w < 380.0;
            let dx = x + if narrow { 48.0 } else { 62.0 };
            let dw = if narrow { 100.0 } else { 140.0 };
            self.arrow(c, &format!("{name}:prev"), Rect::new(dx, y, 22.0, bh), false);
            let d = Rect::new(dx + 24.0, y, dw, bh);
            Self::text_box(c, &t, d, date, "2026-11-27", focus(df));
            self.hits.push((format!("field:{name}date"), d));
            self.arrow(c, &format!("{name}:next"), Rect::new(d.right() + 2.0, y, 22.0, bh), true);
            if !f.all_day {
                let b = Rect::new(d.right() + 30.0, y, (x + w - d.right() - 30.0).clamp(60.0, 110.0), bh);
                Self::text_box(c, &t, b, time, "14:30", focus(tf));
                self.hits.push((format!("field:{name}time"), b));
            }
            // the weekday helps to catch a wrong date
            if let Some(day) = crate::app::parse_date(date.text()) {
                let s = DAYS[day.weekday().num_days_from_sunday() as usize];
                let after = d.right() + if f.all_day { 32.0 } else { 150.0 };
                if after + 30.0 <= x + w {
                    c.text(after, y + bh / 2.0 + 4.5, s, 12.0, false, t.text_dim);
                }
            }
        }
        let (calendar, colour) = {
            let s = self.lock();
            s.calendar(&f.calendar).map_or(("?".to_string(), [128, 128, 128]), |c| (c.name.clone(), c.color))
        };
        let y = at(166.0);
        let half = (w - 8.0) / 2.0;
        self.button(c, "calendar", Rect::new(x, y, half, bh), &format!("    {calendar}"), 0);
        c.fill_circle(x + 15.0, y + bh / 2.0, 5.0, alpha(colour, 255));
        let repeat = if f.series { "Repeats (set at Google)" } else { f.repeat.label() };
        self.button(c, "repeat", Rect::new(x + half + 8.0, y, half, bh), repeat, 0);
        let loc = Rect::new(x, at(206.0), w, bh);
        Self::text_box(c, &t, loc, &f.location, "Location", focus(Field::Location));
        self.hits.push(("field:location".into(), loc));
        let notes = Rect::new(x, at(246.0), w, (r.bottom() - 62.0 - at(246.0)).clamp(24.0, 130.0));
        Self::text_box(c, &t, notes, &f.notes, "Description", focus(Field::Notes));
        self.hits.push(("field:notes".into(), notes));
        let y = r.bottom() - 46.0;
        if let Some(e) = &f.error {
            let s = c.ellipsize(e, 12.5, false, w);
            c.text(x, y - 8.0, &s, 12.5, false, t.danger);
        } else if f.read_only {
            c.text(x, y - 8.0, "This calendar is read only.", 12.5, false, t.text_dim);
        } else if f.series {
            c.text(x, y - 8.0, "Changes apply to this occurrence only.", 12.5, false, t.text_dim);
        } else if f.original.is_some() && f.repeat != Repeat::Never {
            c.text(x, y - 8.0, "Changes apply to every occurrence.", 12.5, false, t.text_dim);
        }
        if f.read_only {
            self.button(c, "cancel", Rect::new(r.right() - 106.0, y, 84.0, 32.0), "Close", 1);
        } else {
            self.button(c, "save", Rect::new(r.right() - 106.0, y, 84.0, 32.0), "Save", 1);
            self.button(c, "cancel", Rect::new(r.right() - 198.0, y, 84.0, 32.0), "Cancel", 0);
        }
        let mut left = x;
        if f.original.is_some() && !f.read_only {
            self.button(c, "delete", Rect::new(left, y, 80.0, 32.0), "Delete", 0);
            left += 88.0;
        }
        if f.link.is_some() && r.w >= 440.0 {
            self.button(c, "open-link", Rect::new(left, y, 116.0, 32.0), "Open in Google", 0);
        }
    }

    // ------------------------------------------------------------------ pointer
    fn hit(&self, x: f32, y: f32) -> Option<(String, Rect)> {
        self.hits.iter().rev().find(|h| h.1.contains(x, y)).cloned()
    }
    /// Minutes after midnight under a height in the hour grid, to the quarter.
    fn minute_at(&self, y: f32, grid_top: f32) -> i64 {
        let m = ((y - grid_top - 5.0 + self.scroll) / HOUR * 60.0).round() as i64;
        ((m + 7) / 15 * 15).clamp(0, 24 * 60)
    }
    fn grid_top(&self) -> f32 {
        self.hits.iter().find(|h| h.0.starts_with("slot:")).map_or(TOP_H + 32.0, |h| h.1.y)
    }
    fn day_under(&self, x: f32) -> Option<NaiveDate> {
        self.hits.iter().filter(|h| h.0.starts_with("slot:")).find(|h| x >= h.1.x && x < h.1.right()).and_then(|h| h.0[5..].parse().ok())
    }
    /// The occurrence (index in the current view's list) and the event behind a hit name.
    fn occurrence(&self, name: &str) -> Option<(usize, Chosen, Occurrence, bool)> {
        let mut parts = name.strip_prefix("event:")?.splitn(2, ':');
        let day: NaiveDate = parts.next()?.parse().ok()?;
        let rest = parts.next()?;
        let (from, to) = self.range();
        let (events, list) = self.showing(from, to);
        // calendar ids may contain colons: match whole names
        let i = list.iter().position(|o| o.start.date() == day && format!("{}:{}", events[o.event].calendar, events[o.event].id) == rest)?;
        let e = &events[list[i].event];
        let movable = e.repeat == Repeat::Never && self.lock().calendar(&e.calendar).is_some_and(|c| c.writable);
        Some((i, Chosen { calendar: e.calendar.clone(), id: e.id.clone(), day }, list[i].clone(), movable))
    }
    pub(crate) fn pressed(&mut self, x: f32, y: f32) {
        (self.mx, self.my) = (x, y);
        let Some((name, r)) = self.hit(x, y) else { return };
        let name = name.as_str();
        let day = |p: &str| name.strip_prefix(p).and_then(|d| d.parse::<NaiveDate>().ok());
        if self.dialog.is_some() {
            return self.dialog_press(name);
        }
        match name {
            "new" => return self.new_on_selected(),
            "today" => return self.select(self.today),
            "prev" => return self.step(-1),
            "next" => return self.step(1),
            "view:month" => return self.view = View::Month,
            "view:week" => return self.view = View::Week,
            "view:day" => return self.view = View::Day,
            "mini:prev" | "mini:next" => {
                let view = std::mem::replace(&mut self.view, View::Month);
                self.step(if name == "mini:next" { 1 } else { -1 });
                self.view = view;
                return;
            }
            "connect" => return self.open_connect(),
            "sync" => return self.sync_now(),
            "disconnect" => return self.dialog = Some(Dialog::Disconnect),
            _ => {}
        }
        if let Some(d) = day("mini:") {
            return self.select(d);
        }
        if let Some(id) = name.strip_prefix("cal:") {
            return self.toggle_calendar(id);
        }
        if let Some(d) = day("number:") {
            self.select(d);
            if self.view != View::Day {
                self.view = View::Day;
            }
            return;
        }
        if let Some(d) = day("day:") {
            let double = self.double_click(name);
            self.select(d);
            if double {
                self.new_on_selected();
            }
            return;
        }
        if let Some(d) = day("allday:") {
            self.select(d);
            let start = d.and_hms_opt(0, 0, 0).expect("midnight");
            return self.new_event(start, start + Duration::days(1), true);
        }
        if let Some((i, chosen, o, movable)) = self.occurrence(name) {
            self.chosen = Some(chosen.clone());
            self.selected = chosen.day;
            if self.view == View::Month || o.all_day || !movable || o.end - o.start >= Duration::hours(24) {
                return self.open_event(chosen);
            }
            let top = self.grid_top();
            let Some(under) = self.day_under(x) else { return };
            // the lower edge resizes (events that end on this day)
            if y > r.bottom() - 7.0 && o.end.date() == under {
                self.drag = Some(Drag::Resize { event: i, day: under, end: minutes(o.end, under) });
            } else {
                let start = minutes(o.start, o.start.date());
                self.drag = Some(Drag::Move { event: i, grab: self.minute_at(y, top) - minutes(o.start, under), day: o.start.date(), start, moved: false, at: (x, y) });
            }
            return;
        }
        if let Some(d) = day("slot:") {
            let m = self.minute_at(y - HOUR / 8.0, self.grid_top()).min(23 * 60 + 45) as u32;
            self.select(d);
            self.drag = Some(Drag::New { day: d, from: m, to: m });
        }
    }
    pub(crate) fn moved(&mut self, x: f32, y: f32) {
        (self.mx, self.my) = (x, y);
        let Some(drag) = self.drag else { return };
        let top = self.grid_top();
        // dragging near the edge scrolls
        if y < top + 16.0 {
            self.scroll -= 14.0;
        } else if y > self.h - 16.0 {
            self.scroll += 14.0;
        }
        let m = self.minute_at(y, top);
        let under = self.day_under(x);
        self.drag = Some(match drag {
            Drag::New { day, from, .. } => Drag::New { day, from, to: m as u32 },
            Drag::Move { event, grab, day, start, moved, at } => {
                let moved = moved || (x - at.0).hypot(y - at.1) > 5.0;
                if moved {
                    Drag::Move { event, grab, day: under.unwrap_or(day), start: ((m - grab) / 15 * 15).clamp(0, 24 * 60 - 15), moved, at }
                } else {
                    Drag::Move { event, grab, day, start, moved, at }
                }
            }
            Drag::Resize { event, day, .. } => {
                let (from, to) = self.range();
                let (_, list) = self.showing(from, to);
                let first = list.get(event).map_or(0, |o| minutes(o.start, day));
                Drag::Resize { event, day, end: m.max(first + 15) }
            }
        });
    }
    pub(crate) fn released(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        let midnight = |d: NaiveDate| d.and_hms_opt(0, 0, 0).expect("midnight");
        let (from, to) = self.range();
        let (events, list) = self.showing(from, to);
        match drag {
            Drag::New { day, from, to } => {
                let (a, b) = (from.min(to), from.max(to));
                let b = if b - a < 15 { a + 60 } else { b };
                self.new_event(midnight(day) + Duration::minutes(a.into()), midnight(day) + Duration::minutes(b.into()), false);
            }
            Drag::Move { event, day, start, moved, .. } => {
                let Some(o) = list.get(event) else { return };
                let e = events[o.event].clone();
                if !moved {
                    return self.open_event(Chosen { calendar: e.calendar, id: e.id, day: o.start.date() });
                }
                let s = midnight(day) + Duration::minutes(start);
                self.retime(e, s, s + (o.end - o.start));
            }
            Drag::Resize { event, day, end } => {
                let Some(o) = list.get(event) else { return };
                let e = events[o.event].clone();
                self.retime(e, o.start, midnight(day) + Duration::minutes(end));
            }
        }
    }
    /// A drag changed when an event is.
    fn retime(&mut self, mut e: Event, start: NaiveDateTime, end: NaiveDateTime) {
        let new = (When::At(from_local(start)), When::At(from_local(end)));
        if (e.start, e.end) == new {
            return;
        }
        (e.start, e.end) = new;
        self.chosen = Some(Chosen { calendar: e.calendar.clone(), id: e.id.clone(), day: start.date() });
        self.lock().put(e);
        self.after_change();
    }
    fn dialog_press(&mut self, name: &str) {
        if let Some(Dialog::Delete { what, .. }) = &self.dialog {
            let what = what.clone();
            match name {
                "delete:one" => self.delete(&what, false),
                "delete:every" => self.delete(&what, true),
                "cancel" => self.dialog = None,
                _ => {}
            }
            return;
        }
        match name {
            "cancel" => {
                self.cancel_sign_in();
                self.dialog = None;
            }
            "save" => self.save_form(),
            "delete" => {
                if let Some(Dialog::Event(f)) = &self.dialog {
                    if let Some(o) = f.original.clone() {
                        self.ask_delete(o);
                    }
                }
            }
            "open-link" => {
                if let Some(Dialog::Event(f)) = &self.dialog {
                    if let Some(link) = f.link.clone().filter(|l| l.starts_with("https://")) {
                        self.requests.push(Request::Spawn(vec!["xdg-open".into(), link]));
                    }
                }
            }
            "allday" => {
                if let Some(Dialog::Event(f)) = &self.dialog {
                    let on = !f.all_day;
                    self.set_all_day(on);
                }
            }
            "calendar" => self.cycle_calendar(),
            "repeat" => self.cycle_repeat(),
            "start:prev" => self.nudge(Field::StartDate, -1),
            "start:next" => self.nudge(Field::StartDate, 1),
            "end:prev" => self.nudge(Field::EndDate, -1),
            "end:next" => self.nudge(Field::EndDate, 1),
            "signin" => self.start_sign_in(),
            "copy-url" => {
                if let Some(u) = self.sign_in_url.clone() {
                    self.requests.push(Request::Copy(u));
                }
            }
            "console" => self.requests.push(Request::Spawn(vec!["xdg-open".into(), "https://console.cloud.google.com/flows/enableapi?apiid=calendar-json.googleapis.com".into()])),
            "disconnect:yes" => {
                self.dialog = None;
                self.disconnect();
            }
            _ => {
                if let (Some(field), Some(Dialog::Event(f))) = (name.strip_prefix("field:"), &mut self.dialog) {
                    let which = match field {
                        "title" => Field::Title,
                        "startdate" => Field::StartDate,
                        "starttime" => Field::StartTime,
                        "enddate" => Field::EndDate,
                        "endtime" => Field::EndTime,
                        "location" => Field::Location,
                        _ => Field::Notes,
                    };
                    f.focus = which;
                    if which != Field::Notes {
                        f.field(which).select_all();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::columns;
    #[test]
    fn overlapping_events_share_the_width() {
        let mut r = columns(vec![(0, 60, 120), (1, 90, 150), (2, 120, 180), (3, 300, 360)]);
        r.sort();
        assert_eq!(r, [(0, 0, 2), (1, 1, 2), (2, 0, 2), (3, 0, 1)]);
        assert_eq!(columns(vec![]).len(), 0);
        assert_eq!(columns(vec![(0, 0, 0), (1, 5, 10)]), [(0, 0, 2), (1, 1, 2)], "tiny events still get their own room");
    }
}
