//! Desktop widgets: small glass cards on the desktop (clock, calendar, system, notifications), placed on a grid.
//!
//! **For app authors:** implement [`Widget`] and register a factory with [`Registry::register`]; the shell takes care of
//! the glass card, placement, dragging, sizes, the gallery and saving the layout. A widget draws only inside the
//! rectangle it is given and reports clicks by returning a [`WidgetAction`]. See docs/WIDGETS.md.
use super::*;
use chrono::{DateTime, Datelike, Local, Timelike};

/// What a widget can ask the shell to do when it is clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetAction {
    OpenCalendar,
    OpenPage(usize),
    OpenApp(AppKind),
    Launch(Vec<String>),
}

/// Read-only view of the world handed to a widget each frame.
pub struct WidgetCtx<'a> {
    pub t: &'a Tokens,
    pub now: DateTime<Local>,
    pub h24: bool,
    pub sys: &'a SysState,
    pub history: &'a [HistItem],
    pub stats: &'a Stats,
    /// Pointer in layout units; far off-screen when the widget is not under the pointer.
    pub mouse: (f32, f32),
    pub clicked: bool,
}
impl WidgetCtx<'_> {
    pub fn hover(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }
    pub fn clicked_in(&self, r: Rect) -> bool {
        self.clicked && self.hover(r)
    }
}

/// CPU and memory load, sampled about once a second while a widget needs them.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub cpu: f32,
    pub mem: f32,
    last: Option<(u64, u64)>,
}
impl Stats {
    pub fn sample(&mut self) {
        if let Ok(s) = std::fs::read_to_string("/proc/stat") {
            if let Some(l) = s.lines().next() {
                let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
                if v.len() >= 5 {
                    let total: u64 = v.iter().sum();
                    let idle = v[3] + v[4];
                    if let Some((pt, pi)) = self.last {
                        let (dt, di) = (total.saturating_sub(pt), idle.saturating_sub(pi));
                        if dt > 0 {
                            self.cpu = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                        }
                    }
                    self.last = Some((total, idle));
                }
            }
        }
        if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
            let get = |k: &str| s.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|x| x.parse::<f32>().ok());
            if let (Some(t), Some(a)) = (get("MemTotal:"), get("MemAvailable:")) {
                if t > 0.0 {
                    self.mem = (1.0 - a / t).clamp(0.0, 1.0);
                }
            }
        }
    }
}

