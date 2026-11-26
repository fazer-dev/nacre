//! Files: the Glass desktop's file browser. A separate application (its own binary and desktop entry); it only
//! depends on the shared UI library. View + input handling live here so they can be tested without a window.
pub mod menu;
pub mod model;

use glass_ui::{Canvas, Rect, Tokens};
use model::*;
use std::path::{Path, PathBuf};

pub const SIDEBAR_W: f32 = 190.0;
/// Below this window width the sidebar is hidden; below these the Modified / Size columns are dropped.
pub const HIDE_SIDEBAR_BELOW: f32 = 560.0;
pub const HIDE_MODIFIED_BELOW: f32 = 520.0;
pub const HIDE_SIZE_BELOW: f32 = 380.0;
pub const TOOLBAR_H: f32 = 54.0;
pub const HEADER_H: f32 = 28.0;
pub const STATUS_H: f32 = 28.0;
pub const ROW_H: f32 = 30.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Backspace,
    Escape,
    F5,
    /// The context-menu key (or Shift+F10).
    Menu,
    Char(String),
}

type Opener = Box<dyn FnMut(&Path) -> Result<(), String>>;
/// Runs a command line (an application opening a file).
type Runner = Box<dyn FnMut(&[String]) -> Result<(), String>>;

pub struct Files {
    pub b: Browser,
    pub home: PathBuf,
    pub places: Vec<Place>,
    pub w: f32,
    pub h: f32,
    pub tokens: Tokens,
    /// Scroll offset of the list in pixels.
    pub scroll: f32,
    pub mx: f32,
    pub my: f32,
    pub status: Option<String>,
    last_click: Option<(usize, f64)>,
    crumb_hits: Vec<(Rect, PathBuf)>,
    opener: Opener,
    /// Installed applications (for opening files) and the web browser chosen in Settings.
    pub apps: Vec<glass_ui::apps::DesktopApp>,
    pub browser: String,
    pub runner: Runner,
    pub menu: Option<menu::Menu>,
    pub picker: Option<menu::Picker>,
    picker_input: glass_ui::dropdown::Input,
    /// Something changed during drawing: draw once more.
    pub redraw: bool,
}

pub fn back_rect() -> Rect {
    Rect::new(14.0, 10.0, 34.0, 34.0)
}
pub fn forward_rect() -> Rect {
    Rect::new(52.0, 10.0, 34.0, 34.0)
}
pub fn up_rect() -> Rect {
    Rect::new(90.0, 10.0, 34.0, 34.0)
}
pub fn place_rect(k: usize) -> Rect {
    Rect::new(10.0, TOOLBAR_H + 14.0 + k as f32 * 36.0, SIDEBAR_W - 20.0, 32.0)
}

