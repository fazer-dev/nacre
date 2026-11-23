//! Desktop state machine: windows, dock, launcher, top bar. Input-driven, time supplied by caller.
use glass_ui::anim::{lerp, Spring, SPRING_HOVER, SPRING_POP, SPRING_SMOOTH};
use glass_ui::canvas::Canvas;
use glass_ui::icons::{app_icon, Icon};
use glass_ui::tokens::{Tokens, ACCENTS};
use glass_ui::{Rect, Settings, Ui};
use tiny_skia::*;

#[path = "panels.rs"]
mod panels;
pub use panels::{bt_connect_button, bt_toggle, clock_text, net_connect_button, net_password_field, net_row, net_scan_button, net_toggle, power_buttons, sound_sink_row, sound_slider, QsLayout};
use crate::services::{PowerAction, Services, SysState};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppKind {
    Settings,
    Notes,
    Files,
    /// A window owned by an external Wayland client (id assigned by the compositor).
    External(u32),
}
pub struct AppDef {
    pub kind: AppKind,
    pub name: &'static str,
    pub icon: Icon,
    pub size: (f32, f32),
}
pub const APPS: [AppDef; 3] = [
    AppDef { kind: AppKind::Settings, name: "Settings", icon: Icon::Settings, size: (660.0, 540.0) },
    AppDef { kind: AppKind::Notes, name: "Notes", icon: Icon::Notes, size: (480.0, 360.0) },
    AppDef { kind: AppKind::Files, name: "Files", icon: Icon::Files, size: (560.0, 420.0) },
];
/// Launcher button + one dock slot per app.
pub const DOCK_N: usize = APPS.len() + 1;

/// What a dock slot represents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockSlot {
    Launcher,
    App(usize),
    /// A minimized window (by window id).
    Minimized(u32),
}
pub const ROW_H: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Read-only directory listing: hidden files skipped, folders first, then case-insensitive name order.
pub fn list_dir(dir: &std::path::Path) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut v = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(md) = std::fs::metadata(e.path()) else { continue }; // follows symlinks; broken links skipped
        let is_dir = md.is_dir();
        v.push(Entry { name, is_dir, size: if is_dir { 0 } else { md.len() } });
    }
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

pub struct FilesState {
    pub dir: std::path::PathBuf,
    pub entries: Vec<Entry>,
    pub sel: usize,
    pub scroll: usize,
    pub err: Option<String>,
    last_click: (usize, f32),
}
impl FilesState {
    pub fn open(dir: std::path::PathBuf) -> FilesState {
        let mut f = FilesState { dir, entries: vec![], sel: 0, scroll: 0, err: None, last_click: (usize::MAX, -1e9) };
        f.refresh();
        f
    }
    pub fn refresh(&mut self) {
        match list_dir(&self.dir) {
            Ok(e) => {
                self.entries = e;
                self.err = None;
            }
            Err(e) => {
                self.entries.clear();
                self.err = Some(e);
            }
        }
        self.sel = 0;
        self.scroll = 0;
    }
}
fn human_size(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{:.1} KB", n as f64 / 1000.0),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}
enum FilesAction {
    Open(usize),
    Up,
}
fn atomic_write(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.glass-tmp", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
fn byte_at(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(b, _)| b).unwrap_or(s.len())
}
fn def(k: AppKind) -> &'static AppDef {
    APPS.iter().find(|a| a.kind == k).expect("not a built-in app")
}
fn app_icon_of(k: AppKind) -> Icon {
    APPS.iter().find(|a| a.kind == k).map(|a| a.icon).unwrap_or(Icon::Generic)
}