pub trait Widget {
    /// Stable id used in the saved layout ("clock").
    fn kind(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn about(&self) -> &'static str;
    /// Allowed sizes in grid cells (w, h); the first is the default.
    fn sizes(&self) -> &'static [(u8, u8)];
    /// Draw into `r` (the card's content area, already padded) for size index `size`.
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction>;
    /// Needs CPU/memory statistics.
    fn wants_stats(&self) -> bool {
        false
    }
}

type Factory = fn() -> Box<dyn Widget>;
/// The widgets that can be added. Apps add theirs with `register`.
pub struct Registry(Vec<(&'static str, Factory)>);
impl Registry {
    pub fn builtin() -> Registry {
        let mut r = Registry(vec![]);
        r.register("clock", || Box::new(ClockWidget));
        r.register("calendar", || Box::new(CalendarWidget { offset: 0 }));
        r.register("system", || Box::new(SystemWidget));
        r.register("notifications", || Box::new(NotificationsWidget));
        r
    }
    pub fn register(&mut self, kind: &'static str, f: Factory) {
        self.0.retain(|(k, _)| *k != kind);
        self.0.push((kind, f));
    }
    pub fn create(&self, kind: &str) -> Option<Box<dyn Widget>> {
        self.0.iter().find(|(k, _)| *k == kind).map(|(_, f)| f())
    }
    pub fn kinds(&self) -> Vec<&'static str> {
        self.0.iter().map(|(k, _)| *k).collect()
    }
}

/// Grid geometry (layout units): cells measured from the top-right corner of the work area.
pub const CELL: f32 = 88.0;
pub const GAP: f32 = 12.0;
const STEP: f32 = CELL + GAP;
const MARGIN: f32 = 14.0;

pub struct Placed {
    pub kind: String,
    /// Cells from the right edge / top edge of the work area.
    pub col: i32,
    pub row: i32,
    pub size: usize,
    pub w: Box<dyn Widget>,
}
pub struct WidgetLayer {
    pub items: Vec<Placed>,
    pub registry: Registry,
    pub edit: bool,
    /// Save changes to the config directory (real sessions); tests keep everything in memory.
    pub persist: bool,
    pub stats: Stats,
    stats_ms: f32,
    sampled: Option<std::time::Instant>,
    /// (index, grab offset x, grab offset y) while dragging in edit mode.
    drag: Option<(usize, f32, f32)>,
}

impl WidgetLayer {
    pub fn path() -> std::path::PathBuf {
        glass_ui::settings::config_dir().join("widgets.txt")
    }
    pub fn new() -> WidgetLayer {
        WidgetLayer { items: vec![], registry: Registry::builtin(), edit: false, persist: false, stats: Stats::default(), stats_ms: 1000.0, sampled: None, drag: None }
    }
    /// Saved layout, or the default (a clock) the first time.
    pub fn load() -> WidgetLayer {
        let mut l = WidgetLayer::new();
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => l.parse(&text),
            Err(_) => {
                l.add("clock");
            }
        }
        l
    }
    fn parse(&mut self, text: &str) {
        for line in text.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() != 4 {
                continue;
            }
            let (Ok(col), Ok(row), Ok(size)) = (p[1].parse::<i32>(), p[2].parse::<i32>(), p[3].parse::<usize>()) else { continue };
            if let Some(w) = self.registry.create(p[0]) {
                let size = size.min(w.sizes().len() - 1);
                self.items.push(Placed { kind: p[0].into(), col: col.max(0), row: row.max(0), size, w });
            }
        }
    }
    pub fn save(&self) {
        let text: String = self.items.iter().map(|i| format!("{} {} {} {}\n", i.kind, i.col, i.row, i.size)).collect();
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, text);
    }
    fn dims(p: &Placed) -> (i32, i32) {
        let (w, h) = p.w.sizes()[p.size.min(p.w.sizes().len() - 1)];
        (w as i32, h as i32)
    }
    fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }
    fn cells(p: &Placed) -> (i32, i32, i32, i32) {
        let (w, h) = Self::dims(p);
        (p.col, p.row, w, h)
    }
    /// Is this cell box inside the grid (`cols` x `rows`) and free of every widget except `skip`?
    fn free(&self, b: (i32, i32, i32, i32), skip: Option<usize>, cols: i32, rows: i32) -> bool {
        b.0 >= 0 && b.1 >= 0 && b.0 + b.2 <= cols && b.1 + b.3 <= rows && !self.items.iter().enumerate().any(|(i, p)| Some(i) != skip && Self::overlaps(b, Self::cells(p)))
    }
    /// First free spot for a box of `w` x `h` cells (top-right first, going down, then left).
    pub fn find_spot(&self, w: i32, h: i32, cols: i32, rows: i32) -> Option<(i32, i32)> {
        for col in 0..cols {
            for row in 0..rows {
                if self.free((col, row, w, h), None, cols, rows) {
                    return Some((col, row));
                }
            }
        }
        None
    }
    pub fn add(&mut self, kind: &str) -> bool {
        let Some(w) = self.registry.create(kind) else { return false };
        let (sw, sh) = w.sizes()[0];
        let Some((col, row)) = self.find_spot(sw as i32, sh as i32, 12, 8) else { return false };
        self.items.push(Placed { kind: kind.into(), col, row, size: 0, w });
        true
    }
}

