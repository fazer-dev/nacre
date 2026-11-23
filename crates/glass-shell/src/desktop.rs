//! Desktop state machine: windows, dock, launcher, top bar. Input-driven, time supplied by caller.
use glass_ui::anim::{lerp, Spring, SPRING_HOVER, SPRING_POP, SPRING_SMOOTH};
use glass_ui::canvas::Canvas;
use glass_ui::icons::{app_icon, Icon};
use glass_ui::tokens::{Tokens, ACCENTS};
use glass_ui::{Rect, Settings, Ui};
use tiny_skia::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppKind {
    Settings,
    Notes,
}
pub struct AppDef {
    pub kind: AppKind,
    pub name: &'static str,
    pub icon: Icon,
    pub size: (f32, f32),
}
pub const APPS: [AppDef; 2] = [
    AppDef { kind: AppKind::Settings, name: "Settings", icon: Icon::Settings, size: (660.0, 440.0) },
    AppDef { kind: AppKind::Notes, name: "Notes", icon: Icon::Notes, size: (480.0, 360.0) },
];
fn def(k: AppKind) -> &'static AppDef {
    APPS.iter().find(|a| a.kind == k).unwrap()
}

pub struct Window {
    pub id: u32,
    pub app: AppKind,
    pub rect: Rect,
    pub open: Spring,
    pub closing: bool,
    pub text: String,
    /// Settings page index (Appearance, Notifications, Accessibility).
    pub page: usize,
}

#[derive(Clone, Copy)]
enum DragKind {
    Move { off_x: f32, off_y: f32 },
    Resize { start_w: f32, start_h: f32, mx: f32, my: f32 },
}
struct Drag {
    id: u32,
    kind: DragKind,
}

pub const TOPBAR_H: f32 = 34.0;
const MIN_W: f32 = 320.0;
const MIN_H: f32 = 200.0;
pub const TITLE_H: f32 = 42.0;

pub struct Desktop {
    pub settings: Settings,
    pub tokens: Tokens,
    pub windows: Vec<Window>,
    pub ui: Ui,
    pub w: f32,
    pub h: f32,
    pub launcher_open: bool,
    pub launcher_anim: Spring,
    pub query: String,
    pub dock_hover: [Spring; 3],
    next_id: u32,
    drag: Option<Drag>,
    settings_dirty: bool,
    wallpaper: Option<Pixmap>,
    pub saves: u32,
    pub toasts: Vec<Toast>,
}

pub struct Toast {
    pub title: String,
    pub body: String,
    pub age: f32,
    pub pos: Spring,
}
pub const TOAST_MS: f32 = 5000.0;
pub const TOAST_W: f32 = 320.0;
pub const TOAST_H: f32 = 72.0;
pub const MAX_TOASTS: usize = 4;
pub const SIDEBAR_W: f32 = 140.0;
pub const PAGES: [&str; 4] = ["Appearance", "Notifications", "Accessibility", "Glass"];
pub const SCALE_NAMES: [&str; 3] = ["Small", "Normal", "Large"];

pub fn page_rect(content: Rect) -> Rect {
    Rect::new(content.x + SIDEBAR_W, content.y, content.w - SIDEBAR_W, content.h)
}
pub fn sidebar_item(content: Rect, k: usize) -> Rect {
    Rect::new(content.x + 12.0, content.y + 12.0 + k as f32 * 42.0, SIDEBAR_W - 24.0, 34.0)
}
pub fn notif_test_rect(pc: Rect) -> Rect {
    let l = settings_layout(pc);
    Rect::new(l.motion.right() - 120.0, l.motion.y - 2.0, 120.0, 30.0)
}
pub fn glass_slider(pc: Rect, k: usize) -> Rect {
    let l = settings_layout(pc);
    Rect::new(l.blur.x, l.opaque.y + k as f32 * 54.0, 200.0, 26.0)
}
pub fn glass_preview(pc: Rect) -> Rect {
    Rect::new(pc.x + 24.0, pc.y + 58.0 + 3.0 * 54.0 + 4.0, pc.w - 48.0, 120.0)
}
pub fn scale_btn(pc: Rect, k: usize) -> Rect {
    let l = settings_layout(pc);
    Rect::new(l.opaque.right() - 3.0 * 72.0 + 6.0 + k as f32 * 72.0 - 6.0, l.opaque.y - 2.0, 66.0, 30.0)
}

