//! Files: the Nacre desktop's file manager. A separate application (its own binary and desktop entry); it only depends
//! on the shared UI library. State and input live here, drawing in `view`, actions in `commands`, so everything can be
//! tested without a window.
pub mod archive;
pub mod bluetooth;
pub mod clip;
pub mod commands;
pub mod dbus;
pub mod dialogs;
pub use glass_ui::drives;
pub mod menu;
pub mod model;
pub mod ops;
pub mod props;
pub mod trash;
mod view;
pub mod pick;
pub mod portal;

use glass_ui::{Rect, Tokens};
use model::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

pub use commands::Cmd;

pub const SIDEBAR_W: f32 = 200.0;
/// Below this window width the sidebar is hidden; below these the Modified / Type / Size columns are dropped.
pub const HIDE_SIDEBAR_BELOW: f32 = 620.0;
pub const HIDE_MODIFIED_BELOW: f32 = 560.0;
pub const HIDE_TYPE_BELOW: f32 = 760.0;
pub const HIDE_SIZE_BELOW: f32 = 380.0;
pub const PREVIEW_W: f32 = 260.0;
pub const TABS_H: f32 = 36.0;
pub const TOOLBAR_H: f32 = 52.0;
pub const COMMANDS_H: f32 = 40.0;
pub const HEADER_H: f32 = 28.0;
pub const STATUS_H: f32 = 28.0;
pub const ROW_H: f32 = 30.0;
/// Grid cell (icon view).
pub const CELL_W: f32 = 124.0;
pub const CELL_H: f32 = 132.0;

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
    Delete,
    Escape,
    Tab,
    F2,
    F4,
    F5,
    /// The context-menu key (or Shift+F10).
    Menu,
    Char(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum View {
    #[default]
    Details,
    Grid,
}

type Opener = Box<dyn FnMut(&Path) -> Result<(), String>>;
/// Runs a command line (an application opening a file).
type Runner = Box<dyn FnMut(&[String]) -> Result<(), String>>;

pub struct Tab {
    pub b: Browser,
    pub scroll: f32,
    /// A running search: results arrive here until `stop` or the end.
    search: Option<(Receiver<Vec<Entry>>, Arc<AtomicBool>)>,
    pub searching: bool,
    stamp: Option<SystemTime>,
}
impl Tab {
    pub fn new(dir: PathBuf) -> Tab {
        let b = Browser::new(dir);
        let stamp = modified(&b.dir);
        Tab { b, scroll: 0.0, search: None, searching: false, stamp }
    }
    fn stop_search(&mut self) {
        if let Some((_, stop)) = self.search.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.searching = false;
    }
}
fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok().and_then(|m| m.modified().ok())
}

/// A file operation running in the background.
pub struct Running {
    pub job: ops::Job,
    /// Where its results appear (they are selected when it finishes).
    pub dest: Option<PathBuf>,
    /// Remember it for Undo.
    pub undoable: bool,
    /// A password to ask for again if the archive refuses.
    pub archive: Option<(PathBuf, PathBuf)>,
    pub started: Instant,
}

/// The result of a mount, unmount or eject.
struct DriveDone {
    drive: drives::Drive,
    new_tab: bool,
    eject: bool,
    /// Ok with a folder: mounted there. Ok without: removed.
    result: Result<Option<PathBuf>, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    List,
    /// The address bar is a text field.
    Address,
    /// The search box.
    Search,
    /// The file name, when saving as the file picker.
    Name,
}

/// Two clicks on the same item within this time open it.
const DOUBLE_CLICK_MS: f64 = 500.0;

#[derive(Clone, Debug)]
pub enum Drag {
    /// Pressed on an item; it becomes a drag once the pointer moves (`band`: a selection rectangle, when pressed on a
    /// column other than the name of an item that was not selected).
    Pending { x: f32, y: f32, index: usize, band: bool },
    Items { paths: Vec<PathBuf>, x: f32, y: f32 },
    /// A selection rectangle drawn from (x, y) (list coordinates, including scrolling).
    Band { x: f32, y: f32, keep: Vec<PathBuf> },
    Scrollbar,
}

pub struct Files {
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub home: PathBuf,
    pub places: Vec<Place>,
    pub pins: Vec<PathBuf>,
    pub drives: Vec<drives::Drive>,
    drive_rx: Option<Receiver<Vec<drives::Drive>>>,
    /// A mount or eject under way (it can wait for a password).
    drive_task: Option<Receiver<DriveDone>>,
    pub w: f32,
    pub h: f32,
    pub tokens: Tokens,
    pub mx: f32,
    pub my: f32,
    pub view: View,
    pub preview: bool,
    pub status: Option<String>,
    pub focus: Focus,
    pub address: dialogs::TextField,
    pub search_text: dialogs::TextField,
    last_click: Option<(usize, f64)>,
    pub drag: Option<Drag>,
    /// Files from another window are held over this one, here.
    pub incoming: Option<(f32, f32)>,
    /// Pressed on an already selected item: a plain release selects only it.
    pending_single: Option<usize>,
    /// Controls drawn last frame, by label.
    pub hits: Vec<(String, Rect)>,
    opener: Opener,
    /// Installed applications (for opening files) and the web browser chosen in Settings.
    pub apps: Vec<glass_ui::apps::DesktopApp>,
    pub browser: String,
    pub runner: Runner,
    pub clipboard: Box<dyn clip::Clipboard>,
    /// What is on the clipboard (checked now and then), for enabling Paste and dimming cut files.
    pub clip: Option<clip::Files>,
    pub menu: Option<menu::Menu>,
    /// The folder a sidebar or breadcrumb menu is about.
    menu_dir: Option<PathBuf>,
    menu_was_space: bool,
    pub picker: Option<menu::Picker>,
    pub(crate) picker_input: glass_ui::dropdown::Input,
    pub dialog: Option<dialogs::Dialog>,
    pub jobs: Vec<Running>,
    pub undo: Vec<ops::Done>,
    thumbs: HashMap<PathBuf, Option<Arc<tiny_skia::Pixmap>>>,
    thumb_tx: Option<Sender<(PathBuf, u32)>>,
    thumb_rx: Option<Receiver<(PathBuf, Option<tiny_skia::Pixmap>)>>,
    thumbs_pending: usize,
    /// Preview of the selected file: (path, first lines of text).
    pub(crate) preview_text: Option<(PathBuf, Vec<String>)>,
    /// Set when this window is the file picker.
    pub choosing: Option<pick::Choosing>,
    /// A request for the window: open another window on this folder.
    pub new_windows: Vec<PathBuf>,
    pub quit: bool,
    /// This computer has Bluetooth (offer to send files).
    pub bluetooth: bool,
    /// Something changed during drawing: draw once more.
    pub redraw: bool,
    last_watch: Instant,
    /// Operations run on the calling thread (tests).
    pub synchronous: bool,
    pub now_ms: f64,
}