impl Desktop {
    /// Grid size (cells across, down) available in the work area.
    fn widget_grid(&self) -> (i32, i32) {
        let wb = self.work_bounds();
        ((((wb.w - 2.0 * MARGIN + GAP) / STEP).floor() as i32).max(1), (((wb.h - 2.0 * MARGIN + GAP) / STEP).floor() as i32).max(1))
    }
    fn widget_rect_cells(&self, b: (i32, i32, i32, i32)) -> Rect {
        let wb = self.work_bounds();
        Rect::new(wb.right() - MARGIN - (b.0 + b.2) as f32 * STEP + GAP, wb.y + MARGIN + b.1 as f32 * STEP, b.2 as f32 * STEP - GAP, b.3 as f32 * STEP - GAP)
    }
    pub fn widget_rect(&self, i: usize) -> Rect {
        self.widget_rect_cells(WidgetLayer::cells(&self.widgets.items[i]))
    }
    /// Index of the widget under a point (only visible, fitting widgets count).
    pub fn widget_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.settings.widgets_show && !self.widgets.edit {
            return None;
        }
        let (cols, rows) = self.widget_grid();
        (0..self.widgets.items.len()).find(|&i| {
            let b = WidgetLayer::cells(&self.widgets.items[i]);
            b.0 + b.2 <= cols && b.1 + b.3 <= rows && self.widget_rect(i).contains(x, y)
        })
    }
    /// Use the saved layout (a clock the first time) and keep saving changes. Called by real sessions.
    pub fn load_widgets(&mut self) {
        self.widgets = WidgetLayer::load();
        self.widgets.persist = true;
    }
    pub fn widgets_save(&self) {
        if self.widgets.persist {
            self.widgets.save();
        }
    }
    pub fn add_widget(&mut self, kind: &str) -> bool {
        let (cols, rows) = self.widget_grid();
        let Some(w) = self.widgets.registry.create(kind) else { return false };
        let (sw, sh) = w.sizes()[0];
        let Some((col, row)) = self.widgets.find_spot(sw as i32, sh as i32, cols, rows) else {
            self.notify("No room for another widget", "Remove one or make another smaller.");
            return false;
        };
        self.widgets.items.push(Placed { kind: kind.into(), col, row, size: 0, w });
        self.widgets_save();
        true
    }
    pub fn remove_widget(&mut self, i: usize) {
        if i < self.widgets.items.len() {
            self.widgets.items.remove(i);
            self.widgets_save();
        }
    }
    pub fn set_widget_size(&mut self, i: usize, size: usize) {
        let (cols, rows) = self.widget_grid();
        let Some(p) = self.widgets.items.get(i) else { return };
        let size = size.min(p.w.sizes().len() - 1);
        let (w, h) = p.w.sizes()[size];
        let row = p.row;
        // a bigger widget grows leftwards from its right edge; if that is taken, try further left
        let col = (p.col..cols).find(|&col| self.widgets.free((col, row, w as i32, h as i32), Some(i), cols, rows));
        let ok = col.is_some();
        let col = col.unwrap_or(p.col);
        if ok {
            let p = &mut self.widgets.items[i];
            p.size = size;
            p.col = col;
            self.widgets_save();
        } else {
            self.notify("No room", "That size does not fit here.");
        }
    }
    pub fn toggle_widget_edit(&mut self) {
        self.widgets.edit = !self.widgets.edit;
        self.widgets.drag = None;
        if self.widgets.edit {
            self.launcher_open = false;
            self.qs_open = false;
            self.calendar_open = false;
        } else {
            self.widgets_save();
        }
    }

    /// The normal pass: widgets sit on the wallpaper, under every window.
    pub(super) fn draw_widgets(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        if !self.settings.widgets_show || self.widgets.edit || self.widgets.items.is_empty() {
            return false;
        }
        let blocked = self.launcher_open || self.qs_open || self.calendar_open || self.ctx.is_some() || self.drag.is_some() || self.bar_contains(self.ui.mx, self.ui.my) || self.topmost_at(self.ui.mx, self.ui.my).is_some();
        self.widgets_draw_all(c, dt_ms, !blocked, false)
    }
    fn widgets_draw_all(&mut self, c: &mut Canvas, dt_ms: f32, live: bool, editing: bool) -> bool {
        let (cols, rows) = self.widget_grid();
        // statistics once a second, only when a visible widget wants them
        self.widgets.stats_ms += dt_ms;
        let wants = self.widgets.items.iter().any(|p| p.w.wants_stats());
        if wants && (self.widgets.stats_ms >= 1000.0 || self.widgets.sampled.is_none_or(|t| t.elapsed().as_millis() >= 1000)) {
            self.widgets.stats_ms = 0.0;
            self.widgets.sampled = Some(std::time::Instant::now());
            self.widgets.stats.sample();
        }
        let t = self.tokens.clone();
        let mut action = None;
        let dragging = self.widgets.drag;
        let mut items = std::mem::take(&mut self.widgets.items);
        for (i, p) in items.iter_mut().enumerate() {
            let b = WidgetLayer::cells(p);
            if b.0 + b.2 > cols || b.1 + b.3 > rows {
                continue; // does not fit this screen: hidden, not lost
            }
            let mut r = self.widget_rect_cells(b);
            if let Some((di, ox, oy)) = dragging {
                if di == i {
                    r = Rect::new(self.ui.mx - ox, self.ui.my - oy, r.w, r.h);
                }
            }
            // its own layer: the GPU renderer shows only what is drawn into layers
            c.begin_layer(r.inset(-34.0), 1.0);
            c.soft_shadow(r, 18.0, 18.0, 0.5);
            c.glass(r, t.rad(18.0), &t);
            let content = r.inset(14.0);
            let cx = WidgetCtx {
                t: &self.tokens,
                now: Local::now(),
                h24: self.settings.clock_24h,
                sys: &self.sys,
                history: &self.history,
                stats: &self.widgets.stats,
                mouse: if live && !editing { (self.ui.mx, self.ui.my) } else { (-1000.0, -1000.0) },
                clicked: live && !editing && self.ui.clicked,
            };
            let size = p.size;
            if let Some(a) = p.w.draw(c, content, size, &cx) {
                action = Some(a);
            }
            if editing {
                c.stroke_rrect(r.inset(0.5), t.rad(18.0), 2.0, t.accent);
            }
            c.end_layer();
        }
        self.widgets.items = items;
        if let Some(a) = action {
            self.widget_action(a);
        }
        // widgets change with time once a second (see `poll_services`); only dragging one needs continuous frames
        editing && self.widgets.drag.is_some()
    }
    fn widget_action(&mut self, a: WidgetAction) {
        match a {
            WidgetAction::OpenCalendar => self.toggle_calendar(),
            WidgetAction::OpenPage(p) => self.open_settings_page(p),
            WidgetAction::OpenApp(k) => self.open_app(k),
            WidgetAction::Launch(argv) => self.events.push(ShellEvent::Launch { argv }),
        }
    }

    /// Edit mode: widgets over a dimmed desktop with remove / resize handles, drag to move, and the gallery.
    pub(super) fn draw_widget_editor(&mut self, c: &mut Canvas, dt_ms: f32) -> bool {
        if !self.widgets.edit {
            return false;
        }
        let t = self.tokens.clone();
        let wb = self.work_bounds();
        let screen = Rect::new(0.0, 0.0, self.w, self.h);
        c.begin_layer(screen, 1.0);
        c.fill_rrect(wb, 0.0, [0, 0, 0, 90]);
        let (cols, rows) = self.widget_grid();
        // grid guides
        for col in 0..cols {
            for row in 0..rows {
                let r = self.widget_rect_cells((col, row, 1, 1));
                c.stroke_rrect(r.inset(0.5), 10.0, 1.0, [255, 255, 255, 22]);
            }
        }
        // snap target while dragging
        if let Some((di, ox, oy)) = self.widgets.drag {
            if let Some(p) = self.widgets.items.get(di) {
                let (w, h) = WidgetLayer::dims(p);
                let col = (((wb.right() - MARGIN + GAP) - (self.ui.mx - ox)) / STEP - w as f32).round() as i32;
                let row = (((self.ui.my - oy) - wb.y - MARGIN) / STEP).round() as i32;
                let b = (col, row, w, h);
                let ok = self.widgets.free(b, Some(di), cols, rows);
                let r = self.widget_rect_cells(b);
                c.fill_rrect(r, 18.0, if ok { [255, 255, 255, 40] } else { [255, 80, 80, 50] });
            }
        }
        c.end_layer();
        self.widgets_draw_all(c, dt_ms, false, true);
        c.begin_layer(screen, 1.0);
        // handles and dragging
        let (mx, my) = (self.ui.mx, self.ui.my);
        let n = self.widgets.items.len();
        let mut remove = None;
        let mut resize = None;
        let mut start_drag = None;
        for i in 0..n {
            let b = WidgetLayer::cells(&self.widgets.items[i]);
            if b.0 + b.2 > cols || b.1 + b.3 > rows {
                continue;
            }
            let mut r = self.widget_rect(i);
            if let Some((di, ox, oy)) = self.widgets.drag {
                if di == i {
                    r = Rect::new(mx - ox, my - oy, r.w, r.h);
                }
            }
            let x_btn = Rect::new(r.right() - 30.0, r.y + 6.0, 24.0, 24.0);
            let multi = self.widgets.items[i].w.sizes().len() > 1;
            let s_btn = Rect::new(r.right() - 58.0, r.y + 6.0, 24.0, 24.0);
            for (b, id, glyph) in [(x_btn, 9300 + i as u32, 'x'), (s_btn, 9400 + i as u32, 's')] {
                if glyph == 's' && !multi {
                    continue;
                }
                let hov = b.contains(mx, my);
                c.fill_circle(b.x + 12.0, b.y + 12.0, 12.0, if hov { t.accent } else { [20, 22, 30, 200] });
                let col = [255, 255, 255, 255];
                if glyph == 'x' {
                    c.line(b.x + 8.0, b.y + 8.0, b.x + 16.0, b.y + 16.0, 1.8, col);
                    c.line(b.x + 16.0, b.y + 8.0, b.x + 8.0, b.y + 16.0, 1.8, col);
                } else {
                    c.line(b.x + 8.0, b.y + 16.0, b.x + 16.0, b.y + 8.0, 1.8, col);
                    c.polyline(&[(b.x + 11.0, b.y + 8.0), (b.x + 16.0, b.y + 8.0), (b.x + 16.0, b.y + 13.0)], 1.8, col);
                }
                let _ = id;
                if hov && self.ui.clicked {
                    if glyph == 'x' {
                        remove = Some(i);
                    } else {
                        let k = self.widgets.items[i].w.sizes().len();
                        resize = Some((i, (self.widgets.items[i].size + 1) % k));
                    }
                    self.ui.clicked = false;
                }
            }
            if self.ui.clicked && self.widgets.drag.is_none() && r.contains(mx, my) && start_drag.is_none() {
                start_drag = Some((i, mx - r.x, my - r.y));
            }
        }
        if let Some((i, s)) = resize {
            self.set_widget_size(i, s);
        }
        if let Some(i) = remove {
            self.remove_widget(i);
        }
        if let Some(d) = start_drag {
            self.widgets.drag = Some(d);
        }
        if let Some((di, ox, oy)) = self.widgets.drag {
            if !self.ui.down {
                if let Some(p) = self.widgets.items.get(di) {
                    let (w, h) = WidgetLayer::dims(p);
                    let col = (((wb.right() - MARGIN + GAP) - (mx - ox)) / STEP - w as f32).round() as i32;
                    let row = (((my - oy) - wb.y - MARGIN) / STEP).round() as i32;
                    if self.widgets.free((col, row, w, h), Some(di), cols, rows) {
                        let p = &mut self.widgets.items[di];
                        p.col = col;
                        p.row = row;
                        self.widgets_save();
                    }
                }
                self.widgets.drag = None;
            }
        }
        self.draw_widget_gallery(c);
        c.end_layer();
        true
    }

    fn draw_widget_gallery(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let wb = self.work_bounds();
        let kinds = self.widgets.registry.kinds();
        let row_h = 64.0;
        let h = (56.0 + kinds.len() as f32 * row_h + 64.0).min(wb.h - 28.0);
        let r = Rect::new(wb.x + 14.0, wb.y + (wb.h - h) / 2.0, 320.0, h);
        c.soft_shadow(r, 22.0, 22.0, 0.7);
        c.glass(r, t.rad(22.0), &t);
        c.text(r.x + 20.0, r.y + 36.0, "Widgets", 18.0, true, t.text);
        let mut y = r.y + 52.0;
        for (k, kind) in kinds.iter().enumerate() {
            let Some(w) = self.widgets.registry.create(kind) else { continue };
            let row = Rect::new(r.x + 12.0, y, r.w - 24.0, row_h - 6.0);
            c.fill_rrect(row, 12.0, t.wash(14));
            c.text(row.x + 14.0, row.y + 24.0, w.title(), 14.0, true, t.text);
            let about = c.ellipsize(w.about(), 12.0, false, row.w - 100.0);
            c.text(row.x + 14.0, row.y + 43.0, &about, 12.0, false, t.text_dim);
            let add = Rect::new(row.right() - 70.0, row.y + (row.h - 30.0) / 2.0, 58.0, 30.0);
            if self.ui.button(c, &t, 9500 + k as u32, add, "Add", false) {
                self.add_widget(kind);
            }
            y += row_h;
        }
        let done = Rect::new(r.x + 20.0, r.bottom() - 52.0, r.w - 40.0, 36.0);
        if self.ui.button(c, &t, 9599, done, "Done", true) {
            self.toggle_widget_edit();
        }
    }
}