impl Files {
    pub fn new(dir: PathBuf, tokens: Tokens, size: (f32, f32), opener: Opener) -> Files {
        let home = home_dir();
        Files { b: Browser::new(dir), places: places(&home), home, w: size.0, h: size.1, tokens, scroll: 0.0, mx: -1.0, my: -1.0, status: None, last_click: None, crumb_hits: vec![], opener, apps: vec![], browser: String::new(), runner: Box::new(|argv| glass_ui::mime::spawn(argv)), menu: None, picker: None, picker_input: Default::default(), redraw: false }
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        self.w = w;
        self.h = h;
        self.clamp_scroll();
    }
    pub fn sidebar_w(&self) -> f32 {
        if self.w < HIDE_SIDEBAR_BELOW { 0.0 } else { SIDEBAR_W }
    }
    pub fn list_rect(&self) -> Rect {
        let sw = self.sidebar_w();
        Rect::new(sw, TOOLBAR_H + HEADER_H, (self.w - sw).max(1.0), (self.h - TOOLBAR_H - HEADER_H - STATUS_H).max(1.0))
    }
    pub fn filter_rect(&self) -> Rect {
        let wd = (self.w * 0.34).clamp(110.0, 236.0);
        Rect::new((self.w - wd - 14.0).max(140.0), 12.0, wd, 30.0)
    }
    pub fn row_rect(&self, i: usize) -> Rect {
        let l = self.list_rect();
        Rect::new(l.x + 8.0, l.y + i as f32 * ROW_H - self.scroll, l.w - 16.0, ROW_H - 2.0)
    }
    fn max_scroll(&self) -> f32 {
        (self.b.visible().len() as f32 * ROW_H - self.list_rect().h).max(0.0)
    }
    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }
    fn ensure_visible(&mut self) {
        let (top, h) = (self.b.sel as f32 * ROW_H, self.list_rect().h);
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW_H > self.scroll + h {
            self.scroll = top + ROW_H - h;
        }
        self.clamp_scroll();
    }
    pub fn title(&self) -> String {
        let name = self.b.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
        format!("Files — {name}")
    }

    /// Open a file with its default application; with none known, the opener (xdg-open) is asked.
    fn open(&mut self, p: &Path) {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let app = glass_ui::mime::Associations::load().default_for(&glass_ui::mime::mime_of(p), &self.apps, &glass_ui::mime::browser_id(&self.browser, &self.apps)).cloned();
        let result = match &app {
            Some(a) => (self.runner)(&glass_ui::mime::open_with(a, p)),
            None => (self.opener)(p),
        };
        self.status = match result {
            Ok(()) => Some(match app {
                Some(a) => format!("Opened {name} with {}", a.name),
                None => format!("Opened {name}"),
            }),
            Err(e) => Some(format!("Could not open: {e}")),
        };
    }
    fn activate(&mut self, i: usize) {
        match self.b.activate(i) {
            Some(Activation::Open(p)) => self.open(&p),
            Some(Activation::Entered(_)) => {
                self.scroll = 0.0;
                self.status = None;
            }
            None => {}
        }
    }
    fn navigate(&mut self, p: PathBuf) {
        self.b.go(p);
        self.scroll = 0.0;
        self.status = None;
    }

    // ------------------------------------------------------------------ input
    pub fn key(&mut self, k: Key, m: Mods) {
        if self.overlay_key(&k) {
            return;
        }
        let page = (self.list_rect().h / ROW_H).floor().max(1.0) as isize;
        match k {
            Key::Down => self.b.select_delta(1),
            Key::Up if m.alt => {
                self.b.up();
                self.scroll = 0.0;
            }
            Key::Up => self.b.select_delta(-1),
            Key::PageDown => self.b.select_delta(page),
            Key::PageUp => self.b.select_delta(-page),
            Key::Home => self.b.select(0),
            Key::End => self.b.select(usize::MAX),
            Key::Left if m.alt => {
                self.b.back();
                self.scroll = 0.0;
            }
            Key::Right if m.alt => {
                self.b.forward();
                self.scroll = 0.0;
            }
            Key::Enter => self.activate(self.b.sel),
            Key::Backspace if !self.b.filter.is_empty() => {
                let mut f = self.b.filter.clone();
                f.pop();
                self.b.set_filter(&f);
            }
            Key::Backspace => {
                self.b.up();
                self.scroll = 0.0;
            }
            Key::Escape => self.b.set_filter(""),
            Key::F5 => self.b.reload(),
            Key::Menu => self.menu_for_selection(),
            Key::Char(s) if m.ctrl && s.eq_ignore_ascii_case("h") => self.b.toggle_hidden(),
            Key::Char(s) if m.ctrl && s.eq_ignore_ascii_case("r") => self.b.reload(),
            Key::Char(s) if !m.ctrl && !m.alt && !s.chars().any(|c| c.is_control()) => {
                let f = format!("{}{}", self.b.filter, s);
                self.b.set_filter(&f);
            }
            _ => {}
        }
        self.ensure_visible();
    }
    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
    }
    pub fn wheel(&mut self, lines: f32) {
        if self.picker.is_some() {
            self.picker_input.wheel += lines;
            return;
        }
        self.menu = None;
        self.scroll += lines * ROW_H * 1.5;
        self.clamp_scroll();
    }
    /// Left click at (x, y); `now_ms` is any monotonic clock (for double-click detection).
    pub fn click(&mut self, x: f32, y: f32, now_ms: f64) {
        self.mx = x;
        self.my = y;
        if self.overlay_click(x, y) {
            return;
        }
        if back_rect().contains(x, y) {
            self.b.back();
            self.scroll = 0.0;
        } else if forward_rect().contains(x, y) {
            self.b.forward();
            self.scroll = 0.0;
        } else if up_rect().contains(x, y) {
            self.b.up();
            self.scroll = 0.0;
        } else if let Some(p) = self.crumb_hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, p)| p.clone()) {
            self.navigate(p);
        } else if let Some(p) = (0..self.places.len()).filter(|_| self.sidebar_w() > 0.0).find(|&k| place_rect(k).contains(x, y)).map(|k| self.places[k].path.clone()) {
            self.navigate(p);
        } else if self.filter_rect().contains(x, y) && !self.b.filter.is_empty() && x > self.filter_rect().right() - 28.0 {
            self.b.set_filter(""); // the clear (x) button
        } else if self.list_rect().contains(x, y) {
            let i = ((y - self.list_rect().y + self.scroll) / ROW_H).floor() as usize;
            if i < self.b.visible().len() {
                self.b.select(i);
                if matches!(self.last_click, Some((j, t)) if j == i && now_ms - t < 400.0) {
                    self.last_click = None;
                    self.activate(i);
                } else {
                    self.last_click = Some((i, now_ms));
                }
            }
        }
        self.ensure_visible();
    }

    // ------------------------------------------------------------------ drawing
    pub fn render(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = (self.w, self.h);
        // Background: nothing (the shell's glass shows through) unless glass is off or contrast is maxed.
        let panel = if t.high_contrast {
            if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        } else if t.opaque {
            t.opaque_surface
        } else {
            [0, 0, 0, 0]
        };
        c.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, panel);
        // sidebar (hidden in narrow windows)
        let sw = self.sidebar_w();
        if sw > 0.0 {
            if t.opaque || t.high_contrast {
                c.fill_rrect(Rect::new(0.0, 0.0, sw, h), 0.0, t.wash(10));
            }
            c.fill_rrect(Rect::new(sw - 1.0, 0.0, 1.0, h), 0.0, t.wash(26));
        }
        for (k, p) in self.places.clone().iter().enumerate().filter(|_| sw > 0.0) {
            let r = place_rect(k);
            let here = self.b.dir == p.path;
            if here {
                c.fill_rrect(r, 9.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
            } else if r.contains(self.mx, self.my) {
                c.fill_rrect(r, 9.0, t.wash(22));
            }
            let col = if p.name == "Root" { [150, 160, 190, 255] } else { [64, 156, 255, 255] };
            c.fill_rrect(Rect::new(r.x + 10.0, r.y + 8.0, 7.0, 4.0), 1.5, col);
            c.fill_rrect(Rect::new(r.x + 10.0, r.y + 11.0, 18.0, 13.0), 3.0, col);
            c.text(r.x + 38.0, r.y + 21.0, &p.name, 14.0, here, t.text);
        }
        // toolbar
        for (r, glyph, enabled) in [(back_rect(), 0, self.b.can_back()), (forward_rect(), 1, self.b.can_forward()), (up_rect(), 2, self.b.dir.parent().is_some())] {
            let hov = r.contains(self.mx, self.my) && enabled;
            c.fill_rrect(r, 9.0, if hov { t.control_hover } else { t.control_fill });
            let col = if enabled { t.text } else { t.wash(70) };
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            match glyph {
                0 => {
                    c.line(cx + 4.0, cy - 7.0, cx - 4.0, cy, 2.0, col);
                    c.line(cx - 4.0, cy, cx + 4.0, cy + 7.0, 2.0, col);
                }
                1 => {
                    c.line(cx - 4.0, cy - 7.0, cx + 4.0, cy, 2.0, col);
                    c.line(cx + 4.0, cy, cx - 4.0, cy + 7.0, 2.0, col);
                }
                _ => {
                    c.line(cx - 7.0, cy + 3.0, cx, cy - 4.0, 2.0, col);
                    c.line(cx, cy - 4.0, cx + 7.0, cy + 3.0, 2.0, col);
                }
            }
        }
        // breadcrumbs (leading segments collapse into "…" when the bar is too narrow)
        self.crumb_hits.clear();
        let crumbs = crumbs(&self.b.dir, &self.home);
        let avail = (self.filter_rect().x - 12.0) - 134.0;
        let avail = avail.max(40.0);
        let widths: Vec<f32> = crumbs.iter().map(|(n, _)| c.text_width(n, 14.0, true) + 26.0).collect();
        let mut first = 0;
        while first + 1 < crumbs.len() && widths[first..].iter().sum::<f32>() > avail {
            first += 1;
        }
        let mut x = 134.0;
        if first > 0 {
            c.text(x, 33.0, "…", 14.0, false, t.text_dim);
            x += 22.0;
        }
        for (i, (name, path)) in crumbs.iter().enumerate().skip(first) {
            let wd = c.text_width(name, 14.0, true);
            let r = Rect::new(x - 6.0, 12.0, wd + 12.0, 30.0);
            let last = i + 1 == crumbs.len();
            if r.contains(self.mx, self.my) && !last {
                c.fill_rrect(r, 8.0, t.wash(22));
            }
            c.text(x, 33.0, name, 14.0, last, if last { t.text } else { t.text_dim });
            self.crumb_hits.push((r, path.clone()));
            x += wd;
            if !last {
                c.text(x + 6.0, 33.0, "›", 14.0, false, t.text_dim);
                x += 20.0;
            }
        }
        // filter field
        let f = self.filter_rect();
        c.fill_rrect(f, 10.0, t.wash(26));
        c.stroke_rrect(f.inset(0.5), 10.0, 1.0, if self.b.filter.is_empty() { t.wash(40) } else { t.accent });
        if self.b.filter.is_empty() {
            c.text(f.x + 12.0, f.y + 20.0, "Type to filter", 13.0, false, t.text_dim);
        } else {
            c.push_clip(Rect::new(f.x, f.y, f.w - 28.0, f.h));
            c.text(f.x + 12.0, f.y + 20.0, &self.b.filter, 13.0, false, t.text);
            c.pop_clip();
            c.text(f.right() - 20.0, f.y + 20.0, "×", 16.0, false, t.text_dim);
        }
        // column header
        let l = self.list_rect();
        c.fill_rrect(Rect::new(l.x, TOOLBAR_H, l.w, 1.0), 0.0, t.wash(26));
        let show_mod = self.w >= HIDE_MODIFIED_BELOW;
        let show_size = self.w >= HIDE_SIZE_BELOW;
        let (size_x, mod_x) = (if show_mod { l.right() - 250.0 } else { l.right() - 110.0 }, l.right() - 150.0);
        c.text(l.x + 52.0, TOOLBAR_H + 19.0, "Name", 12.0, true, t.text_dim);
        if show_size {
            c.text(size_x, TOOLBAR_H + 19.0, "Size", 12.0, true, t.text_dim);
        }
        if show_mod {
            c.text(mod_x, TOOLBAR_H + 19.0, "Modified", 12.0, true, t.text_dim);
        }
        // rows
        let rows: Vec<Entry> = self.b.visible().into_iter().cloned().collect();
        c.push_clip(l);
        let first_row = (self.scroll / ROW_H).floor().max(0.0) as usize;
        let last_row = (((self.scroll + l.h) / ROW_H).ceil() as usize).min(rows.len());
        for i in first_row..last_row {
            let e = &rows[i];
            let r = self.row_rect(i);
            if i == self.b.sel {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
                c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [t.accent[0], t.accent[1], t.accent[2], 170]);
            } else if r.contains(self.mx, self.my) {
                c.fill_rrect(r, 8.0, t.wash(20));
            }
            let ic = Rect::new(r.x + 14.0, r.y + 7.0, 20.0, 15.0);
            if e.is_dir {
                c.fill_rrect(Rect::new(ic.x, ic.y - 2.0, 9.0, 5.0), 2.0, [96, 190, 255, 255]);
                c.fill_rrect(ic, 3.0, [64, 156, 255, 255]);
            } else {
                c.fill_rrect(Rect::new(ic.x + 3.0, ic.y - 2.0, 13.0, 18.0), 2.5, [235, 240, 250, 255]);
                c.line(ic.x + 6.0, ic.y + 4.0, ic.x + 13.0, ic.y + 4.0, 1.2, [120, 130, 160, 255]);
                c.line(ic.x + 6.0, ic.y + 8.0, ic.x + 13.0, ic.y + 8.0, 1.2, [120, 130, 160, 255]);
            }
            let name_right = if show_size { size_x - 10.0 } else { r.right() - 8.0 };
            c.push_clip(Rect::new(r.x, r.y, name_right - r.x, r.h));
            c.text(r.x + 44.0, r.y + 20.0, &e.name, 14.0, false, t.text);
            c.pop_clip();
            if show_size {
                let size = if e.is_dir { "—".to_string() } else { human_size(e.size) };
                c.text(size_x, r.y + 20.0, &size, 12.0, false, t.text_dim);
            }
            if show_mod {
                c.text(mod_x, r.y + 20.0, &human_time(e.modified), 12.0, false, t.text_dim);
            }
        }
        c.pop_clip();
        if rows.is_empty() {
            let msg = match (&self.b.error, self.b.filter.is_empty()) {
                (Some(e), _) => format!("Can't open this folder: {e}"),
                (None, false) => format!("No matches for “{}”", self.b.filter),
                (None, true) => "This folder is empty".to_string(),
            };
            c.text(l.x + 32.0, l.y + 40.0, &msg, 15.0, false, t.text_dim);
        }
        // scrollbar
        let ms = self.max_scroll();
        if ms > 0.0 {
            let track = Rect::new(l.right() - 8.0, l.y + 4.0, 4.0, l.h - 8.0);
            c.fill_rrect(track, 2.0, t.wash(26));
            let th = (track.h * l.h / (l.h + ms)).max(22.0);
            c.fill_rrect(Rect::new(track.x, track.y + (track.h - th) * self.scroll / ms, 4.0, th), 2.0, t.wash(120));
        }
        // status bar
        let sy = h - STATUS_H;
        c.fill_rrect(Rect::new(sw, sy, w - sw, 1.0), 0.0, t.wash(26));
        let shown = rows.len();
        let mut left = format!("{shown} of {} item{}", self.b.total(), if self.b.total() == 1 { "" } else { "s" });
        if let Some(e) = self.b.selected() {
            if !e.is_dir {
                left += &format!(" · {} selected", human_size(e.size));
            }
        }
        if let Some(s) = &self.status {
            left = s.clone();
        }
        let hint = format!("Ctrl+H: hidden files {}", if self.b.show_hidden { "shown" } else { "hidden" });
        let hw = c.text_width(&hint, 12.0, false);
        let lw = c.text_width(&left, 12.0, false);
        c.push_clip(Rect::new(sw, sy, w - sw, STATUS_H));
        c.text(sw + 16.0, sy + 19.0, &left, 12.0, false, t.text_dim);
        if sw + 16.0 + lw + 24.0 + hw < w - 16.0 {
            c.text(w - hw - 16.0, sy + 19.0, &hint, 12.0, false, t.text_dim);
        }
        c.pop_clip();
        self.draw_overlays(c);
    }
}