/// Settings page layout shared by drawing and tests.
pub struct SettingsLayout {
    pub opaque: Rect,
    pub motion: Rect,
    pub blur: Rect,
    pub accents: [Rect; 4],
    pub dock: Rect,
}
pub fn settings_layout(c: Rect) -> SettingsLayout {
    let x = c.x + 24.0;
    let right = c.right() - 24.0;
    let row = |i: f32| c.y + 58.0 + i * 54.0;
    SettingsLayout {
        opaque: Rect::new(right - 44.0, row(0.0), 44.0, 26.0),
        motion: Rect::new(right - 44.0, row(1.0), 44.0, 26.0),
        blur: Rect::new(right - 200.0, row(2.0), 200.0, 26.0),
        accents: std::array::from_fn(|i| Rect::new(right - 4.0 * 40.0 + i as f32 * 40.0, row(3.0), 32.0, 26.0)),
        dock: Rect::new(right - 200.0, row(4.0), 200.0, 26.0).inset(0.0).into_x(x),
    }
}
trait IntoX {
    fn into_x(self, _x: f32) -> Self;
}
impl IntoX for Rect {
    fn into_x(self, _x: f32) -> Self {
        self
    }
}
pub fn content_rect(win: Rect) -> Rect {
    Rect::new(win.x, win.y + TITLE_H, win.w, win.h - TITLE_H)
}
pub fn close_rect(win: Rect) -> Rect {
    Rect::new(win.right() - 34.0, win.y + 9.0, 24.0, 24.0)
}
pub fn grip_rect(win: Rect) -> Rect {
    Rect::new(win.right() - 22.0, win.bottom() - 22.0, 22.0, 22.0)
}

impl Desktop {
    pub fn new(w: u32, h: u32, settings: Settings) -> Desktop {
        let tokens = Tokens::from_settings(&settings);
        Desktop {
            settings,
            tokens,
            windows: vec![],
            ui: Ui::default(),
            w: w as f32,
            h: h as f32,
            launcher_open: false,
            launcher_anim: Spring::new(0.0, SPRING_SMOOTH),
            query: String::new(),
            dock_hover: [Spring::new(0.0, SPRING_HOVER); 3],
            next_id: 1,
            drag: None,
            settings_dirty: false,
            wallpaper: None,
            saves: 0,
            toasts: vec![],
        }
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        self.w = w as f32;
        self.h = h as f32;
        self.wallpaper = None;
    }