impl Files {
    pub fn new(dir: PathBuf, tokens: Tokens, size: (f32, f32), opener: Opener) -> Files {
        let home = home_dir();
        let mut f = Files {
            tabs: vec![Tab::new(dir)], tab: 0, places: places(&home), pins: vec![], drives: vec![], drive_rx: None, drive_task: None, home, w: size.0, h: size.1, tokens, mx: -1.0, my: -1.0, view: View::Details, preview: false, status: None, focus: Focus::List, address: Default::default(), search_text: Default::default(), last_click: None, drag: None, incoming: None, pending_single: None, hits: vec![], opener, apps: vec![], browser: String::new(),
            runner: Box::new(|argv| glass_ui::mime::spawn(argv)), clipboard: Box::new(clip::Local::default()), clip: None, menu: None, menu_dir: None, menu_was_space: false, picker: None, picker_input: Default::default(), dialog: None, jobs: vec![], undo: vec![], thumbs: HashMap::new(), thumb_tx: None, thumb_rx: None, thumbs_pending: 0, preview_text: None, choosing: None, new_windows: vec![], quit: false, redraw: false, last_watch: Instant::now(), synchronous: false, now_ms: 0.0, bluetooth: false,
        };
        f.pins = load_pins();
        f
    }
    /// Start listing drives in the background (the real window).
    pub fn watch_drives(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut last = None;
            loop {
                let now = drives::list();
                if last.as_ref() != Some(&now) {
                    if tx.send(now.clone()).is_err() {
                        break;
                    }
                    last = Some(now);
                } else if tx.send(now).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        });
        self.drive_rx = Some(rx);
    }
    pub fn t(&self) -> &Tab {
        &self.tabs[self.tab]
    }
    pub fn t_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.tab]
    }
    pub fn b(&self) -> &Browser {
        &self.tabs[self.tab].b
    }
    pub fn b_mut(&mut self) -> &mut Browser {
        &mut self.tabs[self.tab].b
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        self.w = w;
        self.h = h;
        self.clamp_scroll();
    }

    // ------------------------------------------------------------------ geometry
    pub fn tabs_h(&self) -> f32 {
        if self.tabs.len() > 1 { TABS_H } else { 0.0 }
    }
    pub fn sidebar_w(&self) -> f32 {
        if self.w < HIDE_SIDEBAR_BELOW { 0.0 } else { SIDEBAR_W }
    }
    pub fn preview_w(&self) -> f32 {
        if self.preview && self.w >= 860.0 { PREVIEW_W } else { 0.0 }
    }
    pub fn header_h(&self) -> f32 {
        if self.view == View::Details { HEADER_H } else { 0.0 }
    }
    pub fn list_rect(&self) -> Rect {
        let (sw, top) = (self.sidebar_w(), self.tabs_h() + TOOLBAR_H + COMMANDS_H + self.header_h());
        Rect::new(sw, top, (self.w - sw - self.preview_w()).max(1.0), (self.h - top - STATUS_H - self.choose_h()).max(1.0))
    }
    pub fn columns(&self) -> usize {
        match self.view {
            View::Details => 1,
            View::Grid => ((self.list_rect().w - 16.0) / CELL_W).floor().max(1.0) as usize,
        }
    }
    /// Where item `i` is drawn.
    pub fn row_rect(&self, i: usize) -> Rect {
        let l = self.list_rect();
        let s = self.t().scroll;
        match self.view {
            View::Details => Rect::new(l.x + 8.0, l.y + i as f32 * ROW_H - s, l.w - 16.0, ROW_H - 2.0),
            View::Grid => {
                let n = self.columns();
                Rect::new(l.x + 8.0 + (i % n) as f32 * CELL_W, l.y + 8.0 + (i / n) as f32 * CELL_H - s, CELL_W - 8.0, CELL_H - 8.0)
            }
        }
    }
    pub fn index_at(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.list_rect();
        if !l.contains(x, y) {
            return None;
        }
        let n = self.b().visible().len();
        let i = match self.view {
            View::Details => ((y - l.y + self.t().scroll) / ROW_H).floor() as usize,
            View::Grid => {
                let cols = self.columns();
                let col = ((x - l.x - 8.0) / CELL_W).floor();
                if col < 0.0 || col as usize >= cols {
                    return None;
                }
                let row = ((y - l.y - 8.0 + self.t().scroll) / CELL_H).floor().max(0.0) as usize;
                let i = row * cols + col as usize;
                if i < n && !self.row_rect(i).contains(x, y) {
                    return None;
                }
                i
            }
        };
        (i < n).then_some(i)
    }
    pub(crate) fn content_h(&self) -> f32 {
        let n = self.b().visible().len();
        match self.view {
            View::Details => n as f32 * ROW_H,
            View::Grid => n.div_ceil(self.columns()) as f32 * CELL_H + 16.0,
        }
    }
    pub(crate) fn max_scroll(&self) -> f32 {
        (self.content_h() - self.list_rect().h).max(0.0)
    }
    pub(crate) fn clamp_scroll(&mut self) {
        let m = self.max_scroll();
        let t = self.t_mut();
        t.scroll = t.scroll.clamp(0.0, m);
    }
    pub(crate) fn ensure_visible(&mut self) {
        let h = self.list_rect().h;
        let (top, size) = match self.view {
            View::Details => (self.b().sel as f32 * ROW_H, ROW_H),
            View::Grid => ((self.b().sel / self.columns()) as f32 * CELL_H, CELL_H + 8.0),
        };
        let t = self.t_mut();
        if top < t.scroll {
            t.scroll = top;
        } else if top + size > t.scroll + h {
            t.scroll = top + size - h;
        }
        self.clamp_scroll();
    }
    pub fn hit(&self, label: &str) -> Option<Rect> {
        self.hits.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }
    fn hit_at(&self, x: f32, y: f32) -> Option<String> {
        self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(l, _)| l.clone())
    }
    pub fn title(&self) -> String {
        if let Some(c) = &self.choosing {
            let fallback = match c.request.mode {
                glass_ui::picker::Mode::Open => "Open a file",
                glass_ui::picker::Mode::Save => "Save as",
                glass_ui::picker::Mode::Folder => "Choose a folder",
            };
            return if c.request.title.is_empty() { fallback.into() } else { c.request.title.clone() };
        }
        let name = match &self.b().kind {
            Kind::Trash => "Trash".into(),
            Kind::Search(q) => format!("Search: {q}"),
            Kind::Folder => self.b().dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into()),
        };
        format!("Files — {name}")
    }

    // ------------------------------------------------------------------ navigation
    pub fn navigate(&mut self, p: PathBuf) {
        self.open_location(p, Kind::Folder);
    }
    pub fn open_location(&mut self, dir: PathBuf, kind: Kind) {
        let t = self.t_mut();
        t.stop_search();
        t.b.open_location(dir, kind);
        t.scroll = 0.0;
        self.after_move();
    }
    pub(crate) fn after_move(&mut self) {
        let t = self.t_mut();
        if !matches!(t.b.kind, Kind::Search(_)) {
            t.stop_search();
            self.search_text.set("");
        }
        let d = self.b().dir.clone();
        self.t_mut().stamp = modified(&d);
        self.focus = Focus::List;
        self.status = None;
        self.drag = None;
    }
    pub fn new_tab(&mut self, dir: PathBuf) {
        let mut t = Tab::new(dir);
        t.b.show_hidden = self.b().show_hidden;
        (t.b.only, t.b.folders_only) = (self.b().only.clone(), self.b().folders_only);
        t.b.reload();
        self.tabs.insert(self.tab + 1, t);
        self.tab += 1;
        self.after_move();
    }
    pub fn close_tab(&mut self, k: usize) {
        if self.tabs.len() == 1 {
            self.quit = true;
            return;
        }
        self.tabs[k].stop_search();
        self.tabs.remove(k);
        if self.tab > k || self.tab >= self.tabs.len() {
            self.tab = self.tab.saturating_sub(1);
        }
        self.focus = Focus::List;
    }
    /// Search below the current folder for names containing `query`.
    pub fn start_search(&mut self, query: &str) {
        let query = query.trim().to_string();
        if query.is_empty() {
            return;
        }
        let root = if self.b().kind == Kind::Trash { self.home.clone() } else { self.b().dir.clone() };
        let hidden = self.b().show_hidden;
        let t = self.t_mut();
        t.stop_search();
        t.b.open_location(root.clone(), Kind::Search(query.clone()));
        t.scroll = 0.0;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let flag = stop.clone();
        let work = move || search(&root, &query, hidden, &flag, &mut |batch| tx.send(batch).is_ok());
        if self.synchronous {
            work();
        } else {
            std::thread::spawn(work);
        }
        let t = self.t_mut();
        t.search = Some((rx, stop));
        t.searching = true;
        self.focus = Focus::List;
    }

    /// Open a file with its default application; with none known, the opener (xdg-open) is asked.
    pub(crate) fn open_file(&mut self, p: &Path) {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let app = glass_ui::mime::Associations::load().default_for(&glass_ui::mime::mime_of(p), &self.apps, &glass_ui::mime::browser_id(&self.browser, &self.apps)).cloned();
        let result = match &app {
            // Files opening an archive means unpacking it, not another copy of Files
            _ if archive::is_archive(p) && app.as_ref().is_none_or(|a| a.id == "glass-files.desktop") => {
                return self.run(Cmd::ExtractHere);
            }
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
    pub(crate) fn activate(&mut self, i: usize) {
        if self.choose_activate(i) {
            return;
        }
        if self.b().kind == Kind::Trash {
            return self.run(Cmd::Properties);
        }
        let Some(e) = self.b().visible().get(i).map(|e| (*e).clone()) else { return };
        if e.is_dir {
            self.navigate(e.path);
        } else if e.is_exec || e.path.extension().is_some_and(|x| x.eq_ignore_ascii_case("appimage") || x.eq_ignore_ascii_case("desktop")) {
            self.dialog = Some(dialogs::Dialog::run_program(&e));
        } else {
            self.open_file(&e.path);
        }
    }

    // ------------------------------------------------------------------ background work
    /// Poll background work and watch for changes. Returns how soon to be called again (milliseconds), and whether
    /// anything visible changed.
    pub fn tick(&mut self) -> (bool, u64) {
        let mut changed = false;
        // drives
        if let Some(rx) = &self.drive_rx {
            while let Ok(d) = rx.try_recv() {
                if d != self.drives {
                    self.drives = d;
                    changed = true;
                }
            }
        }
        if let Some(done) = self.drive_task.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.drive_task = None;
            self.drive_done(done);
            changed = true;
        }
        // search results
        for t in self.tabs.iter_mut() {
            let Some((rx, _)) = &t.search else { continue };
            loop {
                match rx.try_recv() {
                    Ok(batch) => {
                        t.b.add_results(batch);
                        changed = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        t.search = None;
                        t.searching = false;
                        changed = true;
                        break;
                    }
                }
            }
        }
        changed |= self.poll_jobs();
        let mut working = false;
        if let Some(dialogs::Dialog::Props(p)) = &mut self.dialog {
            changed |= p.poll();
            working = p.busy();
            changed |= working;
        }
        // thumbnails
        if let Some(rx) = &self.thumb_rx {
            while let Ok((p, pm)) = rx.try_recv() {
                self.thumbs.insert(p, pm.map(Arc::new));
                self.thumbs_pending = self.thumbs_pending.saturating_sub(1);
                changed = true;
            }
        }
        // the folder changed on disk
        if self.last_watch.elapsed().as_millis() >= 900 {
            self.last_watch = Instant::now();
            let t = self.t_mut();
            let stamp = modified(&if t.b.kind == Kind::Trash { trash::home_bin().join("info") } else { t.b.dir.clone() });
            if stamp != t.stamp && !matches!(t.b.kind, Kind::Search(_)) {
                t.stamp = stamp;
                t.b.reload();
                changed = true;
            }
            self.clamp_scroll();
        }
        let busy = working || !self.jobs.is_empty() || self.drive_task.is_some() || self.tabs.iter().any(|t| t.searching) || self.thumbs_pending > 0;
        (changed, if busy { 50 } else { 1000 })
    }
    /// Look at the clipboard again: another program may have copied something while this window was not in front.
    pub fn refresh_clipboard(&mut self) -> bool {
        let c = self.clipboard.get();
        let changed = c != self.clip;
        self.clip = c;
        changed
    }
    pub(crate) fn thumbnail(&mut self, p: &Path, side: u32) -> Option<Arc<tiny_skia::Pixmap>> {
        if let Some(t) = self.thumbs.get(p) {
            return t.clone();
        }
        if self.synchronous {
            let t = glass_ui::library::thumbnail(p, side, side).map(Arc::new);
            self.thumbs.insert(p.to_path_buf(), t.clone());
            return t;
        }
        if self.thumbs_pending < 4 {
            if self.thumb_tx.is_none() {
                let (tx, jobs) = std::sync::mpsc::channel::<(PathBuf, u32)>();
                let (done, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    for (p, side) in jobs {
                        if done.send((p.clone(), glass_ui::library::thumbnail(&p, side, side))).is_err() {
                            break;
                        }
                    }
                });
                (self.thumb_tx, self.thumb_rx) = (Some(tx), Some(rx));
            }
            if self.thumb_tx.as_ref().is_some_and(|t| t.send((p.to_path_buf(), side)).is_ok()) {
                self.thumbs_pending += 1;
                // asked for: not asked again while it is on its way
                self.thumbs.insert(p.to_path_buf(), None);
            }
        }
        // a very large folder must not keep every picture forever
        if self.thumbs.len() > 2000 {
            self.thumbs.clear();
            self.thumbs_pending = 0;
        }
        None
    }

    // ------------------------------------------------------------------ input
    pub fn key(&mut self, k: Key, m: Mods) {
        if self.dialog.is_some() {
            return self.dialog_key(k, m);
        }
        if self.overlay_key(&k) {
            return;
        }
        match self.focus {
            Focus::Address => return self.address_key(k, m),
            Focus::Search => return self.search_key(k, m),
            Focus::Name => return self.name_key(k, m),
            Focus::List => {}
        }
        let page = (self.list_rect().h / if self.view == View::Details { ROW_H } else { CELL_H }).floor().max(1.0) as isize * self.columns() as isize;
        let cols = self.columns() as isize;
        let grid = self.view == View::Grid;
        match k {
            Key::Up if m.alt => self.run(Cmd::Up),
            Key::Left if m.alt => self.run(Cmd::Back),
            Key::Right if m.alt => self.run(Cmd::Forward),
            Key::Down => self.b_mut().select_delta(cols, m.shift),
            Key::Up => self.b_mut().select_delta(-cols, m.shift),
            Key::Left if grid => self.b_mut().select_delta(-1, m.shift),
            Key::Right if grid => self.b_mut().select_delta(1, m.shift),
            Key::PageDown => self.b_mut().select_delta(page, m.shift),
            Key::PageUp => self.b_mut().select_delta(-page, m.shift),
            Key::Home if m.alt => self.navigate(self.home.clone()),
            Key::Home => {
                if m.shift { self.b_mut().select_range(0, false) } else { self.b_mut().select(0) }
            }
            Key::End => {
                if m.shift { self.b_mut().select_range(usize::MAX, false) } else { self.b_mut().select(usize::MAX) }
            }
            Key::Enter if m.alt => self.run(Cmd::Properties),
            Key::Enter if m.ctrl => self.run(Cmd::OpenInTab),
            // as the picker, Enter answers (a single folder is still entered)
            Key::Enter if self.choosing.is_some() => {
                let selected = self.b().selection();
                match selected.as_slice() {
                    [e] if e.is_dir => self.navigate(e.path.clone()),
                    _ => self.accept(),
                }
            }
            Key::Enter => self.run(Cmd::Open),
            Key::Delete if m.shift => self.run(Cmd::DeleteForever),
            Key::Delete => self.run(Cmd::Delete),
            Key::Backspace if !self.b().filter.is_empty() => {
                let mut f = self.b().filter.clone();
                f.pop();
                self.b_mut().set_filter(&f);
            }
            Key::Backspace => self.run(Cmd::Up),
            Key::Escape => {
                if matches!(self.b().kind, Kind::Search(_)) {
                    let d = self.b().dir.clone();
                    self.navigate(d);
                } else if !self.b().filter.is_empty() {
                    self.b_mut().set_filter("");
                } else if self.choosing.is_some() {
                    self.cancel_choosing();
                } else {
                    self.b_mut().select_none();
                }
            }
            Key::F2 => self.run(Cmd::Rename),
            Key::F4 => self.run(Cmd::Terminal),
            Key::F5 => self.run(Cmd::Refresh),
            Key::Menu => self.menu_for_selection(),
            Key::Tab if m.ctrl => {
                let n = self.tabs.len();
                self.tab = (self.tab + if m.shift { n - 1 } else { 1 }) % n;
            }
            Key::Char(s) if m.ctrl => {
                let c = s.to_lowercase();
                let cmd = match c.as_str() {
                    "c" if m.shift => Some(Cmd::CopyPath),
                    "c" => Some(Cmd::Copy),
                    "x" => Some(Cmd::Cut),
                    "v" => Some(Cmd::Paste),
                    "a" => Some(Cmd::SelectAll),
                    "z" => Some(Cmd::Undo),
                    "n" if m.shift => Some(Cmd::NewFolder),
                    "n" => Some(Cmd::OpenWindow),
                    "t" => Some(Cmd::NewTab),
                    "w" => Some(Cmd::CloseTab),
                    "h" => Some(Cmd::ToggleHidden),
                    "r" => Some(Cmd::Refresh),
                    "i" => Some(Cmd::Properties),
                    "d" => Some(Cmd::Delete),
                    "1" => Some(Cmd::SetView(View::Details)),
                    "2" => Some(Cmd::SetView(View::Grid)),
                    "p" => Some(Cmd::TogglePreview),
                    _ => None,
                };
                if c == "l" {
                    self.focus_address();
                } else if c == "f" || c == "e" {
                    self.focus = Focus::Search;
                    self.search_text.select_all();
                } else if let Some(cmd) = cmd {
                    self.run(cmd);
                }
            }
            Key::Char(s) if m.alt && s.eq_ignore_ascii_case("d") => self.focus_address(),
            Key::Char(s) if m.alt && s.eq_ignore_ascii_case("p") => self.run(Cmd::TogglePreview),
            Key::Char(s) if !m.alt && !s.chars().any(|c| c.is_control()) => {
                if s == " " && self.b().filter.is_empty() {
                    if let Some(i) = Some(self.b().sel) {
                        self.b_mut().toggle(i);
                    }
                } else {
                    let f = format!("{}{}", self.b().filter, s);
                    self.b_mut().set_filter(&f);
                    // the first match is ready for Enter
                    self.b_mut().select(0);
                }
            }
            _ => {}
        }
        self.name_from_selection();
        self.ensure_visible();
    }
    pub(crate) fn focus_address(&mut self) {
        let text = self.b().dir.display().to_string();
        self.address.set(&text);
        self.address.select_all();
        self.focus = Focus::Address;
    }
    fn address_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Escape => self.focus = Focus::List,
            Key::Enter => {
                let text = self.address.text.trim().to_string();
                match self.resolve_typed(&text) {
                    Some(p) if p.is_dir() => self.navigate(p),
                    Some(p) if p.exists() => {
                        if let Some(d) = p.parent() {
                            self.navigate(d.to_path_buf());
                            self.b_mut().select_paths(std::slice::from_ref(&p));
                            self.ensure_visible();
                        }
                    }
                    _ => self.status = Some(format!("There is nothing at “{text}”")),
                }
            }
            // complete the folder name being typed
            Key::Tab => {
                let text = self.address.text.clone();
                let (head, tail) = match text.rfind('/') {
                    Some(i) => (&text[..=i], &text[i + 1..]),
                    None => return,
                };
                if let Some(dir) = self.resolve_typed(head) {
                    let mut found: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().starts_with(&tail.to_lowercase()) && (!n.starts_with('.') || tail.starts_with('.'))).collect();
                    found.sort();
                    if let Some(first) = found.first() {
                        // the part they all share
                        let common = found.iter().skip(1).fold(first.clone(), |acc, n| acc.chars().zip(n.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect());
                        let done = if found.len() == 1 { format!("{first}/") } else { common };
                        self.address.set(&format!("{head}{done}"));
                    }
                }
            }
            k => self.address.key(&k, m),
        }
    }
    /// A typed path: "~", relative to the current folder, or a file:// address.
    pub fn resolve_typed(&self, text: &str) -> Option<PathBuf> {
        if text.is_empty() {
            return None;
        }
        if text.eq_ignore_ascii_case("trash:") || text.eq_ignore_ascii_case("trash:///") {
            return None;
        }
        let p = if text == "~" {
            self.home.clone()
        } else if let Some(rest) = text.strip_prefix("~/") {
            self.home.join(rest)
        } else if text.starts_with("file://") {
            glass_ui::mime::path_of(text)
        } else if text.starts_with('/') {
            PathBuf::from(text)
        } else {
            self.b().dir.join(text)
        };
        Some(std::fs::canonicalize(&p).unwrap_or(p))
    }
    fn search_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Escape => {
                self.search_text.set("");
                self.b_mut().set_filter("");
                if matches!(self.b().kind, Kind::Search(_)) {
                    let d = self.b().dir.clone();
                    self.navigate(d);
                }
                self.focus = Focus::List;
            }
            Key::Enter => {
                let q = self.search_text.text.clone();
                self.b_mut().set_filter("");
                self.start_search(&q);
            }
            Key::Down => {
                self.focus = Focus::List;
                self.b_mut().select(0);
            }
            k => {
                self.search_text.key(&k, m);
                // filters the folder as you type; Enter looks in the folders below as well
                if !matches!(self.b().kind, Kind::Search(_)) {
                    let f = self.search_text.text.clone();
                    self.b_mut().set_filter(&f);
                }
            }
        }
        self.clamp_scroll();
    }
    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
        for f in self.text_fields() {
            f.drag(x);
        }
        match self.drag.clone() {
            Some(Drag::Pending { x: sx, y: sy, band: true, .. }) if (x - sx).hypot(y - sy) > 6.0 => {
                self.last_click = None;
                let top = self.list_rect().y;
                self.drag = Some(Drag::Band { x: sx, y: sy - top + self.t().scroll, keep: vec![] });
                self.mouse_move(x, y);
            }
            Some(Drag::Pending { x: sx, y: sy, index, .. }) if (x - sx).hypot(y - sy) > 6.0 => {
                // what was dragged is not half of a double click
                self.last_click = None;
                if !self.b().visible().get(index).is_some_and(|e| self.b().selected.contains(&e.path)) {
                    self.b_mut().select(index);
                }
                let paths = self.b().selected_paths();
                if !paths.is_empty() && self.b().kind != Kind::Trash {
                    self.drag = Some(Drag::Items { paths, x, y });
                    self.pending_single = None;
                }
            }
            Some(Drag::Items { paths, .. }) => self.drag = Some(Drag::Items { paths, x, y }),
            Some(Drag::Band { x: sx, y: sy, keep }) => {
                let l = self.list_rect();
                // dragging past the edge scrolls
                if y < l.y {
                    self.t_mut().scroll -= (l.y - y).min(40.0);
                } else if y > l.bottom() {
                    self.t_mut().scroll += (y - l.bottom()).min(40.0);
                }
                self.clamp_scroll();
                let cy = y.clamp(l.y, l.bottom()) - l.y + self.t().scroll;
                let band = Rect::new(sx.min(x) - l.x, sy.min(cy), (x - sx).abs(), (cy - sy).abs());
                let hits: Vec<PathBuf> = (0..self.b().visible().len())
                    .filter(|&i| {
                        let r = self.row_rect(i);
                        let r = Rect::new(r.x - l.x, r.y - l.y + self.t().scroll, r.w, r.h);
                        r.x < band.right() && band.x < r.right() && r.y < band.bottom() && band.y < r.bottom()
                    })
                    .map(|i| self.b().visible()[i].path.clone())
                    .collect();
                let b = self.b_mut();
                b.selected = keep.iter().cloned().chain(hits).collect();
            }
            Some(Drag::Scrollbar) => self.scroll_to_pointer(),
            _ => {}
        }
    }
    fn scroll_to_pointer(&mut self) {
        let l = self.list_rect();
        let max = self.max_scroll();
        let th = (l.h * l.h / (l.h + max)).max(30.0);
        let at = ((self.my - l.y - th / 2.0) / (l.h - th).max(1.0)).clamp(0.0, 1.0);
        self.t_mut().scroll = at * max;
    }
    pub fn wheel(&mut self, lines: f32) {
        if self.picker.is_some() {
            self.picker_input.wheel += lines;
            return;
        }
        if self.dialog.is_some() {
            return;
        }
        self.menu = None;
        self.t_mut().scroll += lines * ROW_H * 1.5;
        self.clamp_scroll();
    }
    /// Left button pressed at (x, y); `now_ms` is any monotonic clock (for double-clicks).
    pub fn press(&mut self, x: f32, y: f32, now_ms: f64, m: Mods) {
        self.mx = x;
        self.my = y;
        self.now_ms = now_ms;
        self.drag = None;
        self.pending_single = None;
        if self.dialog.is_some() {
            return self.dialog_click(x, y, m.shift);
        }
        if self.overlay_click(x, y) {
            return;
        }
        let hit = self.hit_at(x, y);
        let editing_address = self.focus == Focus::Address;
        let keeps = |h: &str| matches!(h, "address" | "search") || (self.focus == Focus::Name && h.starts_with("choose-"));
        if self.focus != Focus::List && !hit.as_deref().is_some_and(keeps) {
            self.focus = Focus::List;
        }
        if let Some(h) = hit {
            self.control(&h, m);
            // in a text box the cursor goes where it was clicked (a first click on the path selects all of it)
            match h.as_str() {
                "address" if editing_address => self.address.press(x, m.shift),
                "search" => self.search_text.press(x, m.shift),
                "choose-name" => {
                    if let Some(c) = self.choosing.as_mut() {
                        c.name.press(x, m.shift);
                    }
                }
                _ => {}
            }
            return;
        }
        let l = self.list_rect();
        if !l.contains(x, y) {
            return;
        }
        if self.max_scroll() > 0.0 && x >= l.right() - 14.0 {
            self.drag = Some(Drag::Scrollbar);
            self.scroll_to_pointer();
            return;
        }
        match self.index_at(x, y) {
            Some(i) => {
                let double = matches!(self.last_click, Some((j, t)) if j == i && now_ms - t < DOUBLE_CLICK_MS);
                self.last_click = Some((i, now_ms));
                if m.ctrl {
                    self.b_mut().toggle(i);
                } else if m.shift {
                    self.b_mut().select_range(i, false);
                } else if double {
                    self.last_click = None;
                    self.b_mut().select(i);
                    self.activate(i);
                    return;
                } else {
                    let already = self.b().visible().get(i).is_some_and(|e| self.b().selected.contains(&e.path));
                    if already {
                        self.b_mut().sel = i;
                        self.pending_single = Some(i);
                    } else {
                        self.b_mut().select(i);
                    }
                    let beside_name = self.view == View::Details && x >= self.name_column_end();
                    self.drag = Some(Drag::Pending { x, y, index: i, band: !already && beside_name });
                }
            }
            None => {
                let keep = if m.ctrl { self.b().selected.iter().cloned().collect() } else { vec![] };
                if !m.ctrl {
                    self.b_mut().select_none();
                }
                self.last_click = None;
                self.drag = Some(Drag::Band { x, y: y - l.y + self.t().scroll, keep });
            }
        }
    }
    pub fn release(&mut self, x: f32, y: f32, m: Mods) {
        self.mx = x;
        self.my = y;
        for f in self.text_fields() {
            f.release();
        }
        self.name_from_selection();
        match self.drag.take() {
            Some(Drag::Items { paths, .. }) => self.drop_on(paths, x, y, m),
            _ => {
                if let Some(i) = self.pending_single.take() {
                    self.b_mut().select(i);
                }
            }
        }
    }
    /// The mouse's back and forward buttons: through the folders visited; "back" first closes a menu or dialog.
    pub fn side_button(&mut self, forward: bool) {
        if self.dialog.is_some() || self.menu.is_some() || self.picker.is_some() {
            if !forward {
                self.key(Key::Escape, Mods::default());
            }
            return;
        }
        self.run(if forward { Cmd::Forward } else { Cmd::Back });
    }
    /// A press and release in one (tests and simple callers).
    pub fn click(&mut self, x: f32, y: f32, now_ms: f64) {
        self.press(x, y, now_ms, Mods::default());
        self.release(x, y, Mods::default());
    }
    /// The files being dragged have been taken outside the window: hand them to the desktop to carry on.
    pub fn dragged_out(&self) -> Option<Vec<PathBuf>> {
        match &self.drag {
            Some(Drag::Items { paths, x, y }) if *x < 0.0 || *y < 0.0 || *x >= self.w || *y >= self.h => Some(paths.clone()),
            _ => None,
        }
    }
    /// The drag now belongs to the desktop (it ends with a drop, here or in another window).
    pub fn drag_handed_over(&mut self) {
        self.drag = None;
        self.pending_single = None;
        self.last_click = None;
    }
    /// Files dragged from a window (this one or another) were let go at (x, y). `copy`: keep the originals.
    pub fn dropped(&mut self, paths: Vec<PathBuf>, x: f32, y: f32, copy: bool) {
        self.incoming = None;
        if self.dialog.is_some() || self.picker.is_some() {
            return;
        }
        self.menu = None;
        let paths = paths.into_iter().filter(|p| p.symlink_metadata().is_ok()).collect::<Vec<_>>();
        if !paths.is_empty() {
            self.drop_on(paths, x, y, Mods { ctrl: copy, ..Mods::default() });
        }
    }
    /// Where dropped files would go: a folder under the pointer, a sidebar place, a breadcrumb or a tab.
    pub fn drop_target(&self, x: f32, y: f32) -> Option<DropTarget> {
        if let Some(h) = self.hit_at(x, y) {
            if h == "trash" {
                return Some(DropTarget::Trash);
            }
            for prefix in ["place:", "crumb:", "pin:"] {
                if let Some(p) = h.strip_prefix(prefix) {
                    return Some(DropTarget::Folder(PathBuf::from(p)));
                }
            }
            if let Some(d) = h.strip_prefix("drive:") {
                return self.drives.iter().find(|x| x.device == d).and_then(|x| x.mounted.clone()).map(DropTarget::Folder);
            }
            if let Some(k) = h.strip_prefix("tab:").and_then(|k| k.parse::<usize>().ok()) {
                let b = &self.tabs.get(k)?.b;
                return match b.kind {
                    Kind::Trash => Some(DropTarget::Trash),
                    _ => Some(DropTarget::Folder(b.dir.clone())),
                };
            }
        }
        if let Some(i) = self.index_at(x, y) {
            let e = self.b().visible().get(i).map(|e| (*e).clone())?;
            if e.is_dir && self.b().kind != Kind::Trash {
                return Some(DropTarget::Folder(e.path));
            }
        }
        if self.list_rect().contains(x, y) {
            return match self.b().kind {
                Kind::Trash => Some(DropTarget::Trash),
                Kind::Folder => Some(DropTarget::Folder(self.b().dir.clone())),
                Kind::Search(_) => None,
            };
        }
        None
    }
    fn drop_on(&mut self, paths: Vec<PathBuf>, x: f32, y: f32, m: Mods) {
        match self.drop_target(x, y) {
            Some(DropTarget::Trash) => self.trash_paths(paths),
            Some(DropTarget::Folder(d)) => {
                // dropping onto itself or where it already is does nothing
                let moving: Vec<PathBuf> = paths.into_iter().filter(|p| p != &d && (m.ctrl || p.parent() != Some(&d))).collect();
                if !moving.is_empty() {
                    self.transfer(moving, d, !m.ctrl);
                }
            }
            None => {}
        }
    }
    /// Right button: choose what is under the pointer and open its menu.
    pub fn right_click(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
        self.menu = None;
        self.picker = None;
        self.drag = None;
        if self.dialog.is_some() {
            return;
        }
        self.focus = Focus::List;
        if let Some(h) = self.hit_at(x, y) {
            return self.control_menu(&h, x, y);
        }
        if !self.list_rect().contains(x, y) {
            return;
        }
        match self.index_at(x, y) {
            Some(i) => {
                if !self.b().visible().get(i).is_some_and(|e| self.b().selected.contains(&e.path)) {
                    self.b_mut().select(i);
                } else {
                    self.b_mut().sel = i;
                }
                self.last_click = None;
                self.open_item_menu(x, y);
            }
            None => {
                self.b_mut().select_none();
                self.open_space_menu(x, y);
            }
        }
    }
    /// Middle button: a folder opens in a new tab; a tab closes.
    pub fn middle_click(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
        if self.dialog.is_some() || self.menu.is_some() {
            return;
        }
        match self.hit_at(x, y) {
            Some(h) => {
                if let Some(k) = h.strip_prefix("tab:").and_then(|k| k.parse().ok()) {
                    self.close_tab(k);
                } else if let Some(p) = h.strip_prefix("crumb:").or_else(|| h.strip_prefix("place:")).or_else(|| h.strip_prefix("pin:")) {
                    let p = PathBuf::from(p);
                    self.new_tab(p);
                }
            }
            None => {
                if let Some(p) = self.index_at(x, y).and_then(|i| self.b().visible().get(i).filter(|e| e.is_dir).map(|e| e.path.clone())) {
                    let at = self.tab;
                    self.new_tab(p);
                    // opened behind: you stay where you are
                    self.tab = at;
                }
            }
        }
    }
    /// The menu of the selected row (the Menu key, Shift+F10).
    pub fn menu_for_selection(&mut self) {
        if self.b().selected.is_empty() {
            let l = self.list_rect();
            return self.open_space_menu(l.x + 40.0, l.y + 20.0);
        }
        let r = self.row_rect(self.b().sel);
        self.open_item_menu(r.x + 60.0, r.bottom());
    }
    /// A named control was pressed.
    fn control(&mut self, h: &str, m: Mods) {
        if h.starts_with("choose-") {
            return self.choose_control(h);
        }
        match h {
            "back" => self.run(Cmd::Back),
            "forward" => self.run(Cmd::Forward),
            "up" => self.run(Cmd::Up),
            "address" => {
                if self.focus != Focus::Address {
                    self.focus_address();
                }
            }
            "search" => {
                self.focus = Focus::Search;
                if self.search_text.text.is_empty() && !self.b().filter.is_empty() {
                    let f = self.b().filter.clone();
                    // the words as they were drawn: the press that follows lands where it was aimed
                    self.search_text.text = f;
                }
            }
            "search clear" => {
                self.search_text.set("");
                self.b_mut().set_filter("");
                if matches!(self.b().kind, Kind::Search(_)) {
                    let d = self.b().dir.clone();
                    self.navigate(d);
                }
            }
            "newtab" => self.run(Cmd::NewTab),
            "trash" => self.open_location(self.home.clone(), Kind::Trash),
            "trash empty" => self.run(Cmd::EmptyTrash),
            _ => {
                if let Some(p) = h.strip_prefix("crumb:").or_else(|| h.strip_prefix("place:")).or_else(|| h.strip_prefix("pin:")) {
                    let p = PathBuf::from(p);
                    if m.ctrl { self.new_tab(p) } else { self.navigate(p) }
                } else if let Some(k) = h.strip_prefix("tabclose:").and_then(|k| k.parse().ok()) {
                    self.close_tab(k);
                } else if let Some(k) = h.strip_prefix("tab:").and_then(|k| k.parse::<usize>().ok()) {
                    self.tab = k.min(self.tabs.len() - 1);
                    self.focus = Focus::List;
                } else if let Some(k) = h.strip_prefix("stop job:").and_then(|k| k.parse::<usize>().ok()) {
                    if let Some(j) = self.jobs.get(k) {
                        j.job.cancel();
                    }
                } else if let Some(d) = h.strip_prefix("eject:") {
                    self.run(Cmd::Eject(d.to_string()));
                } else if let Some(d) = h.strip_prefix("drive:") {
                    self.open_drive(d, m.ctrl);
                } else if let Some(c) = h.strip_prefix("col:") {
                    let key = match c {
                        "Size" => SortKey::Size,
                        "Type" => SortKey::Type,
                        "Modified" => SortKey::Modified,
                        _ => SortKey::Name,
                    };
                    self.run(Cmd::SortBy(key));
                } else if let Some(c) = h.strip_prefix("cmd:") {
                    self.command_bar(c);
                }
            }
        }
    }
    /// Open a drive, mounting it first if needed.
    pub fn open_drive(&mut self, device: &str, new_tab: bool) {
        let Some(d) = self.drives.iter().find(|d| d.device == device).cloned() else { return };
        match d.mounted.clone() {
            Some(p) => {
                if new_tab { self.new_tab(p) } else { self.navigate(p) }
            }
            None => self.drive_work(format!("Opening {}…", d.label), move || {
                let result = drives::mount(&d).map(Some);
                DriveDone { drive: d, new_tab, eject: false, result }
            }),
        }
    }
    /// Unmount a drive, or eject a removable one.
    pub(crate) fn remove_drive(&mut self, device: &str) {
        let Some(d) = self.drives.iter().find(|d| d.device == device).cloned() else { return };
        // leave the drive first, so it is not kept busy by this window
        if let Some(m) = &d.mounted {
            let home = self.home.clone();
            for t in self.tabs.iter_mut() {
                if t.b.dir.starts_with(m) {
                    t.stop_search();
                    t.b.go(home.clone());
                    t.scroll = 0.0;
                }
            }
        }
        self.drive_work(format!("Removing {}…", d.label), move || {
            let eject = d.removable;
            let result = if eject { drives::eject(&d) } else { drives::unmount(&d) }.map(|()| None);
            DriveDone { drive: d, new_tab: false, eject, result }
        });
    }
    fn drive_work(&mut self, what: String, work: impl FnOnce() -> DriveDone + Send + 'static) {
        if self.drive_task.is_some() {
            self.status = Some("Still busy with a drive".into());
            return;
        }
        self.status = Some(what);
        if self.synchronous {
            let done = work();
            return self.drive_done(done);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.drive_task = Some(rx);
    }
    fn drive_done(&mut self, done: DriveDone) {
        let DriveDone { drive, new_tab, eject, result } = done;
        let known = self.drives.iter_mut().find(|x| x.device == drive.device);
        match result {
            Ok(Some(p)) => {
                if let Some(x) = known {
                    x.mounted = Some(p.clone());
                }
                if new_tab { self.new_tab(p) } else { self.navigate(p) }
                self.status = None;
            }
            Ok(None) => {
                if let Some(x) = known {
                    x.mounted = None;
                }
                self.status = Some(if eject { format!("{} can be removed now", drive.label) } else { format!("{} is unmounted", drive.label) });
            }
            Err(e) => self.status = Some(format!("Could not {} {}: {e}", if drive.mounted.is_none() { "open" } else { "remove" }, drive.label)),
        }
    }
    pub fn pin(&mut self, p: PathBuf) {
        if !self.pins.contains(&p) && !self.places.iter().any(|x| x.path == p) {
            self.pins.push(p);
            save_pins(&self.pins);
        }
    }
    pub fn unpin(&mut self, p: &Path) {
        self.pins.retain(|x| x != p);
        save_pins(&self.pins);
    }
    /// Show these files (used when another program asks to reveal downloads).
    pub fn reveal(&mut self, paths: &[PathBuf]) {
        let Some(first) = paths.first() else { return };
        let Some(dir) = first.parent() else { return };
        self.navigate(dir.to_path_buf());
        if paths.iter().any(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))) && !self.b().show_hidden {
            self.b_mut().toggle_hidden();
        }
        let list: Vec<PathBuf> = paths.to_vec();
        self.b_mut().select_paths(&list);
        self.ensure_visible();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DropTarget {
    Folder(PathBuf),
    Trash,
}