// ---------------------------------------------------------------------- built-in widgets
fn pad2(n: u32) -> String {
    format!("{n:02}")
}
pub(super) fn time_text(now: DateTime<Local>, h24: bool) -> String {
    if h24 {
        format!("{}:{}", pad2(now.hour()), pad2(now.minute()))
    } else {
        let h = now.hour() % 12;
        format!("{}:{}", if h == 0 { 12 } else { h }, pad2(now.minute()))
    }
}
fn date_text(now: DateTime<Local>) -> String {
    let wd = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][now.weekday().num_days_from_monday() as usize];
    let mo = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][now.month0() as usize];
    format!("{wd}, {mo} {}", now.day())
}

pub struct ClockWidget;
impl Widget for ClockWidget {
    fn kind(&self) -> &'static str {
        "clock"
    }
    fn title(&self) -> &'static str {
        "Clock"
    }
    fn about(&self) -> &'static str {
        "Time and date, with an analog face"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(2, 2), (3, 2)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let mut text_x = r.x;
        if size == 1 {
            // analog face on the left
            let d = r.h.min(r.w * 0.45);
            let (fx, fy) = (r.x + d / 2.0, r.y + r.h / 2.0);
            c.fill_circle(fx, fy, d / 2.0, t.wash(14));
            for k in 0..12 {
                let a = k as f32 * std::f32::consts::TAU / 12.0;
                let (s, co) = a.sin_cos();
                let (r0, r1) = (d / 2.0 - if k % 3 == 0 { 9.0 } else { 5.0 }, d / 2.0 - 2.0);
                c.line(fx + s * r0, fy - co * r0, fx + s * r1, fy - co * r1, if k % 3 == 0 { 2.0 } else { 1.0 }, t.text_dim);
            }
            let (h, m, s) = (cx.now.hour() % 12, cx.now.minute(), cx.now.second());
            let am = (m as f32 + s as f32 / 60.0) / 60.0 * std::f32::consts::TAU;
            let ah = (h as f32 + m as f32 / 60.0) / 12.0 * std::f32::consts::TAU;
            c.line(fx, fy, fx + ah.sin() * d * 0.26, fy - ah.cos() * d * 0.26, 3.5, t.text);
            c.line(fx, fy, fx + am.sin() * d * 0.38, fy - am.cos() * d * 0.38, 2.5, t.text);
            c.fill_circle(fx, fy, 3.5, t.accent);
            text_x = r.x + d + 16.0;
        }
        let time = time_text(cx.now, cx.h24);
        let fs = if size == 1 { 34.0 } else { 38.0 };
        let (ty, avail) = (r.y + r.h / 2.0, r.right() - text_x);
        c.text(text_x, ty + 4.0, &time, fs, true, t.text);
        let full = date_text(cx.now);
        let date = if c.text_width(&full, 13.0, false) <= avail { full } else { cx.now.format("%a, %b %-d").to_string() };
        let date = c.ellipsize(&date, 13.0, false, avail);
        c.text(text_x, ty + 26.0, &date, 13.0, false, t.text_dim);
        if !cx.h24 {
            let tw = c.text_width(&time, fs, true);
            if tw + 34.0 < avail {
                c.text(text_x + tw + 6.0, ty + 4.0, if cx.now.hour() < 12 { "AM" } else { "PM" }, 13.0, true, t.text_dim);
            }
        }
        cx.clicked_in(r).then_some(WidgetAction::OpenCalendar)
    }
}