    // ---- input ----
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        self.ui.mx = x;
        self.ui.my = y;
    }
    pub fn pointer_button(&mut self, down: bool) {
        if down && !self.ui.down {
            self.ui.clicked = true;
        }
        if !down && self.ui.down {
            self.ui.released = true;
        }
        self.ui.down = down;
    }
    pub fn key_text(&mut self, s: &str) {
        if s == " " && self.ui.focus.is_some() {
            self.ui.activate = true;
        } else {
            self.ui.typed.push_str(s);
        }
    }
    pub fn key_backspace(&mut self) {
        self.ui.backspace = true;
    }
    pub fn key_tab(&mut self) {
        self.ui.tab = true;
    }
    pub fn key_enter(&mut self) {
        self.ui.activate = true;
        self.ui.typed.push('\n');
    }
    pub fn key_escape(&mut self) {
        if self.launcher_open {
            self.launcher_open = false;
        } else {
            self.ui.focus = None;
        }
    }
    /// Show a toast unless Do-not-disturb is on. Returns whether it was shown.
    pub fn notify(&mut self, title: &str, body: &str) -> bool {
        if self.settings.dnd {
            return false;
        }
        self.toasts.push(Toast { title: title.into(), body: body.into(), age: 0.0, pos: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) } });
        while self.toasts.len() > MAX_TOASTS {
            self.toasts.remove(0);
        }
        true
    }
    pub fn toast_rect(&self, k: usize) -> Rect {
        Rect::new(self.w - 16.0 - TOAST_W, TOPBAR_H + 12.0 + k as f32 * (TOAST_H + 10.0), TOAST_W, TOAST_H)
    }
    pub fn toggle_launcher(&mut self) {
        self.launcher_open = !self.launcher_open;
        self.query.clear();
    }

    // ---- layout ----
    pub fn dock_rect(&self) -> Rect {
        let s = self.settings.dock_icon;
        let n = 3.0;
        let w = n * s + (n - 1.0) * 14.0 + 28.0;
        Rect::new((self.w - w) / 2.0, self.h - s - 28.0 - 10.0, w, s + 28.0)
    }
    pub fn dock_item(&self, i: usize) -> Rect {
        let d = self.dock_rect();
        let s = self.settings.dock_icon;
        Rect::new(d.x + 14.0 + i as f32 * (s + 14.0), d.y + 14.0, s, s)
    }
    pub fn launcher_rect(&self) -> Rect {
        Rect::new((self.w - 560.0) / 2.0, self.h * 0.16, 560.0, 300.0)
    }
    pub fn launcher_matches(&self) -> Vec<&'static AppDef> {
        let q = self.query.to_lowercase();
        APPS.iter().filter(|a| a.name.to_lowercase().contains(&q)).collect()
    }
    pub fn launcher_tile(&self, i: usize) -> Rect {
        let r = self.launcher_rect();
        Rect::new(r.x + 32.0 + i as f32 * 120.0, r.y + 96.0, 96.0, 120.0)
    }

    pub fn open_app(&mut self, kind: AppKind) {
        // Re-focus an existing window instead of stacking duplicates.
        if let Some(i) = self.windows.iter().position(|w| w.app == kind && !w.closing) {
            let w = self.windows.remove(i);
            self.windows.push(w);
            return;
        }
        let d = def(kind);
        let n = self.windows.len() as f32;
        let rect = Rect::new(150.0 + n * 56.0, TOPBAR_H + 40.0 + n * 40.0, d.size.0, d.size.1);
        self.windows.push(Window { id: self.next_id, app: kind, rect, open: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, closing: false, text: String::new(), page: 0 });
        self.next_id += 1;
    }

    fn topmost_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.windows.len()).rev().find(|&i| !self.windows[i].closing && self.windows[i].rect.contains(x, y))
    }

    fn handle_pointer(&mut self) {
        let (mx, my) = (self.ui.mx, self.ui.my);
        // continue drags
        if let Some(d) = &self.drag {
            if !self.ui.down {
                self.drag = None;
            } else if let Some(win) = self.windows.iter_mut().find(|w| w.id == d.id) {
                match d.kind {
                    DragKind::Move { off_x, off_y } => {
                        win.rect.x = mx - off_x;
                        win.rect.y = (my - off_y).max(TOPBAR_H);
                    }
                    DragKind::Resize { start_w, start_h, mx: sx, my: sy } => {
                        win.rect.w = (start_w + mx - sx).max(MIN_W);
                        win.rect.h = (start_h + my - sy).max(MIN_H);
                    }
                }
            }
        }
        if !self.ui.clicked {
            return;
        }
        if let Some(k) = (0..self.toasts.len()).find(|&k| self.toast_rect(k).contains(mx, my)) {
            self.toasts.remove(k);
            self.ui.clicked = false;
            return;
        }
        if self.launcher_open {
            let lr = self.launcher_rect();
            if lr.contains(mx, my) {
                for (i, a) in self.launcher_matches().into_iter().enumerate() {
                    if self.launcher_tile(i).contains(mx, my) {
                        self.launcher_open = false;
                        self.open_app(a.kind);
                        break;
                    }
                }
            } else {
                self.launcher_open = false;
            }
            self.ui.clicked = false;
            return;
        }
        if self.dock_rect().contains(mx, my) {
            for i in 0..3 {
                if self.dock_item(i).contains(mx, my) {
                    if i == 0 {
                        self.toggle_launcher();
                    } else {
                        self.open_app(APPS[i - 1].kind);
                    }
                }
            }
            self.ui.clicked = false;
            return;
        }
        if let Some(i) = self.topmost_at(mx, my) {
            let win = self.windows.remove(i);
            let r = win.rect;
            let id = win.id;
            self.windows.push(win);
            if close_rect(r).contains(mx, my) {
                self.windows.last_mut().unwrap().closing = true;
                self.ui.clicked = false;
            } else if grip_rect(r).contains(mx, my) {
                self.drag = Some(Drag { id, kind: DragKind::Resize { start_w: r.w, start_h: r.h, mx, my } });
                self.ui.clicked = false;
            } else if my < r.y + TITLE_H {
                self.drag = Some(Drag { id, kind: DragKind::Move { off_x: mx - r.x, off_y: my - r.y } });
                self.ui.clicked = false;
            }
            // else: content click stays available to widgets
        } else {
            self.ui.focus = None;
        }
    }

    // ---- frame ----
    /// Process pending input, advance animation by dt_ms, and draw. Returns true while animating.
    pub fn frame(&mut self, dt_ms: f32, c: &mut Canvas) -> bool {
        self.tokens = Tokens::from_settings(&self.settings);
        let instant = self.tokens.reduced_motion;
        self.tokens.anim_ms = if instant { 0.0 } else { 180.0 };
        c.text_scale = [0.9, 1.0, 1.15][self.settings.text_scale.min(2)];
        for t in self.toasts.iter_mut() {
            t.age += dt_ms;
            t.pos.step(dt_ms, instant);
        }
        self.toasts.retain(|t| t.age < TOAST_MS);
        // keyboard routing for launcher
        if self.launcher_open {
            self.query.push_str(&self.ui.typed.replace('\n', ""));
            if self.ui.backspace {
                self.query.pop();
            }
            if self.ui.activate {
                if let Some(a) = self.launcher_matches().first() {
                    let k = a.kind;
                    self.launcher_open = false;
                    self.open_app(k);
                }
            }
            self.ui.typed.clear();
            self.ui.backspace = false;
            self.ui.activate = false;
        }
        self.handle_pointer();
        let mut animating = false;

        self.draw_wallpaper(c);
        self.draw_topbar(c);

        let hover_win = if self.launcher_open || self.dock_rect().contains(self.ui.mx, self.ui.my) { None } else { self.topmost_at(self.ui.mx, self.ui.my) };
        let top_id = self.windows.last().map(|w| w.id);
        for i in 0..self.windows.len() {
            let mut tw = self.windows[i].open;
            if self.windows[i].closing {
                // closing must never bounce past zero: switch to the critically damped spring
                tw.target = 0.0;
                (tw.omega, tw.zeta) = SPRING_SMOOTH;
            }
            tw.step(dt_ms, instant);
            self.windows[i].open = tw;
            animating |= tw.animating();
            let e = tw.x; // may overshoot 1.0 slightly (lively pop)
            let eu = tw.unit();
            let wid = self.windows[i].id;
            let is_top = Some(wid) == top_id;
            let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
            if hover_win != Some(i) {
                self.ui.mx = -1000.0;
                self.ui.my = -1000.0;
                self.ui.clicked = false;
            }
            self.ui.ids.clear();
            let snapshot = if eu < 1.0 { Some(c.pm.clone()) } else { None };
            self.draw_window(c, i, is_top, e);
            if let Some(snap) = snapshot {
                blend_back(c, &snap, self.windows[i].rect, eu);
            }
            if is_top && self.ui.tab {
                let ids = self.ui.ids.clone();
                if !ids.is_empty() {
                    let pos = self.ui.focus.and_then(|f| ids.iter().position(|&x| x == f));
                    self.ui.focus = Some(ids[pos.map(|p| (p + 1) % ids.len()).unwrap_or(0)]);
                }
            }
            self.ui.mx = smx;
            self.ui.my = smy;
            self.ui.clicked = sclk;
        }
        self.windows.retain(|w| !(w.closing && w.open.x <= 0.004));

        // dock
        self.draw_dock(c, dt_ms, instant);
        // launcher
        let lt = if self.launcher_open { 1.0 } else { 0.0 };
        let mut la = self.launcher_anim;
        la.target = lt;
        la.step(dt_ms, instant);
        self.launcher_anim = la;
        animating |= la.animating();
        if la.x > 0.002 {
            self.draw_launcher(c, la.unit());
        }
        self.draw_toasts(c, instant);
        animating |= !self.toasts.is_empty();
        for h in self.dock_hover.iter() {
            animating |= h.animating();
        }

        // persist settings once the pointer is released
        if self.settings_dirty && !self.ui.down {
            if self.settings.save().is_ok() {
                self.saves += 1;
            }
            self.settings_dirty = false;
        }
        self.ui.end_frame();
        animating
    }

    fn draw_wallpaper(&mut self, c: &mut Canvas) {
        let (w, h) = (self.w as u32, self.h as u32);
        if self.wallpaper.as_ref().map(|p| (p.width(), p.height())) != Some((w, h)) {
            self.wallpaper = Some(make_wallpaper(w, h));
        }
        c.pm.draw_pixmap(0, 0, self.wallpaper.as_ref().unwrap().as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }

    fn draw_topbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = Rect::new(0.0, 0.0, self.w, TOPBAR_H);
        c.blur_backdrop(r, 0.0, t.blur_radius);
        c.fill_rrect(r, 0.0, if t.opaque { t.opaque_surface } else { [10, 14, 28, 110] });
        c.fill_rrect(Rect::new(0.0, TOPBAR_H - 1.0, self.w, 1.0), 0.0, [255, 255, 255, 30]);
        c.text(14.0, 22.0, "Glass", 14.0, true, t.text);
        let title = self.windows.last().map(|w| def(w.app).name).unwrap_or("Desktop");
        c.text(70.0, 22.0, title, 14.0, false, t.text_dim);
        let tag = if t.opaque { "Opaque" } else { "Glass" };
        let wd = c.text_width(tag, 12.0, false);
        c.text(self.w - wd - 14.0, 22.0, tag, 12.0, false, t.text_dim);
    }

    fn draw_dock(&mut self, c: &mut Canvas, dt: f32, instant: bool) {
        let t = self.tokens.clone();
        let d = self.dock_rect();
        c.soft_shadow(d, 22.0, 18.0, 0.6);
        c.glass(d, 22.0, &t);
        for i in 0..3 {
            let base = self.dock_item(i);
            let hov = !self.launcher_open && base.contains(self.ui.mx, self.ui.my);
            let tgt = if hov { 1.0 } else { 0.0 };
            self.dock_hover[i].target = tgt;
            self.dock_hover[i].step(dt, instant);
            let s = 1.0 + 0.14 * self.dock_hover[i].x;
            let cx = base.x + base.w / 2.0;
            let r = Rect::new(cx - base.w * s / 2.0, base.y + base.h - base.h * s, base.w * s, base.h * s);
            let icon = if i == 0 { Icon::Launcher } else { APPS[i - 1].icon };
            app_icon(c, r, icon);
            if i > 0 && self.windows.iter().any(|w| w.app == APPS[i - 1].kind && !w.closing) {
                c.fill_circle(cx, d.bottom() - 7.0, 2.5, t.text);
            }
        }
    }

    fn draw_launcher(&mut self, c: &mut Canvas, e: f32) {
        let t = self.tokens.clone();
        let snap = if e < 1.0 { Some(c.pm.clone()) } else { None };
        let mut r = self.launcher_rect();
        r.y += (1.0 - e) * 16.0;
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, (70.0 * e) as u8]);
        c.soft_shadow(r, 24.0, 28.0, 0.8);
        c.glass(r, 24.0, &t);
        // search field
        let sf = Rect::new(r.x + 24.0, r.y + 24.0, r.w - 48.0, 44.0);
        c.fill_rrect(sf, 12.0, [255, 255, 255, 30]);
        c.stroke_rrect(sf.inset(0.5), 12.0, 1.0, if self.query.is_empty() { [255, 255, 255, 40] } else { t.accent });
        if self.query.is_empty() {
            c.text(sf.x + 16.0, sf.y + 28.0, "Search applications", 16.0, false, t.text_dim);
        } else {
            let w = c.text(sf.x + 16.0, sf.y + 28.0, &self.query, 16.0, false, t.text);
            c.fill_rrect(Rect::new(sf.x + 18.0 + w, sf.y + 11.0, 2.0, 22.0), 1.0, t.accent);
        }
        let matches = self.launcher_matches();
        for (i, a) in matches.iter().enumerate() {
            let tile = Rect::new(r.x + 32.0 + i as f32 * 120.0, r.y + (96.0 - (1.0 - e) * 16.0) - 0.0 + 0.0, 96.0, 120.0);
            let tile = Rect::new(tile.x, r.y + 96.0, tile.w, tile.h);
            let hov = tile.contains(self.ui.mx, self.ui.my) || (i == 0 && !self.query.is_empty());
            if hov {
                c.fill_rrect(tile, 14.0, [255, 255, 255, 36]);
            }
            app_icon(c, Rect::new(tile.x + 14.0, tile.y + 10.0, 68.0, 68.0), a.icon);
            let w = c.text_width(a.name, 14.0, true);
            c.text(tile.x + (tile.w - w) / 2.0, tile.y + 104.0, a.name, 14.0, true, t.text);
        }
        if matches.is_empty() {
            c.text(r.x + 32.0, r.y + 130.0, "No matching applications", 15.0, false, t.text_dim);
        }
        c.text(r.x + 24.0, r.bottom() - 18.0, "Enter to open  ·  Esc to close", 12.0, false, t.text_dim);
        if let Some(s) = snap {
            blend_back(c, &s, Rect::new(0.0, 0.0, self.w, self.h), e);
        }
    }

    fn draw_window(&mut self, c: &mut Canvas, i: usize, is_top: bool, e: f32) {
        let t = self.tokens.clone();
        let mut r = self.windows[i].rect;
        r.y += (1.0 - e) * 14.0;
        let app = self.windows[i].app;
        c.soft_shadow(r, t.radius_window, if is_top { 30.0 } else { 16.0 }, if is_top { 0.9 } else { 0.5 });
        c.glass(r, t.radius_window, &t);
        // titlebar
        let tc = if is_top { t.text } else { t.text_dim };
        let icon_r = Rect::new(r.x + 14.0, r.y + 10.0, 22.0, 22.0);
        app_icon(c, icon_r, def(app).icon);
        c.text(r.x + 46.0, r.y + 27.0, def(app).name, 15.0, true, tc);
        let cr = close_rect(r);
        let hov = cr.contains(self.ui.mx, self.ui.my);
        c.fill_circle(cr.x + 12.0, cr.y + 12.0, 10.0, if hov { t.danger } else { [255, 255, 255, 40] });
        c.line(cr.x + 8.0, cr.y + 8.0, cr.x + 16.0, cr.y + 16.0, 1.8, if hov { [30, 10, 10, 255] } else { t.text });
        c.line(cr.x + 16.0, cr.y + 8.0, cr.x + 8.0, cr.y + 16.0, 1.8, if hov { [30, 10, 10, 255] } else { t.text });
        c.fill_rrect(Rect::new(r.x + 14.0, r.y + TITLE_H - 1.0, r.w - 28.0, 1.0), 0.0, [255, 255, 255, 28]);
        // content
        let content = content_rect(r);
        c.push_clip(Rect::new(content.x, content.y, content.w, content.h - 4.0));
        let ownid = self.windows[i].id * 100;
        match app {
            AppKind::Settings => self.draw_settings(c, i, content, ownid),
            AppKind::Notes => self.draw_notes(c, i, content, ownid, is_top),
        }
        c.pop_clip();
        // resize grip
        let g = grip_rect(r);
        for k in 0..3 {
            let o = 6.0 + k as f32 * 5.0;
            c.line(g.right() - o, g.bottom() - 6.0, g.right() - 6.0, g.bottom() - o, 1.4, [255, 255, 255, 110]);
        }
    }

    fn draw_toasts(&mut self, c: &mut Canvas, instant: bool) {
        let t = self.tokens.clone();
        for k in 0..self.toasts.len() {
            let e = if instant { 1.0 } else { self.toasts[k].pos.x };
            let mut r = self.toast_rect(k);
            r.x += (1.0 - e) * 40.0;
            let hov = r.contains(self.ui.mx, self.ui.my);
            c.soft_shadow(r, 16.0, 14.0, 0.6);
            c.glass(r, 16.0, &t);
            if hov {
                c.fill_rrect(r, 16.0, [255, 255, 255, 22]);
            }
            c.fill_rrect(Rect::new(r.x + 12.0, r.y + 14.0, 4.0, r.h - 28.0), 2.0, t.accent);
            c.push_clip(r.inset(2.0));
            c.text(r.x + 28.0, r.y + 28.0, &self.toasts[k].title, 14.0, true, t.text);
            c.text(r.x + 28.0, r.y + 50.0, &self.toasts[k].body, 13.0, false, t.text_dim);
            c.pop_clip();
        }
    }

    fn draw_settings(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let before = self.settings.clone();
        for (k, name) in PAGES.iter().enumerate() {
            if self.ui.button(c, &t, base + 20 + k as u32, sidebar_item(content, k), name, self.windows[i].page == k) {
                self.windows[i].page = k;
            }
        }
        c.fill_rrect(Rect::new(content.x + SIDEBAR_W - 1.0, content.y + 10.0, 1.0, content.h - 24.0), 0.0, [255, 255, 255, 28]);
        let pc = page_rect(content);
        match self.windows[i].page {
            0 => self.settings_appearance(c, pc, base),
            1 => self.settings_notifications(c, pc, base),
            2 => self.settings_access(c, pc, base),
            _ => self.settings_glass(c, pc, base),
        }
        if self.settings != before {
            self.settings_dirty = true;
        }
        c.text(pc.x + 24.0, pc.bottom() - 22.0, "Changes are saved automatically.", 12.0, false, t.text_dim);
    }

    fn settings_notifications(&mut self, c: &mut Canvas, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let l = settings_layout(content);
        let x = content.x + 24.0;
        c.text(x, content.y + 34.0, "Notifications", 20.0, true, t.text);
        setting_row(c, &t, x, l.opaque, "Do not disturb", "Hide pop-up notifications");
        setting_row(c, &t, x, l.motion, "Test notification", if self.settings.dnd { "Disabled while Do not disturb is on" } else { "Show a sample toast" });
        self.settings.dnd = self.ui.toggle(c, &t, base + 11, l.opaque, self.settings.dnd);
        if self.ui.button(c, &t, base + 12, notif_test_rect(content), "Send test", false) {
            self.notify("Test notification", "Glass notifications are working.");
        }
    }

    fn settings_glass(&mut self, c: &mut Canvas, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let x = content.x + 24.0;
        c.text(x, content.y + 34.0, "Glass", 20.0, true, t.text);
        let rows = [
            ("Refraction", format!("{:.0}%", self.settings.refraction * 100.0)),
            ("Chromatic aberration", format!("{:.0}%", self.settings.chromatic * 100.0)),
            ("Bezel width", format!("{:.0} px", self.settings.bezel)),
        ];
        for (k, (name, sub)) in rows.iter().enumerate() {
            setting_row(c, &t, x, glass_slider(content, k), name, sub);
        }
        let ui = &mut self.ui;
        self.settings.refraction = ui.slider(c, &t, base + 17, glass_slider(content, 0), self.settings.refraction, 0.0, 1.0);
        self.settings.chromatic = ui.slider(c, &t, base + 18, glass_slider(content, 1), self.settings.chromatic, 0.0, 1.0);
        self.settings.bezel = ui.slider(c, &t, base + 19, glass_slider(content, 2), self.settings.bezel, 6.0, 28.0);
        // live preview: a pane of glass over bright, high-detail content so the optics are easy to judge
        let pr = glass_preview(content);
        c.push_clip(pr);
        c.fill_rrect(pr, 14.0, [24, 28, 70, 255]);
        for k in 0..14 {
            let cx = pr.x + 34.0 + k as f32 * ((pr.w - 68.0) / 13.0);
            c.fill_circle(cx, pr.y + 28.0 + (k % 3) as f32 * 30.0, 16.0, ACCENTS[k % 4].1);
            c.line(cx - 14.0, pr.bottom() - 14.0, cx + 14.0, pr.y + 14.0, 3.0, [255, 255, 255, 220]);
        }
        c.pop_clip();
        let lens = Rect::new(pr.x + pr.w * 0.22, pr.y + 18.0, pr.w * 0.56, pr.h - 36.0);
        self.tokens = Tokens::from_settings(&self.settings);
        let tk = self.tokens.clone();
        c.glass(lens, 28.0, &tk);
        c.text(lens.x + 20.0, lens.y + lens.h / 2.0 + 5.0, "Liquid glass preview", 15.0, true, tk.text);
    }

    fn settings_access(&mut self, c: &mut Canvas, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let l = settings_layout(content);
        let x = content.x + 24.0;
        c.text(x, content.y + 34.0, "Accessibility", 20.0, true, t.text);
        setting_row(c, &t, x, l.opaque, "Text size", SCALE_NAMES[self.settings.text_scale.min(2)]);
        for (k, name) in SCALE_NAMES.iter().enumerate() {
            if self.ui.button(c, &t, base + 13 + k as u32, scale_btn(content, k), name, self.settings.text_scale == k) {
                self.settings.text_scale = k;
            }
        }
        setting_row(c, &t, x, l.motion, "High contrast", "Stronger borders and text");
        self.settings.high_contrast = self.ui.toggle(c, &t, base + 16, l.motion, self.settings.high_contrast);
    }

    fn settings_appearance(&mut self, c: &mut Canvas, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let l = settings_layout(content);
        let x = content.x + 24.0;
        c.text(x, content.y + 34.0, "Appearance", 20.0, true, t.text);
        setting_row(c, &t, x, l.opaque, "Opaque mode", "Replace glass with solid surfaces");
        setting_row(c, &t, x, l.motion, "Reduce motion", "Skip animations");
        setting_row(c, &t, x, l.blur, "Glass blur", &format!("{:.0} px", self.settings.blur));
        setting_row(c, &t, x, l.accents[0], "Accent colour", ACCENTS[self.settings.accent.min(3)].0);
        setting_row(c, &t, x, l.dock, "Dock icon size", &format!("{:.0} px", self.settings.dock_icon));
        let ui = &mut self.ui;
        self.settings.opaque = ui.toggle(c, &t, base + 1, l.opaque, self.settings.opaque);
        self.settings.reduced_motion = ui.toggle(c, &t, base + 2, l.motion, self.settings.reduced_motion);
        self.settings.blur = ui.slider(c, &t, base + 3, l.blur, self.settings.blur, 0.0, 40.0);
        for (i, r) in l.accents.iter().enumerate() {
            let sel = self.settings.accent == i;
            let hov = r.contains(ui.mx, ui.my);
            ui.ids.push(base + 4 + i as u32);
            c.fill_circle(r.x + 16.0, r.y + 13.0, 11.0, ACCENTS[i].1);
            if sel {
                c.stroke_rrect(Rect::new(r.x + 3.0, r.y + 0.0, 26.0, 26.0), 13.0, 2.0, [255, 255, 255, 255]);
            } else if hov {
                c.stroke_rrect(Rect::new(r.x + 3.0, r.y + 0.0, 26.0, 26.0), 13.0, 1.5, [255, 255, 255, 120]);
            }
            if ui.focus == Some(base + 4 + i as u32) {
                c.stroke_rrect(Rect::new(r.x + 1.0, r.y - 2.0, 30.0, 30.0), 15.0, 2.0, t.text);
                if ui.activate {
                    self.settings.accent = i;
                }
            }
            if hov && ui.clicked {
                self.settings.accent = i;
            }
        }
        self.settings.dock_icon = ui.slider(c, &t, base + 8, l.dock, self.settings.dock_icon, 36.0, 72.0);
    }

    fn draw_notes(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32, is_top: bool) {
        let t = self.tokens.clone();
        let pad = Rect::new(content.x + 20.0, content.y + 12.0, content.w - 40.0, content.h - 76.0);
        c.fill_rrect(pad, 12.0, [0, 0, 0, if t.opaque { 60 } else { 46 }]);
        c.stroke_rrect(pad.inset(0.5), 12.0, 1.0, [255, 255, 255, 30]);
        // typing goes to the text area when this window is on top and no button has focus
        if is_top && self.ui.focus.is_none() {
            self.windows[i].text.push_str(&self.ui.typed);
            if self.ui.backspace {
                self.windows[i].text.pop();
            }
        }
        let text = self.windows[i].text.clone();
        c.push_clip(pad.inset(2.0));
        let (mut x, mut y) = (pad.x + 14.0, pad.y + 30.0);
        let maxx = pad.right() - 14.0;
        if text.is_empty() {
            c.text(x, y, "Start typing…", 16.0, false, t.text_dim);
        }
        for line_part in text.split('\n') {
            for word in line_part.split_inclusive(' ') {
                let w = c.text_width(word, 16.0, false);
                if x + w > maxx && x > pad.x + 14.0 {
                    x = pad.x + 14.0;
                    y += 24.0;
                }
                x += c.text(x, y, word, 16.0, false, t.text);
            }
            x = pad.x + 14.0;
            y += 24.0;
        }
        c.pop_clip();
        let words = text.split_whitespace().count();
        let by = pad.bottom() + 14.0;
        c.text(pad.x, by + 17.0, &format!("{} words · {} characters", words, text.chars().count()), 12.0, false, t.text_dim);
        let br = Rect::new(pad.right() - 80.0, by, 80.0, 28.0);
        if self.ui.button(c, &t, base + 1, br, "Clear", false) {
            self.windows[i].text.clear();
        }
    }
}