/// Pixels and metadata of an external client's surface (pushed by the compositor).
pub struct ExtSurface {
    pub title: String,
    pub pm: Option<Pixmap>,
    /// Content size last sent to the client as a configure.
    pub configured: (u32, u32),
}
/// Things the shell wants the compositor to tell clients.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    Configure { id: u32, w: u32, h: u32 },
    Close { id: u32 },
    /// Start an installed application (argv from its desktop entry).
    Launch { argv: Vec<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LaunchTarget {
    Builtin(AppKind),
    Installed(Vec<String>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherEntry {
    pub name: String,
    pub icon: Icon,
    pub target: LaunchTarget,
}
pub const LAUNCHER_COLS: usize = 5;
pub const LAUNCHER_ROWS: usize = 3;

pub struct Window {
    pub id: u32,
    pub app: AppKind,
    pub rect: Rect,
    pub open: Spring,
    pub closing: bool,
    pub text: String,
    /// Settings page index (Appearance, Notifications, Accessibility).
    pub page: usize,
    /// Notes: file on disk, unsaved-changes flag, caret as a char index.
    pub path: Option<std::path::PathBuf>,
    pub dirty: bool,
    pub caret: usize,
    pub files: Option<FilesState>,
    pub minimized: bool,
    /// Some(previous rect) while maximized.
    pub restore: Option<Rect>,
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
    /// Installed applications (from desktop entries); only offered when a compositor can run them.
    pub installed: Vec<crate::apps::DesktopApp>,
    pub external_launch: bool,
    pub launcher_sel: usize,
    /// Keyboard focus inside the dock (F2): index of the focused slot.
    pub dock_focus: Option<usize>,
    pub services: Option<Services>,
    pub sys: SysState,
    pub qs_open: bool,
    qs_button: Rect,
    net_sel: Option<String>,
    net_password: String,
    net_input: bool,
    net_scroll: usize,
    power_pending: Option<(PowerAction, f32)>,
    power_armed: Option<PowerAction>,
    power_menu: bool,
    pending_volume: Option<(u8, f32)>,
    last_vol_sent: f32,
    pub clock_text: String,
    /// Page a newly opened Settings window starts on.
    pub default_settings_page: usize,
    pub launcher_row0: usize,
    pub query: String,
    pub dock_hover: Vec<Spring>,
    last_title_click: (u32, f32),
    pub files_root: std::path::PathBuf,
    pub externals: std::collections::HashMap<u32, ExtSurface>,
    pub events: Vec<ShellEvent>,
    pub clock_ms: f32,
    last_top: Option<u32>,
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
/// External content is inset from the glass frame (rounded corners).
pub const EXT_PAD_X: f32 = 6.0;
pub const EXT_PAD_B: f32 = 6.0;
/// Content size for a client, given the window rect.
pub fn ext_size(r: Rect) -> (u32, u32) {
    ((r.w - 2.0 * EXT_PAD_X).max(1.0) as u32, (r.h - TITLE_H - EXT_PAD_B).max(1.0) as u32)
}
pub const PAGES: [&str; 8] = ["Appearance", "Notifications", "Accessibility", "Glass", "Network", "Sound", "Bluetooth", "Power"];
pub const P_APPEARANCE: usize = 0;
pub const P_NOTIFICATIONS: usize = 1;
pub const P_ACCESSIBILITY: usize = 2;
pub const P_GLASS: usize = 3;
pub const P_NETWORK: usize = 4;
pub const P_SOUND: usize = 5;
pub const P_BLUETOOTH: usize = 6;
pub const P_POWER: usize = 7;
/// Sidebar display order (page indices): essentials first.
pub const SIDEBAR_ORDER: [usize; 8] = [P_NETWORK, P_SOUND, P_BLUETOOTH, P_POWER, P_APPEARANCE, P_GLASS, P_NOTIFICATIONS, P_ACCESSIBILITY];
pub fn sidebar_pos(page: usize) -> usize {
    SIDEBAR_ORDER.iter().position(|&p| p == page).unwrap_or(0)
}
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
/// Glass page rows: 0 style presets, 1 refraction, 2 chromatic aberration, 3 opacity, 4 bezel width.
pub const GLASS_ROW: f32 = 44.0;
pub fn glass_slider(pc: Rect, k: usize) -> Rect {
    let l = settings_layout(pc);
    Rect::new(l.blur.x, l.opaque.y + k as f32 * GLASS_ROW, 200.0, 26.0)
}
pub fn preset_btn(pc: Rect, k: usize) -> Rect {
    let r = glass_slider(pc, 0);
    Rect::new(r.x + k as f32 * 68.0, r.y - 2.0, 64.0, 30.0)
}
pub fn dockpos_btn(pc: Rect, k: usize) -> Rect {
    let r = settings_layout(pc).dockpos;
    Rect::new(r.x + k as f32 * 104.0, r.y - 2.0, 96.0, 30.0)
}
pub fn glass_preview(pc: Rect) -> Rect {
    Rect::new(pc.x + 24.0, pc.y + 58.0 + 7.0 * GLASS_ROW + 2.0, pc.w - 48.0, 92.0)
}
/// Style presets: refraction, chromatic aberration, blur, bezel width, glass opacity.
pub const PRESETS: [(&str, [f32; 5]); 3] = [
    ("Clear", [0.9, 0.5, 8.0, 22.0, 0.12]),
    ("Frosted", [0.35, 0.15, 34.0, 14.0, 0.55]),
    ("Dark", [0.6, 0.35, 24.0, 16.0, 0.42]),
];
pub fn preset_matches(s: &Settings, v: &[f32; 5]) -> bool {
    (s.refraction - v[0]).abs() < 0.005 && (s.chromatic - v[1]).abs() < 0.005 && (s.blur - v[2]).abs() < 0.05 && (s.bezel - v[3]).abs() < 0.05 && (s.glass_opacity - v[4]).abs() < 0.005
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
    pub dockpos: Rect,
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
        dockpos: Rect::new(right - 200.0, row(5.0), 200.0, 26.0),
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
pub fn maximize_rect(win: Rect) -> Rect {
    Rect::new(win.right() - 64.0, win.y + 9.0, 24.0, 24.0)
}
pub fn minimize_rect(win: Rect) -> Rect {
    Rect::new(win.right() - 94.0, win.y + 9.0, 24.0, 24.0)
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
            installed: vec![],
            external_launch: false,
            launcher_sel: 0,
            dock_focus: None,
            services: None,
            sys: SysState::default(),
            qs_open: false,
            qs_button: Rect::new(0.0, 0.0, 0.0, 0.0),
            net_sel: None,
            net_password: String::new(),
            net_input: false,
            net_scroll: 0,
            power_pending: None,
            power_armed: None,
            power_menu: false,
            pending_volume: None,
            last_vol_sent: -1e9,
            clock_text: clock_text(),
            default_settings_page: P_NETWORK,
            launcher_row0: 0,
            query: String::new(),
            dock_hover: vec![Spring::new(0.0, SPRING_HOVER); DOCK_N],
            last_title_click: (0, -1e9),
            files_root: std::env::var("GLASS_FILES_ROOT").or_else(|_| std::env::var("HOME")).map(std::path::PathBuf::from).unwrap_or_else(|_| "/".into()),
            clock_ms: 0.0,
            externals: Default::default(),
            events: vec![],
            last_top: None,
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
        self.refit_windows();
    }
    /// Shrink and move a window rect so it lies fully on screen (below the top bar).
    pub fn fit_rect(&self, mut r: Rect) -> Rect {
        let maxw = (self.w - 16.0).max(1.0);
        let maxh = (self.h - TOPBAR_H - 16.0).max(1.0);
        r.w = r.w.min(maxw);
        r.h = r.h.min(maxh);
        r.x = r.x.clamp(8.0_f32.min(self.w - r.w), (self.w - r.w - 8.0).max(0.0));
        r.y = r.y.clamp(TOPBAR_H, (self.h - r.h - 8.0).max(TOPBAR_H));
        r
    }
    /// Keep every window on screen after the display size changed; external clients are re-configured.
    fn refit_windows(&mut self) {
        for i in 0..self.windows.len() {
            let fitted = if self.windows[i].restore.is_some() { self.work_area() } else { self.fit_rect(self.windows[i].rect) };
            if fitted != self.windows[i].rect {
                self.windows[i].rect = fitted;
                if let AppKind::External(id) = self.windows[i].app {
                    let size = ext_size(fitted);
                    if let Some(ext) = self.externals.get_mut(&id) {
                        if ext.configured != size {
                            ext.configured = size;
                            self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                        }
                    }
                }
            }
        }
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
    /// F4: Quick Settings (Wi-Fi, sound, Bluetooth, power).
    pub fn key_quick_settings(&mut self) {
        self.toggle_quick_settings();
        self.ui.focus = None;
    }
    pub fn key_escape(&mut self) {
        if self.qs_open {
            self.qs_open = false;
            self.power_menu = false;
        } else if self.dock_focus.is_some() {
            self.dock_focus = None;
        } else if self.launcher_open {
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
    pub fn key_up(&mut self) {
        self.ui.nav_up = true;
    }
    pub fn key_down(&mut self) {
        self.ui.nav_down = true;
    }
    pub fn key_left(&mut self) {
        self.ui.nav_left = true;
    }
    pub fn key_right(&mut self) {
        self.ui.nav_right = true;
    }
    pub fn key_home(&mut self) {
        self.ui.nav_home = true;
    }
    pub fn key_end(&mut self) {
        self.ui.nav_end = true;
    }
    pub fn activate_dock_slot(&mut self, slot: DockSlot) {
        match slot {
            DockSlot::Launcher => self.toggle_launcher(),
            DockSlot::App(i) => self.open_app(APPS[i].kind),
            DockSlot::Minimized(id) => {
                if let Some(i) = self.windows.iter().position(|w| w.id == id) {
                    let mut w = self.windows.remove(i);
                    w.minimized = false;
                    self.windows.push(w);
                }
            }
        }
    }
    /// Area a maximized window occupies: below the top bar, clear of the dock.
    pub fn work_area(&self) -> Rect {
        let d = self.dock_rect();
        let (x0, y0) = (if self.dock_left() { d.right() + 8.0 } else { 0.0 }, TOPBAR_H);
        let bottom = if self.dock_left() { self.h } else { d.y - 8.0 };
        Rect::new(x0 + 6.0, y0 + 6.0, (self.w - x0 - 12.0).max(MIN_W), (bottom - y0 - 12.0).max(MIN_H))
    }
    fn notify_resized(&mut self, i: usize) {
        if let AppKind::External(id) = self.windows[i].app {
            let size = ext_size(self.windows[i].rect);
            if let Some(ext) = self.externals.get_mut(&id) {
                if ext.configured != size {
                    ext.configured = size;
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                }
            }
        }
    }
    pub fn toggle_maximize_at(&mut self, i: usize) {
        if let Some(prev) = self.windows[i].restore.take() {
            self.windows[i].rect = prev;
        } else {
            self.windows[i].restore = Some(self.windows[i].rect);
            self.windows[i].rect = self.work_area();
        }
        self.notify_resized(i);
    }
    /// Alt+F10: maximize or restore the top window.
    pub fn key_toggle_maximize(&mut self) {
        if let Some(i) = self.top_index() {
            self.toggle_maximize_at(i);
        }
    }
    pub fn minimize_at(&mut self, i: usize) {
        self.windows[i].minimized = true;
        self.ui.focus = None;
    }
    /// Alt+F9: minimize the top window (it waits in the dock).
    pub fn key_minimize_window(&mut self) {
        if let Some(i) = self.top_index() {
            self.minimize_at(i);
        }
    }
    /// F2: move keyboard focus into the dock (arrows choose, Enter opens, Esc leaves).
    pub fn key_dock_focus(&mut self) {
        self.launcher_open = false;
        self.dock_focus = if self.dock_focus.is_some() { None } else { Some(0) };
    }
    fn top_index(&self) -> Option<usize> {
        self.windows.iter().rposition(|w| !w.closing && !w.minimized)
    }
    /// Ctrl+W: close the top window (external clients are asked to close).
    pub fn key_close_window(&mut self) {
        let Some(i) = self.top_index() else { return };
        match self.windows[i].app {
            AppKind::External(id) => self.events.push(ShellEvent::Close { id }),
            _ => self.windows[i].closing = true,
        }
    }
    /// Alt+Tab / F3: bring the bottom-most window to the front.
    pub fn key_cycle_window(&mut self) {
        if let Some(i) = self.windows.iter().position(|w| !w.closing && !w.minimized) {
            if self.windows.iter().filter(|w| !w.closing && !w.minimized).count() > 1 {
                let w = self.windows.remove(i);
                self.windows.push(w);
            }
        }
    }
    /// Alt+arrows: move the top window.
    pub fn key_move_window(&mut self, dx: f32, dy: f32) {
        if let Some(i) = self.top_index() {
            let r = &mut self.windows[i].rect;
            r.x += dx;
            r.y = (r.y + dy).max(TOPBAR_H);
        }
    }
    /// Alt+Shift+arrows: resize the top window (clamped to the minimum size).
    pub fn key_resize_window(&mut self, dw: f32, dh: f32) {
        let Some(i) = self.top_index() else { return };
        let w = &mut self.windows[i];
        w.rect.w = (w.rect.w + dw).max(MIN_W);
        w.rect.h = (w.rect.h + dh).max(MIN_H);
        if let AppKind::External(id) = w.app {
            let size = ext_size(w.rect);
            if let Some(ext) = self.externals.get_mut(&id) {
                if ext.configured != size {
                    ext.configured = size;
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                }
            }
        }
    }
    /// Ctrl+S: save the focused Notes window.
    pub fn key_save(&mut self) {
        if let Some(i) = self.windows.iter().rposition(|w| !w.closing) {
            if self.windows[i].app == AppKind::Notes {
                let _ = self.save_notes(i);
            }
        }
    }

    fn window_title(&self, i: usize) -> String {
        let w = &self.windows[i];
        match w.app {
            AppKind::Notes => {
                let name = w.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
                format!("Notes — {}{}", name, if w.dirty { " •" } else { "" })
            }
            AppKind::External(id) => self.externals.get(&id).map(|e| e.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Window".into()),
            _ => def(w.app).name.to_string(),
        }
    }

    /// Write a Notes window to disk atomically. Untitled notes go to <data dir>/notes/Untitled[ N].txt.
    pub fn save_notes(&mut self, i: usize) -> Result<std::path::PathBuf, String> {
        let path = match self.windows[i].path.clone() {
            Some(p) => p,
            None => {
                let dir = glass_ui::settings::data_dir().join("notes");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let mut p = dir.join("Untitled.txt");
                let mut n = 2;
                while p.exists() {
                    p = dir.join(format!("Untitled {n}.txt"));
                    n += 1;
                }
                p
            }
        };
        if let Err(e) = atomic_write(&path, self.windows[i].text.as_bytes()) {
            let msg = format!("Could not save: {e}");
            self.notify("Save failed", &msg);
            return Err(msg);
        }
        self.windows[i].path = Some(path.clone());
        self.windows[i].dirty = false;
        self.notify("Saved", &path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        Ok(path)
    }

    /// Load a text file into the Notes window. Refuses (never clobbers) when Notes has unsaved edits.
    pub fn open_file_in_notes(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.windows.iter().any(|w| w.app == AppKind::Notes && !w.closing && w.dirty) {
            let m = "Notes has unsaved changes. Save first.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        }
        let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if md.len() > 1_000_000 {
            let m = "File is larger than 1 MB.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let Ok(text) = String::from_utf8(bytes) else {
            let m = "Not a UTF-8 text file.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        };
        self.open_app(AppKind::Notes);
        let w = self.windows.iter_mut().rev().find(|w| w.app == AppKind::Notes && !w.closing).unwrap();
        w.caret = text.chars().count();
        w.text = text;
        w.path = Some(path.to_path_buf());
        w.dirty = false;
        Ok(())
    }

    /// Screenshot helper: fill the Notes window with sample text.
    pub fn type_notes_for_screenshot(&mut self) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.app == AppKind::Notes) {
            w.text = "Readable text on glass\nThe tint only strengthens where the\nbackdrop would make this hard to read.".into();
            w.caret = w.text.chars().count();
        }
    }

    // ---- external (Wayland client) windows ----
    /// Create a window for a new client toplevel.
    pub fn add_external(&mut self, id: u32, title: &str) {
        let n = self.windows.len() as f32;
        let rect = self.fit_rect(Rect::new(150.0 + n * 56.0, TOPBAR_H + 40.0 + n * 40.0, 480.0 + 2.0 * EXT_PAD_X, 320.0 + TITLE_H + EXT_PAD_B));
        self.externals.insert(id, ExtSurface { title: title.into(), pm: None, configured: ext_size(rect) });
        self.windows.push(Window { id: self.next_id, app: AppKind::External(id), rect, open: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, closing: false, text: String::new(), page: 0, path: None, dirty: false, caret: 0, files: None, minimized: false, restore: None });
        self.next_id += 1;
    }
    /// The content size to configure a new client with.
    pub fn external_content_size(&self, id: u32) -> Option<(u32, u32)> {
        let w = self.windows.iter().find(|w| w.app == AppKind::External(id))?;
        Some(ext_size(w.rect))
    }
    /// A client committed a new buffer (premultiplied RGBA, tightly packed).
    pub fn update_external(&mut self, id: u32, w: u32, h: u32, rgba: Vec<u8>) {
        let Some(ext) = self.externals.get_mut(&id) else { return };
        ext.pm = tiny_skia::IntSize::from_wh(w, h).and_then(|sz| Pixmap::from_vec(rgba, sz));
    }
    pub fn set_external_title(&mut self, id: u32, title: &str) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.title = title.into();
        }
    }
    pub fn remove_external(&mut self, id: u32) {
        self.externals.remove(&id);
        for w in self.windows.iter_mut().filter(|w| w.app == AppKind::External(id)) {
            w.closing = true;
        }
    }
    /// If the pointer is over an external window's content: (client id, surface-local x, y).
    pub fn external_under(&self, x: f32, y: f32) -> Option<(u32, f32, f32)> {
        if self.launcher_open || self.dock_rect().contains(x, y) {
            return None;
        }
        let w = &self.windows[self.topmost_at(x, y)?];
        match w.app {
            AppKind::External(id) if y >= w.rect.y + TITLE_H => Some((id, x - (w.rect.x + EXT_PAD_X), y - (w.rect.y + TITLE_H))),
            _ => None,
        }
    }
    /// The external client that should receive keyboard input (top window), if any.
    pub fn top_external(&self) -> Option<u32> {
        match self.windows.iter().rev().find(|w| !w.closing && !w.minimized)?.app {
            AppKind::External(id) => Some(id),
            _ => None,
        }
    }
    fn draw_external(&mut self, c: &mut Canvas, content: Rect, id: u32) {
        c.fill_rrect(Rect::new(content.x + EXT_PAD_X, content.y, content.w - 2.0 * EXT_PAD_X, content.h - EXT_PAD_B), 6.0, [18, 20, 30, 255]);
        let Some(pm) = self.externals.get(&id).and_then(|e| e.pm.as_ref()) else { return };
        let (cw, ch) = ext_size(Rect::new(content.x, content.y - TITLE_H, content.w, content.h + TITLE_H));
        let (x, y) = (content.x as i32 + EXT_PAD_X as i32, content.y as i32);
        if pm.width() <= cw && pm.height() <= ch {
            c.draw_image(x, y, pm);
        } else if let Some(r) = tiny_skia::IntRect::from_xywh(0, 0, pm.width().min(cw), pm.height().min(ch)) {
            if let Some(crop) = pm.clone_rect(r) {
                c.draw_image(x, y, &crop);
            }
        }
    }

    pub fn qs_button_rect(&self) -> Rect {
        self.qs_button
    }
    pub fn toggle_launcher(&mut self) {
        self.launcher_open = !self.launcher_open;
        self.query.clear();
        self.launcher_sel = 0;
        self.launcher_row0 = 0;
        if self.launcher_open && self.external_launch {
            self.installed = crate::apps::scan(&crate::apps::app_dirs());
        }
    }

    // ---- layout ----
    pub fn dock_left(&self) -> bool {
        self.settings.dock_pos == 1
    }
    pub fn dock_slots(&self) -> Vec<DockSlot> {
        let mut v = vec![DockSlot::Launcher];
        v.extend((0..APPS.len()).map(DockSlot::App));
        v.extend(self.windows.iter().filter(|w| w.minimized && !w.closing).map(|w| DockSlot::Minimized(w.id)));
        v
    }
    pub fn dock_rect(&self) -> Rect {
        let s = self.settings.dock_icon;
        let n = self.dock_slots().len() as f32;
        let len = n * s + (n - 1.0) * 14.0 + 28.0;
        if self.dock_left() {
            Rect::new(10.0, (self.h - len) / 2.0 + TOPBAR_H / 2.0, s + 28.0, len)
        } else {
            Rect::new((self.w - len) / 2.0, self.h - s - 28.0 - 10.0, len, s + 28.0)
        }
    }
    pub fn dock_item(&self, i: usize) -> Rect {
        let d = self.dock_rect();
        let s = self.settings.dock_icon;
        if self.dock_left() {
            Rect::new(d.x + 14.0, d.y + 14.0 + i as f32 * (s + 14.0), s, s)
        } else {
            Rect::new(d.x + 14.0 + i as f32 * (s + 14.0), d.y + 14.0, s, s)
        }
    }
    pub fn launcher_rect(&self) -> Rect {
        Rect::new((self.w - 640.0) / 2.0, (self.h * 0.10).max(TOPBAR_H + 8.0), 640.0, 440.0)
    }
    /// Built-in apps first, then installed applications, filtered by the search query (case-insensitive substring).
    pub fn launcher_entries(&self) -> Vec<LauncherEntry> {
        let q = self.query.to_lowercase();
        let mut v: Vec<LauncherEntry> = APPS
            .iter()
            .filter(|a| a.name.to_lowercase().contains(&q))
            .map(|a| LauncherEntry { name: a.name.to_string(), icon: a.icon, target: LaunchTarget::Builtin(a.kind) })
            .collect();
        if self.external_launch {
            v.extend(
                self.installed
                    .iter()
                    .filter(|a| a.name.to_lowercase().contains(&q))
                    .map(|a| LauncherEntry { name: a.name.clone(), icon: Icon::Generic, target: LaunchTarget::Installed(a.argv.clone()) }),
            );
        }
        v
    }
    /// Screen rect of the tile at visible slot `slot` (0-based within the visible grid).
    pub fn launcher_tile(&self, slot: usize) -> Rect {
        let r = self.launcher_rect();
        let (col, row) = (slot % LAUNCHER_COLS, slot / LAUNCHER_COLS);
        Rect::new(r.x + 30.0 + col as f32 * 116.0, r.y + 84.0 + row as f32 * 104.0, 108.0, 100.0)
    }
    /// Indices (into `launcher_entries`) currently visible in the grid.
    fn launcher_visible(&self, n: usize) -> std::ops::Range<usize> {
        let start = self.launcher_row0 * LAUNCHER_COLS;
        start.min(n)..(start + LAUNCHER_COLS * LAUNCHER_ROWS).min(n)
    }
    fn launcher_clamp(&mut self, n: usize) {
        self.launcher_sel = self.launcher_sel.min(n.saturating_sub(1));
        let row = self.launcher_sel / LAUNCHER_COLS;
        if row < self.launcher_row0 {
            self.launcher_row0 = row;
        } else if row >= self.launcher_row0 + LAUNCHER_ROWS {
            self.launcher_row0 = row + 1 - LAUNCHER_ROWS;
        }
    }
    pub fn activate_entry(&mut self, e: LauncherEntry) {
        self.launcher_open = false;
        match e.target {
            LaunchTarget::Builtin(k) => self.open_app(k),
            LaunchTarget::Installed(argv) => self.events.push(ShellEvent::Launch { argv }),
        }
    }

    pub fn open_app(&mut self, kind: AppKind) {
        // Re-focus an existing window instead of stacking duplicates.
        if let Some(i) = self.windows.iter().position(|w| w.app == kind && !w.closing) {
            let mut w = self.windows.remove(i);
            w.minimized = false;
            self.windows.push(w);
            return;
        }
        let d = def(kind);
        let n = self.windows.len() as f32;
        let rect = self.fit_rect(Rect::new(150.0 + n * 56.0, TOPBAR_H + 40.0 + n * 40.0, d.size.0, d.size.1));
        self.windows.push(Window { id: self.next_id, app: kind, rect, open: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, closing: false, text: String::new(), page: self.default_settings_page, path: None, dirty: false, caret: 0, files: None, minimized: false, restore: None });
        self.next_id += 1;
    }

    fn topmost_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.windows.len()).rev().find(|&i| !self.windows[i].closing && !self.windows[i].minimized && self.windows[i].rect.contains(x, y))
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
                        if let AppKind::External(eid) = win.app {
                            let size = ext_size(win.rect);
                            if let Some(ext) = self.externals.get_mut(&eid) {
                                if ext.configured != size {
                                    ext.configured = size;
                                    self.events.push(ShellEvent::Configure { id: eid, w: size.0, h: size.1 });
                                }
                            }
                        }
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
        if self.qs_button.contains(mx, my) {
            self.toggle_quick_settings();
            self.ui.clicked = false;
            return;
        }
        if self.qs_open {
            if !self.qs_rect().contains(mx, my) {
                self.qs_open = false;
                self.power_menu = false;
                self.ui.clicked = false;
            }
            return; // clicks inside belong to the panel's own widgets
        }
        if self.launcher_open {
            let lr = self.launcher_rect();
            if lr.contains(mx, my) {
                let entries = self.launcher_entries();
                let vis = self.launcher_visible(entries.len());
                if let Some(slot) = (0..vis.len()).find(|&s| self.launcher_tile(s).contains(mx, my)) {
                    self.activate_entry(entries[vis.start + slot].clone());
                }
            } else {
                self.launcher_open = false;
            }
            self.ui.clicked = false;
            return;
        }
        if self.dock_rect().contains(mx, my) {
            let slots = self.dock_slots();
            for (i, slot) in slots.iter().enumerate() {
                if self.dock_item(i).contains(mx, my) {
                    self.activate_dock_slot(*slot);
                    break;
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
            let top = self.windows.len() - 1;
            if minimize_rect(r).contains(mx, my) && my < r.y + TITLE_H {
                self.minimize_at(top);
                self.ui.clicked = false;
            } else if maximize_rect(r).contains(mx, my) && my < r.y + TITLE_H {
                self.toggle_maximize_at(top);
                self.ui.clicked = false;
            } else if close_rect(r).contains(mx, my) {
                match self.windows.last().unwrap().app {
                    // external clients are asked to close; the window goes away when they do
                    AppKind::External(eid) => self.events.push(ShellEvent::Close { id: eid }),
                    _ => self.windows.last_mut().unwrap().closing = true,
                }
                self.ui.clicked = false;
            } else if grip_rect(r).contains(mx, my) && self.windows[top].restore.is_none() {
                self.drag = Some(Drag { id, kind: DragKind::Resize { start_w: r.w, start_h: r.h, mx, my } });
                self.ui.clicked = false;
            } else if my < r.y + TITLE_H {
                let now = self.clock_ms;
                if self.last_title_click.0 == id && now - self.last_title_click.1 < 400.0 {
                    self.toggle_maximize_at(top); // double-click the title bar
                    self.last_title_click = (0, -1e9);
                } else {
                    self.last_title_click = (id, now);
                    if self.windows[top].restore.is_none() {
                        self.drag = Some(Drag { id, kind: DragKind::Move { off_x: mx - r.x, off_y: my - r.y } });
                    }
                }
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
        self.clock_ms += dt_ms;
        self.poll_services();
        c.text_scale = [0.9, 1.0, 1.15][self.settings.text_scale.min(2)];
        for t in self.toasts.iter_mut() {
            t.age += dt_ms;
            t.pos.step(dt_ms, instant);
        }
        self.toasts.retain(|t| t.age < TOAST_MS);
        // keyboard routing for launcher
        if self.launcher_open {
            let before = self.query.clone();
            self.query.push_str(&self.ui.typed.replace('\n', ""));
            if self.ui.backspace {
                self.query.pop();
            }
            if self.query != before {
                self.launcher_sel = 0;
                self.launcher_row0 = 0;
            }
            let n = self.launcher_entries().len();
            let sel = self.launcher_sel;
            if self.ui.nav_left {
                self.launcher_sel = sel.saturating_sub(1);
            }
            if self.ui.nav_right {
                self.launcher_sel = sel + 1;
            }
            if self.ui.nav_up && sel >= LAUNCHER_COLS {
                self.launcher_sel = sel - LAUNCHER_COLS;
            }
            if self.ui.nav_down {
                self.launcher_sel = sel + LAUNCHER_COLS;
            }
            if self.ui.nav_down && sel + LAUNCHER_COLS >= n {
                self.launcher_sel = n.saturating_sub(1).max(sel); // stay on the last row's last item
            }
            self.launcher_clamp(n);
            if self.ui.activate {
                if let Some(e) = self.launcher_entries().get(self.launcher_sel).cloned() {
                    self.activate_entry(e);
                }
            }
            self.ui.typed.clear();
            self.ui.backspace = false;
            self.ui.activate = false;
        }
        if let Some(i) = self.dock_focus {
            let left = self.dock_left();
            let (prev, next) = (self.ui.nav_left || (left && self.ui.nav_up), self.ui.nav_right || (left && self.ui.nav_down) || (!left && self.ui.nav_down));
            let prev = prev || (!left && self.ui.nav_up);
            let mut j = i;
            if prev {
                j = i.saturating_sub(1);
            }
            if next {
                j = (i + 1).min(self.dock_slots().len() - 1);
            }
            self.dock_focus = Some(j);
            if self.ui.activate {
                self.dock_focus = None;
                if let Some(slot) = self.dock_slots().get(j).copied() {
                    self.activate_dock_slot(slot);
                }
            }
            // the dock owns the keyboard while focused
            self.ui.typed.clear();
            self.ui.activate = false;
            self.ui.backspace = false;
            self.ui.nav_left = false;
            self.ui.nav_right = false;
            self.ui.nav_up = false;
            self.ui.nav_down = false;
        }
        self.handle_pointer();
        let mut animating = false;

        self.draw_wallpaper(c);
        self.draw_topbar(c);

        // Keyboard focus belongs to a window: switching the active window clears it.
        let active = self.windows.iter().rev().find(|w| !w.closing && !w.minimized).map(|w| w.id);
        if active != self.last_top {
            self.ui.focus = None;
            self.last_top = active;
        }
        let hover_win = if self.launcher_open || self.qs_open || self.dock_rect().contains(self.ui.mx, self.ui.my) { None } else { self.topmost_at(self.ui.mx, self.ui.my) };
        let top_id = self.windows.last().map(|w| w.id);
        for i in 0..self.windows.len() {
            let mut tw = self.windows[i].open;
            if self.windows[i].closing || self.windows[i].minimized {
                // closing/minimizing must never bounce past zero: critically damped spring
                tw.target = 0.0;
                (tw.omega, tw.zeta) = SPRING_SMOOTH;
            } else {
                tw.target = 1.0;
                if tw.omega == SPRING_SMOOTH.0 {
                    (tw.omega, tw.zeta) = SPRING_POP; // restoring from the dock pops back
                }
            }
            tw.step(dt_ms, instant);
            self.windows[i].open = tw;
            animating |= tw.animating();
            let e = tw.x; // may overshoot 1.0 slightly (lively pop)
            let eu = tw.unit();
            if self.windows[i].minimized && tw.x <= 0.004 {
                continue; // fully minimized: nothing to draw
            }
            let wid = self.windows[i].id;
            let is_top = Some(wid) == top_id;
            let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
            if hover_win != Some(i) {
                self.ui.mx = -1000.0;
                self.ui.my = -1000.0;
                self.ui.clicked = false;
            }
            self.ui.ids.clear();
            let rec = c.recording;
            let snapshot = if eu < 1.0 && !rec { Some(c.pm.clone()) } else { None };
            if rec {
                let r = self.windows[i].rect;
                c.begin_layer(Rect::new(r.x - 3.0, r.y - 3.0 + (1.0 - e) * 14.0, r.w + 6.0, r.h + 6.0), eu);
            }
            self.draw_window(c, i, is_top, e);
            c.end_layer();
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
        if self.qs_open {
            let q = self.qs_rect();
            c.begin_layer(Rect::new(q.x - 4.0, q.y - 4.0, q.w + 8.0, q.h + 8.0), 1.0);
            self.draw_quick_settings(c);
            c.end_layer();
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
        if !c.recording {
            c.pm.draw_pixmap(0, 0, self.wallpaper.as_ref().unwrap().as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
    /// The wallpaper image (the GPU renderer uploads it once).
    pub fn wallpaper_image(&mut self) -> &Pixmap {
        let (w, h) = (self.w as u32, self.h as u32);
        if self.wallpaper.as_ref().map(|p| (p.width(), p.height())) != Some((w, h)) {
            self.wallpaper = Some(make_wallpaper(w, h));
        }
        self.wallpaper.as_ref().unwrap()
    }

    fn draw_topbar(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = Rect::new(0.0, 0.0, self.w, TOPBAR_H);
        if c.recording {
            c.begin_layer(r, 1.0);
            c.glass_with(r, 0.0, &t, Some([10, 14, 28, 110]));
        } else {
            c.blur_backdrop(r, 0.0, t.blur_radius);
            c.fill_rrect(r, 0.0, if t.opaque { t.opaque_surface } else { [10, 14, 28, 110] });
        }
        c.fill_rrect(Rect::new(0.0, TOPBAR_H - 1.0, self.w, 1.0), 0.0, [255, 255, 255, 30]);
        c.text(14.0, 22.0, "Glass", 14.0, true, t.text);
        let title = match self.windows.last().map(|w| w.app) {
            Some(AppKind::External(id)) => self.externals.get(&id).map(|e| e.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Window".into()),
            Some(k) => def(k).name.to_string(),
            None => "Desktop".to_string(),
        };
        let title = title.as_str();
        c.text(70.0, 22.0, title, 14.0, false, t.text_dim);
        self.draw_status_cluster(c);
        c.end_layer();
    }

    fn draw_dock(&mut self, c: &mut Canvas, dt: f32, instant: bool) {
        let t = self.tokens.clone();
        let d = self.dock_rect();
        c.begin_layer(Rect::new(d.x - 24.0, d.y - 36.0, d.w + 48.0, d.h + 60.0), 1.0);
        c.soft_shadow(d, 22.0, 18.0, 0.6);
        c.glass(d, 22.0, &t);
        let slots = self.dock_slots();
        self.dock_hover.resize(slots.len(), Spring::new(0.0, SPRING_HOVER));
        for (i, slot) in slots.iter().enumerate() {
            let base = self.dock_item(i);
            let hov = !self.launcher_open && base.contains(self.ui.mx, self.ui.my);
            let tgt = if hov { 1.0 } else { 0.0 };
            self.dock_hover[i].target = tgt;
            self.dock_hover[i].step(dt, instant);
            let s = 1.0 + 0.14 * self.dock_hover[i].x;
            let (cx, cy) = (base.x + base.w / 2.0, base.y + base.h / 2.0);
            // magnify toward the screen edge the dock sits on
            let r = if self.dock_left() {
                Rect::new(base.x, cy - base.h * s / 2.0, base.w * s, base.h * s)
            } else {
                Rect::new(cx - base.w * s / 2.0, base.y + base.h - base.h * s, base.w * s, base.h * s)
            };
            let (icon, running) = match slot {
                DockSlot::Launcher => (Icon::Launcher, false),
                DockSlot::App(a) => (APPS[*a].icon, self.windows.iter().any(|w| w.app == APPS[*a].kind && !w.closing)),
                DockSlot::Minimized(id) => (self.windows.iter().find(|w| w.id == *id).map(|w| app_icon_of(w.app)).unwrap_or(Icon::Generic), true),
            };
            app_icon(c, r, icon);
            if matches!(slot, DockSlot::Minimized(_)) {
                // minimized windows wear a small bar so they read as "parked"
                c.fill_rrect(Rect::new(r.x + r.w * 0.25, r.bottom() - 7.0, r.w * 0.5, 4.0), 2.0, [255, 255, 255, 200]);
            }
            if self.dock_focus == Some(i) {
                c.stroke_rrect(base.inset(-4.0), t.radius_control + 6.0, 2.5, t.accent);
            }
            if running {
                if self.dock_left() {
                    c.fill_circle(d.x + 7.0, cy, 2.5, t.text);
                } else {
                    c.fill_circle(cx, d.bottom() - 7.0, 2.5, t.text);
                }
            }
        }
        c.end_layer();
    }

    fn draw_launcher(&mut self, c: &mut Canvas, e: f32) {
        let t = self.tokens.clone();
        let snap = if e < 1.0 && !c.recording { Some(c.pm.clone()) } else { None };
        let mut r = self.launcher_rect();
        r.y += (1.0 - e) * 16.0;
        if c.recording {
            c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), e);
            c.dim(70);
        } else {
            c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, (70.0 * e) as u8]);
        }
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
        let entries = self.launcher_entries();
        let vis = self.launcher_visible(entries.len());
        for (slot, idx) in vis.clone().enumerate() {
            let en = &entries[idx];
            let mut tile = self.launcher_tile(slot);
            tile.y -= (1.0 - e) * 16.0 * 0.0; // tiles ride with the panel; panel offset is applied via snapshot blend
            let hov = tile.contains(self.ui.mx, self.ui.my);
            if idx == self.launcher_sel {
                c.fill_rrect(tile, 14.0, [t.accent[0], t.accent[1], t.accent[2], 60]);
                c.stroke_rrect(tile.inset(0.5), 14.0, 1.5, [t.accent[0], t.accent[1], t.accent[2], 200]);
            } else if hov {
                c.fill_rrect(tile, 14.0, [255, 255, 255, 30]);
            }
            let ir = Rect::new(tile.x + 22.0, tile.y + 8.0, 64.0, 64.0);
            match &en.target {
                LaunchTarget::Builtin(_) => app_icon(c, ir, en.icon),
                LaunchTarget::Installed(_) => {
                    // no icon-theme loading yet: a gradient tile with the app's initial
                    let hue = en.name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 6;
                    let (top, bot) = [
                        ([255, 140, 120, 255], [214, 70, 100, 255]),
                        ([150, 130, 255, 255], [90, 70, 200, 255]),
                        ([90, 210, 190, 255], [30, 140, 150, 255]),
                        ([255, 200, 100, 255], [230, 130, 50, 255]),
                        ([110, 190, 255, 255], [50, 110, 220, 255]),
                        ([170, 220, 120, 255], [90, 160, 80, 255]),
                    ][hue as usize];
                    c.vgradient_rrect(ir, 16.0, top, bot);
                    c.stroke_rrect(ir.inset(0.5), 16.0, 1.0, [255, 255, 255, 70]);
                    let letter: String = en.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                    let lw = c.text_width(&letter, 30.0, true);
                    c.text(ir.x + (ir.w - lw) / 2.0, ir.y + 44.0, &letter, 30.0, true, [255, 255, 255, 240]);
                }
            }
            // name, ellipsized to the tile
            let mut label = en.name.clone();
            let max_w = tile.w - 8.0;
            if c.text_width(&label, 13.0, true) > max_w {
                while label.pop().is_some() {
                    if c.text_width(&format!("{label}…"), 13.0, true) <= max_w {
                        break;
                    }
                }
                label.push('…');
            }
            let lw = c.text_width(&label, 13.0, true);
            c.text(tile.x + (tile.w - lw) / 2.0, tile.y + 90.0, &label, 13.0, true, t.text);
        }
        if entries.is_empty() {
            c.text(r.x + 32.0, r.y + 130.0, "No matching applications", 15.0, false, t.text_dim);
        }
        if entries.len() > LAUNCHER_COLS * LAUNCHER_ROWS {
            let total_rows = entries.len().div_ceil(LAUNCHER_COLS);
            let track = Rect::new(r.right() - 16.0, r.y + 84.0, 4.0, LAUNCHER_ROWS as f32 * 104.0);
            c.fill_rrect(track, 2.0, [255, 255, 255, 30]);
            let th = (track.h * LAUNCHER_ROWS as f32 / total_rows as f32).max(18.0);
            let ty = track.y + (track.h - th) * self.launcher_row0 as f32 / (total_rows - LAUNCHER_ROWS).max(1) as f32;
            c.fill_rrect(Rect::new(track.x, ty, 4.0, th), 2.0, [255, 255, 255, 120]);
        }
        let hint = format!("{} application{}  ·  arrows to browse  ·  Enter to open  ·  Esc to close", entries.len(), if entries.len() == 1 { "" } else { "s" });
        c.text(r.x + 24.0, r.bottom() - 16.0, &hint, 12.0, false, t.text_dim);
        c.end_layer();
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
        app_icon(c, icon_r, app_icon_of(app));
        let title = self.window_title(i);
        c.text(r.x + 46.0, r.y + 27.0, &title, 15.0, true, tc);
        let cr = close_rect(r);
        let hov = cr.contains(self.ui.mx, self.ui.my);
        c.fill_circle(cr.x + 12.0, cr.y + 12.0, 10.0, if hov { t.danger } else { [255, 255, 255, 40] });
        c.line(cr.x + 8.0, cr.y + 8.0, cr.x + 16.0, cr.y + 16.0, 1.8, if hov { [30, 10, 10, 255] } else { t.text });
        c.line(cr.x + 16.0, cr.y + 8.0, cr.x + 8.0, cr.y + 16.0, 1.8, if hov { [30, 10, 10, 255] } else { t.text });
        let maxed = self.windows[i].restore.is_some();
        for (btn, kind) in [(maximize_rect(r), 1), (minimize_rect(r), 0)] {
            let bh = btn.contains(self.ui.mx, self.ui.my);
            c.fill_circle(btn.x + 12.0, btn.y + 12.0, 10.0, if bh { t.control_hover } else { [255, 255, 255, 40] });
            let g = t.text;
            if kind == 0 {
                c.line(btn.x + 7.0, btn.y + 15.0, btn.x + 17.0, btn.y + 15.0, 1.8, g);
            } else if maxed {
                c.stroke_rrect(Rect::new(btn.x + 6.5, btn.y + 9.5, 8.0, 8.0), 1.5, 1.5, g);
                c.line(btn.x + 9.5, btn.y + 7.5, btn.x + 17.0, btn.y + 7.5, 1.5, g);
                c.line(btn.x + 17.0, btn.y + 7.5, btn.x + 17.0, btn.y + 14.5, 1.5, g);
            } else {
                c.stroke_rrect(Rect::new(btn.x + 7.0, btn.y + 7.0, 10.0, 10.0), 1.5, 1.6, g);
            }
        }
        c.fill_rrect(Rect::new(r.x + 14.0, r.y + TITLE_H - 1.0, r.w - 28.0, 1.0), 0.0, [255, 255, 255, 28]);
        // content
        let content = content_rect(r);
        c.push_clip(Rect::new(content.x, content.y, content.w, content.h - 4.0));
        let ownid = self.windows[i].id * 100;
        match app {
            AppKind::Settings => self.draw_settings(c, i, content, ownid),
            AppKind::Notes => self.draw_notes(c, i, content, ownid, is_top),
            AppKind::Files => self.draw_files(c, i, content, ownid, is_top),
            AppKind::External(id) => self.draw_external(c, content, id),
        }
        c.pop_clip();
        // resize grip (not while maximized)
        let g = grip_rect(r);
        for k in 0..(if self.windows[i].restore.is_some() { 0 } else { 3 }) {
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
            c.begin_layer(Rect::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0), 1.0);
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
            c.end_layer();
        }
    }

    fn draw_settings(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32) {
        let t = self.tokens.clone();
        let before = self.settings.clone();
        for (pos, &page) in SIDEBAR_ORDER.iter().enumerate() {
            if self.ui.button(c, &t, base + 20 + page as u32, sidebar_item(content, pos), PAGES[page], self.windows[i].page == page) {
                self.windows[i].page = page;
            }
        }
        c.fill_rrect(Rect::new(content.x + SIDEBAR_W - 1.0, content.y + 10.0, 1.0, content.h - 24.0), 0.0, [255, 255, 255, 28]);
        let pc = page_rect(content);
        match self.windows[i].page {
            P_APPEARANCE => self.settings_appearance(c, pc, base),
            P_NOTIFICATIONS => self.settings_notifications(c, pc, base),
            P_ACCESSIBILITY => self.settings_access(c, pc, base),
            P_GLASS => self.settings_glass(c, pc, base),
            P_NETWORK => self.settings_network(c, i, pc, base),
            P_SOUND => self.settings_sound(c, pc, base),
            P_BLUETOOTH => self.settings_bluetooth(c, pc, base),
            _ => self.settings_power(c, pc, base),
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
        let active = PRESETS.iter().find(|(_, v)| preset_matches(&self.settings, v)).map(|(n, _)| *n).unwrap_or("Custom");
        let rows = [
            ("Style", active.to_string()),
            ("Refraction", format!("{:.0}%", self.settings.refraction * 100.0)),
            ("Chromatic aberration", format!("{:.0}%", self.settings.chromatic * 100.0)),
            ("Glass opacity", format!("{:.0}%", self.settings.glass_opacity * 100.0)),
            ("Bezel width", format!("{:.0} px", self.settings.bezel)),
            ("Specular highlight", format!("{:.0}%", self.settings.specular * 100.0)),
            ("Light direction", format!("{:.0}°", self.settings.light_angle)),
        ];
        for (k, (name, sub)) in rows.iter().enumerate() {
            setting_row(c, &t, x, glass_slider(content, k), name, sub);
        }
        for (k, (name, v)) in PRESETS.iter().enumerate() {
            let on = preset_matches(&self.settings, v);
            if self.ui.button(c, &t, base + 30 + k as u32, preset_btn(content, k), name, on) {
                self.settings.refraction = v[0];
                self.settings.chromatic = v[1];
                self.settings.blur = v[2];
                self.settings.bezel = v[3];
                self.settings.glass_opacity = v[4];
            }
        }
        let ui = &mut self.ui;
        self.settings.refraction = ui.slider(c, &t, base + 17, glass_slider(content, 1), self.settings.refraction, 0.0, 1.0);
        self.settings.chromatic = ui.slider(c, &t, base + 18, glass_slider(content, 2), self.settings.chromatic, 0.0, 1.0);
        self.settings.glass_opacity = ui.slider(c, &t, base + 33, glass_slider(content, 3), self.settings.glass_opacity, 0.0, 1.0);
        self.settings.bezel = ui.slider(c, &t, base + 19, glass_slider(content, 4), self.settings.bezel, 6.0, 28.0);
        self.settings.specular = ui.slider(c, &t, base + 35, glass_slider(content, 5), self.settings.specular, 0.0, 1.0);
        self.settings.light_angle = ui.slider(c, &t, base + 36, glass_slider(content, 6), self.settings.light_angle, 0.0, 360.0);
        // live preview: a pane of glass over bright, high-detail content so the optics are easy to judge
        let pr = glass_preview(content);
        c.push_clip(pr);
        c.fill_rrect(pr, 14.0, [24, 28, 70, 255]);
        for k in 0..14 {
            let cx = pr.x + 34.0 + k as f32 * ((pr.w - 68.0) / 13.0);
            c.fill_circle(cx, pr.y + 24.0 + (k % 3) as f32 * 24.0, 14.0, ACCENTS[k % 4].1);
            c.line(cx - 14.0, pr.bottom() - 12.0, cx + 14.0, pr.y + 12.0, 3.0, [255, 255, 255, 220]);
        }
        c.pop_clip();
        let lens = Rect::new(pr.x + pr.w * 0.22, pr.y + 14.0, pr.w * 0.56, pr.h - 28.0);
        self.tokens = Tokens::from_settings(&self.settings);
        let tk = self.tokens.clone();
        c.glass(lens, 26.0, &tk);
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
        setting_row(c, &t, x, l.blur, "Readable text", "Darkens glass only where the backdrop would hide text");
        let tr = Rect::new(l.motion.x, l.blur.y, 44.0, 26.0);
        self.settings.legibility = self.ui.toggle(c, &t, base + 34, tr, self.settings.legibility);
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
        setting_row(c, &t, x, l.dockpos, "Dock position", if self.settings.dock_pos == 1 { "Left edge" } else { "Bottom edge" });
        for (k, name) in ["Bottom", "Left"].iter().enumerate() {
            if self.ui.button(c, &t, base + 9 + k as u32, dockpos_btn(content, k), name, self.settings.dock_pos == k) {
                self.settings.dock_pos = k;
            }
        }
    }

    fn draw_notes(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32, is_top: bool) {
        let t = self.tokens.clone();
        let pad = Rect::new(content.x + 20.0, content.y + 12.0, content.w - 40.0, content.h - 76.0);
        c.fill_rrect(pad, 12.0, [0, 0, 0, if t.opaque { 60 } else { 46 }]);
        c.stroke_rrect(pad.inset(0.5), 12.0, 1.0, [255, 255, 255, 30]);
        // editing goes to the text area when this window is on top and no button has focus
        if is_top && self.ui.focus.is_none() {
            let typed = self.ui.typed.clone();
            let (bs, left, right, home, end) = (self.ui.backspace, self.ui.nav_left, self.ui.nav_right, self.ui.nav_home, self.ui.nav_end);
            let w = &mut self.windows[i];
            for ch in typed.chars().filter(|&ch| ch != '\r') {
                let b = byte_at(&w.text, w.caret);
                w.text.insert(b, ch);
                w.caret += 1;
                w.dirty = true;
            }
            if bs && w.caret > 0 {
                let b = byte_at(&w.text, w.caret - 1);
                w.text.remove(b);
                w.caret -= 1;
                w.dirty = true;
            }
            let len = w.text.chars().count();
            if left {
                w.caret = w.caret.saturating_sub(1);
            }
            if right {
                w.caret = (w.caret + 1).min(len);
            }
            if home || end {
                let chars: Vec<char> = w.text.chars().collect();
                if home {
                    while w.caret > 0 && chars[w.caret - 1] != '\n' {
                        w.caret -= 1;
                    }
                } else {
                    while w.caret < len && chars[w.caret] != '\n' {
                        w.caret += 1;
                    }
                }
            }
        }
        let text = self.windows[i].text.clone();
        let caret = self.windows[i].caret;
        c.push_clip(pad.inset(2.0));
        let (mut x, mut y) = (pad.x + 14.0, pad.y + 30.0);
        let maxx = pad.right() - 14.0;
        let mut caret_xy: Option<(f32, f32)> = None;
        if text.is_empty() {
            c.text(x, y, "Start typing…", 16.0, false, t.text_dim);
            caret_xy = Some((x, y));
        }
        let mut idx = 0usize; // char index of the start of the current word
        for line_part in text.split('\n') {
            for word in line_part.split_inclusive(' ') {
                let wlen = word.chars().count();
                let w = c.text_width(word, 16.0, false);
                if x + w > maxx && x > pad.x + 14.0 {
                    x = pad.x + 14.0;
                    y += 24.0;
                }
                if caret_xy.is_none() && caret >= idx && caret <= idx + wlen {
                    let prefix: String = word.chars().take(caret - idx).collect();
                    caret_xy = Some((x + c.text_width(&prefix, 16.0, false), y));
                }
                x += c.text(x, y, word, 16.0, false, t.text);
                idx += wlen;
            }
            if line_part.is_empty() && caret_xy.is_none() && caret == idx {
                caret_xy = Some((pad.x + 14.0, y));
            }
            x = pad.x + 14.0;
            y += 24.0;
            idx += 1; // the newline
        }
        if let (true, Some((cx, cy))) = (is_top, caret_xy) {
            c.fill_rrect(Rect::new(cx, cy - 15.0, 2.0, 20.0), 1.0, t.accent);
        }
        c.pop_clip();
        let words = text.split_whitespace().count();
        let by = pad.bottom() + 14.0;
        c.text(pad.x, by + 17.0, &format!("{} words · {} characters", words, text.chars().count()), 12.0, false, t.text_dim);
        let br = Rect::new(pad.right() - 80.0, by, 80.0, 28.0);
        if self.ui.button(c, &t, base + 1, br, "Clear", false) {
            let w = &mut self.windows[i];
            if !w.text.is_empty() {
                w.dirty = true;
            }
            w.text.clear();
            w.caret = 0;
        }
        let sr = Rect::new(br.x - 88.0, by, 80.0, 28.0);
        if self.ui.button(c, &t, base + 2, sr, "Save", self.windows[i].dirty) {
            let _ = self.save_notes(i);
        }
    }

    fn draw_files(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32, is_top: bool) {
        let t = self.tokens.clone();
        if self.windows[i].files.is_none() {
            self.windows[i].files = Some(FilesState::open(self.files_root.clone()));
        }
        let list_top = content.y + 48.0;
        let rows_vis = (((content.h - 48.0 - 34.0) / ROW_H).floor() as usize).max(1);
        let mut action: Option<FilesAction> = None;
        // keyboard
        if is_top && self.ui.focus.is_none() {
            let (up, down, home, end, enter, bs) = (self.ui.nav_up, self.ui.nav_down, self.ui.nav_home, self.ui.nav_end, self.ui.activate, self.ui.backspace);
            let f = self.windows[i].files.as_mut().unwrap();
            let n = f.entries.len();
            if down && f.sel + 1 < n {
                f.sel += 1;
            }
            if up && f.sel > 0 {
                f.sel -= 1;
            }
            if home {
                f.sel = 0;
            }
            if end && n > 0 {
                f.sel = n - 1;
            }
            if enter && n > 0 {
                action = Some(FilesAction::Open(f.sel));
            }
            if bs {
                action = Some(FilesAction::Up);
            }
        }
        // toolbar
        if self.ui.button(c, &t, base + 1, Rect::new(content.x + 16.0, content.y + 10.0, 56.0, 28.0), "Up", false) {
            action = Some(FilesAction::Up);
        }
        let dir_text = {
            let d = self.windows[i].files.as_ref().unwrap().dir.to_string_lossy().to_string();
            match std::env::var("HOME") {
                Ok(h) if !h.is_empty() && d.starts_with(&h) => format!("~{}", &d[h.len()..]),
                _ => d,
            }
        };
        c.push_clip(Rect::new(content.x + 84.0, content.y + 8.0, content.w - 100.0, 32.0));
        c.text(content.x + 84.0, content.y + 29.0, &dir_text, 13.0, false, t.text_dim);
        c.pop_clip();
        c.fill_rrect(Rect::new(content.x + 14.0, content.y + 44.0, content.w - 28.0, 1.0), 0.0, [255, 255, 255, 28]);
        // list
        let (mx, my, clicked) = (self.ui.mx, self.ui.my, self.ui.clicked);
        let clock = self.clock_ms;
        let f = self.windows[i].files.as_mut().unwrap();
        if f.sel < f.scroll {
            f.scroll = f.sel;
        } else if f.sel >= f.scroll + rows_vis {
            f.scroll = f.sel + 1 - rows_vis;
        }
        let n = f.entries.len();
        c.push_clip(Rect::new(content.x, list_top, content.w, rows_vis as f32 * ROW_H));
        for k in 0..rows_vis.min(n.saturating_sub(f.scroll)) {
            let idx = f.scroll + k;
            let e = &f.entries[idx];
            let r = Rect::new(content.x + 12.0, list_top + k as f32 * ROW_H, content.w - 28.0, ROW_H - 2.0);
            let hov = r.contains(mx, my);
            if idx == f.sel {
                c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
                c.stroke_rrect(r.inset(0.5), 8.0, 1.0, [t.accent[0], t.accent[1], t.accent[2], 160]);
            } else if hov {
                c.fill_rrect(r, 8.0, [255, 255, 255, 26]);
            }
            let ic = Rect::new(r.x + 10.0, r.y + 6.0, 18.0, 15.0);
            if e.is_dir {
                c.fill_rrect(Rect::new(ic.x, ic.y - 2.0, 8.0, 5.0), 2.0, [96, 190, 255, 255]);
                c.fill_rrect(ic, 3.0, [64, 156, 255, 255]);
            } else {
                c.fill_rrect(Rect::new(ic.x + 3.0, ic.y - 2.0, 12.0, 17.0), 2.5, [235, 240, 250, 255]);
                c.line(ic.x + 6.0, ic.y + 4.0, ic.x + 12.0, ic.y + 4.0, 1.2, [120, 130, 160, 255]);
                c.line(ic.x + 6.0, ic.y + 8.0, ic.x + 12.0, ic.y + 8.0, 1.2, [120, 130, 160, 255]);
            }
            c.text(r.x + 40.0, r.y + 19.0, &e.name, 14.0, false, t.text);
            let sz = if e.is_dir { "Folder".to_string() } else { human_size(e.size) };
            let sw = c.text_width(&sz, 12.0, false);
            c.text(r.right() - sw - 12.0, r.y + 19.0, &sz, 12.0, false, t.text_dim);
            if hov && clicked {
                f.sel = idx;
                if f.last_click.0 == idx && clock - f.last_click.1 < 400.0 {
                    action = Some(FilesAction::Open(idx));
                }
                f.last_click = (idx, clock);
            }
        }
        if n == 0 {
            let msg = f.err.clone().map(|e| format!("Can't read folder: {e}")).unwrap_or_else(|| "This folder is empty".into());
            c.text(content.x + 28.0, list_top + 26.0, &msg, 14.0, false, t.text_dim);
        }
        c.pop_clip();
        if n > rows_vis {
            let track = Rect::new(content.right() - 10.0, list_top, 4.0, rows_vis as f32 * ROW_H);
            c.fill_rrect(track, 2.0, [255, 255, 255, 30]);
            let th = (track.h * rows_vis as f32 / n as f32).max(16.0);
            let ty = track.y + (track.h - th) * f.scroll as f32 / (n - rows_vis) as f32;
            c.fill_rrect(Rect::new(track.x, ty, 4.0, th), 2.0, [255, 255, 255, 120]);
        }
        let status = format!("{} item{} · Enter opens · Backspace goes up", n, if n == 1 { "" } else { "s" });
        c.text(content.x + 18.0, content.bottom() - 18.0, &status, 12.0, false, t.text_dim);
        // act (after the borrow of the state ends)
        match action {
            Some(FilesAction::Up) => {
                let f = self.windows[i].files.as_mut().unwrap();
                if let Some(p) = f.dir.parent().map(|p| p.to_path_buf()) {
                    f.dir = p;
                    f.refresh();
                }
            }
            Some(FilesAction::Open(idx)) => {
                let f = self.windows[i].files.as_mut().unwrap();
                if let Some(e) = f.entries.get(idx).cloned() {
                    let path = f.dir.join(&e.name);
                    if e.is_dir {
                        f.dir = path;
                        f.refresh();
                    } else {
                        let _ = self.open_file_in_notes(&path);
                    }
                }
            }
            None => {}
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

pub fn make_wallpaper(w: u32, h: u32) -> Pixmap {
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