pub struct CalendarWidget {
    offset: i32,
}
impl Widget for CalendarWidget {
    fn kind(&self) -> &'static str {
        "calendar"
    }
    fn title(&self) -> &'static str {
        "Calendar"
    }
    fn about(&self) -> &'static str {
        "A month at a glance"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(3, 3), (4, 3)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let today = cx.now.date_naive();
        let (y, m) = extras::month_at(today, self.offset);
        let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        c.text(r.x, r.y + 14.0, &format!("{} {}", names[m as usize - 1], y), 15.0, true, t.text);
        let (prev, next) = (Rect::new(r.right() - 52.0, r.y - 4.0, 26.0, 26.0), Rect::new(r.right() - 26.0, r.y - 4.0, 26.0, 26.0));
        for (b, dir) in [(prev, -1), (next, 1)] {
            if cx.hover(b) {
                c.fill_rrect(b, 8.0, t.wash(28));
            }
            let (px, py) = (b.x + 13.0, b.y + 13.0);
            if dir < 0 {
                c.polyline(&[(px + 2.5, py - 5.0), (px - 2.5, py), (px + 2.5, py + 5.0)], 1.8, t.text);
            } else {
                c.polyline(&[(px - 2.5, py - 5.0), (px + 2.5, py), (px - 2.5, py + 5.0)], 1.8, t.text);
            }
            if cx.clicked_in(b) {
                self.offset += dir;
            }
        }
        let cw = r.w / 7.0;
        let top = r.y + 32.0;
        for (k, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
            let w = c.text_width(d, 11.0, true);
            c.text(r.x + k as f32 * cw + (cw - w) / 2.0, top + 8.0, d, 11.0, true, t.text_dim);
        }
        let grid = extras::month_grid(y, m);
        let rows = grid.len().div_ceil(7) as f32;
        let rh = ((r.bottom() - top - 14.0) / rows).min(28.0);
        for (k, day) in grid.iter().enumerate() {
            let Some(day) = day else { continue };
            let (col, row) = (k % 7, k / 7);
            let (px, py) = (r.x + col as f32 * cw + cw / 2.0, top + 14.0 + row as f32 * rh + rh / 2.0);
            let is_today = (y, m, *day) == (today.year(), today.month(), today.day());
            if is_today {
                c.fill_circle(px, py, (rh / 2.0).min(13.0), t.accent);
            }
            let s = day.to_string();
            let w = c.text_width(&s, 12.0, is_today);
            c.text(px - w / 2.0, py + 4.0, &s, 12.0, is_today, if is_today { [255, 255, 255, 255] } else if col == 0 || col == 6 { t.text_dim } else { t.text });
        }
        None
    }
}