fn pins_path() -> PathBuf {
    glass_ui::settings::config_dir().join("files-pins.txt")
}
fn load_pins() -> Vec<PathBuf> {
    std::fs::read_to_string(pins_path()).unwrap_or_default().lines().filter(|l| l.starts_with('/')).map(PathBuf::from).filter(|p| p.is_dir()).collect()
}
fn save_pins(pins: &[PathBuf]) {
    let p = pins_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, pins.iter().map(|x| format!("{}\n", x.display())).collect::<String>());
}

/// Walk below `root` (not following links, skipping other file systems like /proc) reporting names that contain
/// `query`, in batches, until `stop` or `limit` results.
fn search(root: &Path, query: &str, hidden: bool, stop: &AtomicBool, send: &mut dyn FnMut(Vec<Entry>) -> bool) {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    let (mut batch, mut found, mut last) = (vec![], 0usize, Instant::now());
    while let Some(dir) = queue.pop_front() {
        if stop.load(Ordering::Relaxed) || found >= 5000 {
            break;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let lower = name.to_lowercase();
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            let path = e.path();
            if words.iter().all(|w| lower.contains(w)) {
                if let Some(entry) = entry(path.clone(), name) {
                    batch.push(entry);
                    found += 1;
                }
            }
            if is_dir && !(dir == Path::new("/") && ["proc", "sys", "dev", "run"].iter().any(|s| path.ends_with(s))) {
                queue.push_back(path);
            }
        }
        if !batch.is_empty() && (batch.len() >= 100 || last.elapsed().as_millis() > 120) {
            last = Instant::now();
            if !send(std::mem::take(&mut batch)) {
                return;
            }
        }
    }
    if !batch.is_empty() {
        send(batch);
    }
}