fn setting_row(c: &mut Canvas, t: &Tokens, x: f32, r: Rect, name: &str, sub: &str) {
    c.text(x, r.y + 12.0, name, 15.0, false, t.text);
    c.text(x, r.y + 30.0, sub, 12.0, false, t.text_dim);
}

/// Fade the freshly drawn region from `snap` (state before drawing) toward the result by `e`.
fn blend_back(c: &mut Canvas, snap: &Pixmap, r: Rect, e: f32) {
    let w = c.pm.width() as i32;
    let h = c.pm.height() as i32;
    let m = 50.0;
    let (x0, y0) = (((r.x - m).max(0.0)) as i32, ((r.y - m).max(0.0)) as i32);
    let (x1, y1) = (((r.right() + m + 20.0).min(w as f32)) as i32, ((r.bottom() + m + 20.0).min(h as f32)) as i32);
    let k = (e * 256.0) as u32;
    let data = c.pm.data_mut();
    let sd = snap.data();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            for ch in 0..4 {
                let a = sd[i + ch] as u32;
                let b = data[i + ch] as u32;
                data[i + ch] = ((a * (256 - k) + b * k) >> 8) as u8;
            }
        }
    }
}

fn make_wallpaper(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let (wf, hf) = (w as f32, h as f32);
    let mut p = Paint::default();
    p.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(wf, hf),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(22, 28, 84, 255)),
            GradientStop::new(0.5, Color::from_rgba8(56, 40, 128, 255)),
            GradientStop::new(1.0, Color::from_rgba8(14, 96, 124, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
    let blobs = [
        (0.2, 0.25, 0.38, (255, 110, 170)),
        (0.78, 0.2, 0.34, (80, 200, 255)),
        (0.55, 0.85, 0.42, (255, 180, 90)),
        (0.1, 0.9, 0.3, (120, 90, 255)),
    ];
    for (bx, by, br, (r, g, b)) in blobs {
        let (cx, cy, rad) = (bx * wf, by * hf, br * wf.min(hf * 1.6));
        let sh = RadialGradient::new(
            Point::from_xy(cx, cy),
            0.0,
            Point::from_xy(cx, cy),
            rad,
            vec![GradientStop::new(0.0, Color::from_rgba8(r, g, b, 200)), GradientStop::new(1.0, Color::from_rgba8(r, g, b, 0))],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(sh) = sh {
            let mut p = Paint::default();
            p.shader = sh;
            pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
        }
    }
    let _ = lerp(0.0, 1.0, 0.5);
    pm
}