pub struct SystemWidget;
impl Widget for SystemWidget {
    fn kind(&self) -> &'static str {
        "system"
    }
    fn title(&self) -> &'static str {
        "System"
    }
    fn about(&self) -> &'static str {
        "Processor, memory, battery and sound"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(2, 2), (3, 2)]
    }
    fn wants_stats(&self) -> bool {
        true
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        let mut act = None;
        let mut rows: Vec<(&str, f32, String, usize)> = vec![("CPU", cx.stats.cpu, format!("{:.0}%", cx.stats.cpu * 100.0), P_GENERAL), ("Memory", cx.stats.mem, format!("{:.0}%", cx.stats.mem * 100.0), P_GENERAL)];
        if let Some((p, ch)) = cx.sys.battery {
            rows.push(("Battery", p as f32 / 100.0, format!("{p}%{}", if ch { " ⚡" } else { "" }), P_POWER));
        }
        if let Some((v, muted)) = cx.sys.volume {
            rows.push(("Volume", if muted { 0.0 } else { v as f32 / 100.0 }, if muted { "Muted".into() } else { format!("{v}%") }, P_SOUND));
        }
        let rh = (r.h / rows.len() as f32).min(34.0);
        for (k, (name, frac, val, page)) in rows.iter().enumerate() {
            let y = r.y + k as f32 * rh;
            let row = Rect::new(r.x, y, r.w, rh);
            if cx.hover(row) {
                c.fill_rrect(row.inset(-4.0), 8.0, t.wash(14));
            }
            c.text(r.x, y + 13.0, name, 12.0, false, t.text);
            let vw = c.text_width(val, 12.0, true);
            c.text(r.right() - vw, y + 13.0, val, 12.0, true, t.text);
            let bar = Rect::new(r.x, y + 19.0, r.w, 5.0);
            c.fill_rrect(bar, 2.5, t.wash(24));
            if *frac > 0.01 {
                let col = if *name == "Battery" && *frac < 0.2 { t.danger } else { t.accent };
                c.fill_rrect(Rect::new(bar.x, bar.y, (bar.w * frac).max(5.0), bar.h), 2.5, col);
            }
            if cx.clicked_in(row) && *name != "CPU" && *name != "Memory" {
                act = Some(WidgetAction::OpenPage(*page));
            }
        }
        act
    }
}

pub struct NotificationsWidget;
impl Widget for NotificationsWidget {
    fn kind(&self) -> &'static str {
        "notifications"
    }
    fn title(&self) -> &'static str {
        "Notifications"
    }
    fn about(&self) -> &'static str {
        "The latest notifications"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(3, 2), (3, 3)]
    }
    fn draw(&mut self, c: &mut Canvas, r: Rect, _size: usize, cx: &WidgetCtx) -> Option<WidgetAction> {
        let t = cx.t;
        c.text(r.x, r.y + 12.0, "Notifications", 13.0, true, t.text);
        if cx.history.is_empty() {
            c.text(r.x, r.y + 40.0, "Nothing new", 13.0, false, t.text_dim);
            return None;
        }
        let rows = (((r.h - 24.0) / 38.0).floor() as usize).max(1);
        for (k, h) in cx.history.iter().rev().take(rows).enumerate() {
            let y = r.y + 24.0 + k as f32 * 38.0;
            c.fill_rrect(Rect::new(r.x, y + 4.0, 3.0, 26.0), 1.5, t.accent);
            let when = extras::ago(h.at);
            let ww = c.text_width(&when, 11.0, false);
            c.text(r.right() - ww, y + 14.0, &when, 11.0, false, t.text_dim);
            let title = c.ellipsize(&h.title, 13.0, true, r.w - 18.0 - ww);
            c.text(r.x + 12.0, y + 14.0, &title, 13.0, true, t.text);
            let body = c.ellipsize(&h.body, 12.0, false, r.w - 12.0);
            c.text(r.x + 12.0, y + 30.0, &body, 12.0, false, t.text_dim);
        }
        cx.clicked_in(r).then_some(WidgetAction::OpenCalendar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn layout_round_trips_and_ignores_unknown_widgets() {
        let mut l = WidgetLayer::new();
        l.parse("clock 0 0 1\ncalendar 0 2 0\nbogus 1 1 0\nclock x y z\nsystem 3 0 9\n");
        assert_eq!(l.items.len(), 3, "unknown and malformed lines are skipped");
        assert_eq!(l.items[0].size, 1);
        assert_eq!(l.items[2].size, 1, "sizes are clamped to what the widget offers");
    }

    #[test]
    fn placement_never_overlaps_and_prefers_the_top_right() {
        let mut l = WidgetLayer::new();
        assert!(l.add("clock"));
        assert!(l.add("calendar"));
        assert!(l.add("system"));
        assert_eq!((l.items[0].col, l.items[0].row), (0, 0));
        assert_eq!((l.items[1].col, l.items[1].row), (0, 2), "the second goes below the first");
        for i in 0..l.items.len() {
            for j in i + 1..l.items.len() {
                assert!(!WidgetLayer::overlaps(WidgetLayer::cells(&l.items[i]), WidgetLayer::cells(&l.items[j])), "{i} overlaps {j}");
            }
        }
        // a full grid refuses more
        let tiny = WidgetLayer::new();
        assert!(tiny.find_spot(3, 3, 2, 2).is_none());
    }

    #[test]
    fn apps_can_register_their_own_widgets() {
        struct Mine;
        impl Widget for Mine {
            fn kind(&self) -> &'static str {
                "mine"
            }
            fn title(&self) -> &'static str {
                "Mine"
            }
            fn about(&self) -> &'static str {
                "x"
            }
            fn sizes(&self) -> &'static [(u8, u8)] {
                &[(1, 1)]
            }
            fn draw(&mut self, _: &mut Canvas, _: Rect, _: usize, _: &WidgetCtx) -> Option<WidgetAction> {
                None
            }
        }
        let mut r = Registry::builtin();
        assert!(r.create("mine").is_none());
        r.register("mine", || Box::new(Mine));
        assert!(r.create("mine").is_some() && r.kinds().contains(&"mine") && r.kinds().contains(&"clock"));
    }

    #[test]
    fn time_and_date_text() {
        let now = Local.with_ymd_and_hms(2026, 11, 24, 15, 5, 0).unwrap();
        assert_eq!(time_text(now, true), "15:05");
        assert_eq!(time_text(now, false), "3:05");
        assert_eq!(date_text(now), "Tuesday, November 24");
        let mid = Local.with_ymd_and_hms(2026, 11, 24, 0, 7, 0).unwrap();
        assert_eq!(time_text(mid, false), "12:07");
    }
}
