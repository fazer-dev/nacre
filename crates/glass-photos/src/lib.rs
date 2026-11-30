//! Photos (the library of your pictures) and the Image Viewer, as one view model that can be tested without a window.
pub mod decode;

use decode::Picture;
use glass_ui::{Canvas, Rect, Tokens};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use tiny_skia::Pixmap;

pub const BAR_H: f32 = 52.0;
const SIDE_W: f32 = 180.0;
const TILE: f32 = 150.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
    Escape,
    Backspace,
    Space,
    Char(char),
    F5,
}

/// Something only the window can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Fullscreen(bool),
    Close,
    /// Open the print window for this picture.
    Print(PathBuf),
}

type Slot = Arc<Mutex<Option<Result<Picture, String>>>>;

pub struct Viewer {
    /// The pictures of the folder, for previous / next.
    pub files: Vec<PathBuf>,
    pub index: usize,
    pub picture: Option<Result<Picture, String>>,
    loading: Option<Slot>,
    /// 1.0 = one picture pixel per screen pixel; None = fit the window.
    pub zoom: Option<f32>,
    pan: (f32, f32),
    /// Quarter turns clockwise.
    pub turns: u8,
    pub frame: usize,
    pub playing: bool,
    frame_ms: f32,
    pub info: bool,
    /// The frame as drawn, at the size it was prepared for.
    cache: HashMap<(usize, u8, u32, u32), Arc<Pixmap>>,
}

pub struct Library {
    /// Folders offered in the sidebar: (name, path).
    pub places: Vec<(String, PathBuf)>,
    pub place: usize,
    pub folder: PathBuf,
    pub folders: Vec<PathBuf>,
    pub pictures: Vec<PathBuf>,
    pub selected: usize,
    scroll: f32,
    thumbs: HashMap<PathBuf, Option<Arc<Pixmap>>>,
    worker: Option<Worker>,
}

/// Prepares thumbnails away from the interface; only a few are asked for at a time, so what is on screen comes first.
struct Worker {
    ask: Sender<(PathBuf, u32)>,
    done: Receiver<(PathBuf, Option<Pixmap>)>,
    pending: HashSet<PathBuf>,
}
/// Thumbnails held in memory at most.
const THUMBS_KEPT: usize = 1500;
const IN_FLIGHT: usize = 4;
impl Worker {
    fn start() -> Worker {
        let (ask, jobs) = std::sync::mpsc::channel::<(PathBuf, u32)>();
        let (out, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (p, side) in jobs {
                let t = decode::thumbnail(&p, side);
                if out.send((p, t)).is_err() {
                    break;
                }
            }
        });
        Worker { ask, done, pending: HashSet::new() }
    }
}

pub struct Photos {
    pub tokens: Tokens,
    pub w: f32,
    pub h: f32,
    pub mx: f32,
    pub my: f32,
    pub library: Option<Library>,
    pub viewer: Option<Viewer>,
    pub fullscreen: bool,
    pub requests: Vec<Request>,
    drag: Option<(f32, f32, f32, f32)>,
    /// Where the mouse's "forward" button leads after "back": a picture or a folder.
    ahead: Option<PathBuf>,
    /// Named controls drawn last frame.
    pub hits: Vec<(String, Rect)>,
    /// Decode on the calling thread (tests).
    pub synchronous: bool,
    last_click: (f64, f32, f32),
}

/// The pictures directly inside a folder, by name.
pub fn pictures_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) && p.is_file() && decode::is_picture(p)).collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}
fn folders_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}
/// The folders the library starts from (those that exist).
pub fn default_places(home: &Path) -> Vec<(String, PathBuf)> {
    ["Pictures", "Downloads", "Desktop", "Documents", "Videos"].iter().map(|n| (n.to_string(), home.join(n))).filter(|(_, p)| p.is_dir()).chain(std::iter::once(("Home".to_string(), home.to_path_buf()))).collect()
}

impl Library {
    pub fn new(places: Vec<(String, PathBuf)>) -> Library {
        let folder = places.first().map(|p| p.1.clone()).unwrap_or_else(|| PathBuf::from("/"));
        let mut l = Library { places, place: 0, folder: folder.clone(), folders: vec![], pictures: vec![], selected: 0, scroll: 0.0, thumbs: HashMap::new(), worker: None };
        l.open(folder);
        l
    }
    pub fn open(&mut self, folder: PathBuf) {
        self.folders = folders_in(&folder);
        self.pictures = pictures_in(&folder);
        self.folder = folder;
        self.selected = 0;
        self.scroll = 0.0;
    }
    fn count(&self) -> usize {
        self.folders.len() + self.pictures.len()
    }
}

impl Photos {
    pub fn library(tokens: Tokens, places: Vec<(String, PathBuf)>) -> Photos {
        Photos { tokens, w: 960.0, h: 640.0, mx: -1.0, my: -1.0, library: Some(Library::new(places)), viewer: None, fullscreen: false, requests: vec![], drag: None, ahead: None, hits: vec![], synchronous: false, last_click: (-1e9, 0.0, 0.0) }
    }
    /// The viewer on one file (the other pictures of its folder are reachable with the arrows).
    pub fn viewer(tokens: Tokens, file: &Path, synchronous: bool) -> Photos {
        let mut p = Photos { tokens, w: 960.0, h: 640.0, mx: -1.0, my: -1.0, library: None, viewer: None, fullscreen: false, requests: vec![], drag: None, ahead: None, hits: vec![], synchronous, last_click: (-1e9, 0.0, 0.0) };
        p.show(file);
        p
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        self.w = w;
        self.h = h;
    }
    pub fn hit(&self, label: &str) -> Option<Rect> {
        self.hits.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }
    pub fn title(&self) -> String {
        match &self.viewer {
            Some(v) => format!("{} — Image Viewer", v.files.get(v.index).and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            None => match &self.library {
                Some(l) => format!("Photos — {}", l.folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into())),
                None => "Photos".into(),
            },
        }
    }
    pub fn show(&mut self, file: &Path) {
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut files = pictures_in(&dir);
        let index = match files.iter().position(|f| f == file) {
            Some(i) => i,
            None => {
                files.insert(0, file.to_path_buf());
                0
            }
        };
        self.viewer = Some(Viewer { files, index, picture: None, loading: None, zoom: None, pan: (0.0, 0.0), turns: 0, frame: 0, playing: true, frame_ms: 0.0, info: false, cache: HashMap::new() });
        self.load();
    }
    fn load(&mut self) {
        let sync = self.synchronous;
        let Some(v) = self.viewer.as_mut() else { return };
        (v.picture, v.loading, v.zoom, v.pan, v.turns, v.frame, v.playing, v.frame_ms) = (None, None, None, (0.0, 0.0), 0, 0, true, 0.0);
        v.cache.clear();
        let Some(file) = v.files.get(v.index).cloned() else { return };
        if sync {
            v.picture = Some(decode::decode(&file));
        } else {
            let slot: Slot = Default::default();
            let s2 = slot.clone();
            std::thread::spawn(move || {
                let r = decode::decode(&file);
                *s2.lock().unwrap() = Some(r);
            });
            v.loading = Some(slot);
        }
    }
    pub fn step(&mut self, by: isize) {
        let Some(v) = self.viewer.as_mut() else { return };
        let n = v.files.len() as isize;
        if n < 2 {
            return;
        }
        v.index = ((v.index as isize + by).rem_euclid(n)) as usize;
        self.load();
    }
    /// Advance time: finish loading, play the animation. Returns how soon to be called again (None: nothing is moving).
    pub fn tick(&mut self, dt_ms: f32) -> Option<f32> {
        let v = self.viewer.as_mut()?;
        if let Some(slot) = &v.loading {
            match slot.lock().unwrap().take() {
                Some(r) => v.picture = Some(r),
                None => return Some(30.0),
            }
        }
        if v.picture.is_some() {
            v.loading = None;
        }
        let Some(Ok(p)) = &v.picture else { return None };
        if !p.animated() || !v.playing {
            return None;
        }
        v.frame_ms += dt_ms;
        let mut guard = 0;
        while v.frame_ms >= p.frames[v.frame].delay_ms as f32 && guard < p.frames.len() {
            v.frame_ms -= p.frames[v.frame].delay_ms as f32;
            v.frame = (v.frame + 1) % p.frames.len();
            guard += 1;
        }
        Some((p.frames[v.frame].delay_ms as f32 - v.frame_ms).max(5.0))
    }
    /// The picture's size on screen at zoom 1, after turning.
    fn natural(v: &Viewer) -> Option<(f32, f32)> {
        let Some(Ok(p)) = &v.picture else { return None };
        let (w, h) = (p.width as f32, p.height as f32);
        Some(if v.turns % 2 == 1 { (h, w) } else { (w, h) })
    }
    fn stage(&self) -> Rect {
        if self.fullscreen { Rect::new(0.0, 0.0, self.w, self.h) } else { Rect::new(0.0, BAR_H, self.w, (self.h - BAR_H).max(1.0)) }
    }
    /// The zoom in effect (fitting never enlarges small pictures).
    pub fn zoom(&self) -> f32 {
        let st = self.stage();
        match &self.viewer {
            Some(v) => v.zoom.unwrap_or_else(|| Self::natural(v).map(|(w, h)| (st.w / w).min(st.h / h).min(1.0)).unwrap_or(1.0)),
            None => 1.0,
        }
    }
    /// Zoom by `factor`, keeping the picture point under (x, y) where it is.
    pub fn zoom_by(&mut self, factor: f32, x: f32, y: f32) {
        let old = self.zoom();
        let st = self.stage();
        let Some(v) = self.viewer.as_mut() else { return };
        let new = (old * factor).clamp(0.02, 32.0);
        let (cx, cy) = (st.x + st.w / 2.0 + v.pan.0, st.y + st.h / 2.0 + v.pan.1);
        v.pan.0 += (x - cx) * (1.0 - new / old);
        v.pan.1 += (y - cy) * (1.0 - new / old);
        v.zoom = Some(new);
        self.clamp_pan();
    }
    fn clamp_pan(&mut self) {
        let z = self.zoom();
        let st = self.stage();
        let Some(v) = self.viewer.as_mut() else { return };
        let Some((w, h)) = Self::natural(v) else { return };
        let (mx, my) = (((w * z - st.w) / 2.0).max(0.0), ((h * z - st.h) / 2.0).max(0.0));
        v.pan = (v.pan.0.clamp(-mx, mx), v.pan.1.clamp(-my, my));
    }
    pub fn pan(&self) -> (f32, f32) {
        self.viewer.as_ref().map(|v| v.pan).unwrap_or_default()
    }
    pub fn actual_size(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.zoom = Some(1.0);
            v.pan = (0.0, 0.0);
        }
    }
    pub fn fit(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.zoom = None;
            v.pan = (0.0, 0.0);
        }
    }
    pub fn rotate(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.turns = (v.turns + 1) % 4;
            v.pan = (0.0, 0.0);
        }
    }
    pub fn toggle_play(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.playing = !v.playing;
        }
    }
    pub fn step_frame(&mut self, by: isize) {
        if let Some(v) = self.viewer.as_mut() {
            if let Some(Ok(p)) = &v.picture {
                v.playing = false;
                v.frame = (v.frame as isize + by).rem_euclid(p.frames.len() as isize) as usize;
                v.frame_ms = 0.0;
            }
        }
    }
    pub fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        self.requests.push(Request::Fullscreen(on));
        self.fit();
    }
    fn back_to_library(&mut self) {
        if self.library.is_some() {
            self.viewer = None;
        } else {
            self.requests.push(Request::Close);
        }
    }

    // ------------------------------------------------------------------ input
    pub fn key(&mut self, k: Key) {
        if self.viewer.is_some() {
            let animated = matches!(self.viewer.as_ref().and_then(|v| v.picture.as_ref()), Some(Ok(p)) if p.animated());
            let (cx, cy) = (self.w / 2.0, self.h / 2.0);
            match k {
                Key::Left => self.step(-1),
                Key::Right => self.step(1),
                Key::Space if animated => self.toggle_play(),
                Key::Space => self.step(1),
                Key::Char(',') => self.step_frame(-1),
                Key::Char('.') => self.step_frame(1),
                Key::Char('+') | Key::Char('=') => self.zoom_by(1.25, cx, cy),
                Key::Char('-') => self.zoom_by(0.8, cx, cy),
                Key::Char('0') => self.fit(),
                Key::Char('1') => self.actual_size(),
                Key::Char('r') | Key::Char('R') => self.rotate(),
                Key::Char('i') | Key::Char('I') => {
                    if let Some(v) = self.viewer.as_mut() {
                        v.info = !v.info;
                    }
                }
                Key::Char('p') | Key::Char('P') => {
                    if let Some(file) = self.viewer.as_ref().and_then(|v| v.files.get(v.index)).cloned() {
                        self.requests.push(Request::Print(file));
                    }
                }
                Key::Char('f') | Key::Char('F') => self.set_fullscreen(!self.fullscreen),
                Key::Escape if self.fullscreen => self.set_fullscreen(false),
                Key::Escape | Key::Backspace => self.back_to_library(),
                Key::F5 => self.load(),
                _ => {}
            }
            return;
        }
        let cols = self.columns();
        let Some(l) = self.library.as_mut() else { return };
        let n = l.count();
        match k {
            Key::Right if n > 0 => l.selected = (l.selected + 1).min(n - 1),
            Key::Left => l.selected = l.selected.saturating_sub(1),
            Key::Down if n > 0 => l.selected = (l.selected + cols).min(n - 1),
            Key::Up => l.selected = l.selected.saturating_sub(cols),
            Key::Home => l.selected = 0,
            Key::End => l.selected = n.saturating_sub(1),
            Key::Enter => {
                let i = l.selected;
                return self.activate(i);
            }
            Key::Backspace => {
                let root = &l.places[l.place].1;
                if &l.folder != root {
                    if let Some(up) = l.folder.parent().map(Path::to_path_buf) {
                        l.open(up);
                    }
                }
            }
            Key::F5 => {
                let f = l.folder.clone();
                l.thumbs.clear();
                l.open(f);
            }
            _ => return,
        }
        self.reveal_selected();
    }
    fn activate(&mut self, i: usize) {
        let Some(l) = self.library.as_mut() else { return };
        if i < l.folders.len() {
            let f = l.folders[i].clone();
            l.open(f);
        } else if let Some(p) = l.pictures.get(i - l.folders.len()).cloned() {
            self.show(&p);
        }
    }
    pub fn wheel(&mut self, lines: f32) {
        if self.viewer.is_some() {
            let (x, y) = (self.mx, self.my);
            self.zoom_by(1.12f32.powf(-lines), x, y);
        } else if let Some(l) = self.library.as_mut() {
            l.scroll += lines * 60.0;
        }
    }
    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.mx = x;
        self.my = y;
        if let Some((sx, sy, px, py)) = self.drag {
            if let Some(v) = self.viewer.as_mut() {
                v.pan = (px + x - sx, py + y - sy);
            }
            self.clamp_pan();
        }
    }
    /// The mouse's back and forward buttons: out of a picture and up the folders, and back again.
    pub fn side_button(&mut self, forward: bool) {
        if self.viewer.is_some() {
            return match (forward, self.library.is_some()) {
                (false, true) => {
                    self.ahead = self.viewer.as_ref().and_then(|v| v.files.get(v.index).cloned());
                    self.back_to_library()
                }
                (false, false) => self.step(-1),
                (true, _) => self.step(1),
            };
        }
        if forward {
            let Some(p) = self.ahead.take() else { return };
            if p.is_dir() {
                if let Some(l) = self.library.as_mut() {
                    l.open(p);
                }
            } else {
                self.show(&p);
            }
        } else if let Some(l) = self.library.as_mut() {
            if l.folder != l.places[l.place].1 {
                if let Some(up) = l.folder.parent().map(Path::to_path_buf) {
                    self.ahead = Some(l.folder.clone());
                    l.open(up);
                }
            }
        }
    }
    pub fn mouse_up(&mut self) {
        self.drag = None;
    }
    pub fn click(&mut self, x: f32, y: f32, now_ms: f64) {
        self.mx = x;
        self.my = y;
        let double = now_ms - self.last_click.0 < 400.0 && (x - self.last_click.1).abs() < 6.0 && (y - self.last_click.2).abs() < 6.0;
        self.last_click = if double { (-1e9, x, y) } else { (now_ms, x, y) };
        let hit = self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(l, _)| l.clone());
        if self.viewer.is_some() {
            match hit.as_deref() {
                Some("back") => self.back_to_library(),
                Some("previous") => self.step(-1),
                Some("next") => self.step(1),
                Some("zoom out") => self.zoom_by(0.8, self.w / 2.0, self.h / 2.0),
                Some("zoom in") => self.zoom_by(1.25, self.w / 2.0, self.h / 2.0),
                Some("fit") => {
                    if self.viewer.as_ref().is_some_and(|v| v.zoom.is_none()) { self.actual_size() } else { self.fit() }
                }
                Some("rotate") => self.rotate(),
                Some("info") => {
                    if let Some(v) = self.viewer.as_mut() {
                        v.info = !v.info;
                    }
                }
                Some("fullscreen") => self.set_fullscreen(!self.fullscreen),
                Some("play") => self.toggle_play(),
                _ if self.stage().contains(x, y) => {
                    if double {
                        if self.viewer.as_ref().is_some_and(|v| v.zoom.is_none()) { self.actual_size() } else { self.fit() }
                    } else {
                        let p = self.pan();
                        self.drag = Some((x, y, p.0, p.1));
                    }
                }
                _ => {}
            }
            return;
        }
        let Some(hit) = hit else { return };
        let Some(l) = self.library.as_mut() else { return };
        if let Some(k) = hit.strip_prefix("place:").and_then(|k| k.parse::<usize>().ok()) {
            l.place = k;
            let p = l.places[k].1.clone();
            l.open(p);
        } else if hit == "up" {
            if let Some(up) = l.folder.parent().map(Path::to_path_buf) {
                l.open(up);
            }
        } else if let Some(i) = hit.strip_prefix("tile:").and_then(|k| k.parse::<usize>().ok()) {
            l.selected = i;
            self.activate(i);
        }
    }

    // ------------------------------------------------------------------ drawing
    fn side_w(&self) -> f32 {
        if self.w < 560.0 { 0.0 } else { SIDE_W }
    }
    fn grid(&self) -> Rect {
        Rect::new(self.side_w(), BAR_H, (self.w - self.side_w()).max(1.0), (self.h - BAR_H).max(1.0))
    }
    fn columns(&self) -> usize {
        ((self.grid().w - 20.0) / (TILE + 12.0)).floor().max(1.0) as usize
    }
    fn reveal_selected(&mut self) {
        let (cols, g) = (self.columns(), self.grid());
        if let Some(l) = self.library.as_mut() {
            let row = (l.selected / cols) as f32 * (TILE + 12.0);
            if row < l.scroll {
                l.scroll = row;
            } else if row + TILE + 24.0 > l.scroll + g.h {
                l.scroll = row + TILE + 24.0 - g.h;
            }
        }
    }
    fn button(&mut self, c: &mut Canvas, r: Rect, label: &str, text: &str, on: bool) {
        c.cursor_area(r, "pointer");
        let t = self.tokens.clone();
        let hov = r.contains(self.mx, self.my);
        c.fill_rrect(r, 9.0, if on { [t.accent[0], t.accent[1], t.accent[2], 200] } else if hov { t.control_hover } else { t.control_fill });
        let w = c.text_width(text, 13.0, true);
        c.text(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + 4.5, text, 13.0, true, if on { [255, 255, 255, 255] } else { t.text });
        self.hits.push((label.to_string(), r));
    }
    /// Draw everything. Returns true when something is still being prepared and another frame is wanted.
    pub fn render(&mut self, c: &mut Canvas) -> bool {
        let t = self.tokens.clone();
        let (w, h) = (self.w, self.h);
        let panel = if self.fullscreen {
            [0, 0, 0, 255]
        } else if t.high_contrast {
            if t.dark { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        } else if t.opaque {
            t.opaque_surface
        } else {
            [0, 0, 0, 0]
        };
        c.clear();
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, panel);
        self.hits.clear();
        if self.viewer.is_some() { self.render_viewer(c) } else { self.render_library(c) }
    }
    fn render_viewer(&mut self, c: &mut Canvas) -> bool {
        let t = self.tokens.clone();
        let st = self.stage();
        let z = self.zoom();
        let v = self.viewer.as_mut().unwrap();
        let mut waiting = false;
        c.push_clip(st);
        match v.picture.clone() {
            None => {
                waiting = true;
                let s = "Opening…";
                let tw = c.text_width(s, 15.0, false);
                c.text(st.x + (st.w - tw) / 2.0, st.y + st.h / 2.0, s, 15.0, false, t.text_dim);
            }
            Some(Err(e)) => {
                let s = c.ellipsize(&e, 15.0, false, st.w - 40.0);
                let tw = c.text_width(&s, 15.0, false);
                c.text(st.x + (st.w - tw) / 2.0, st.y + st.h / 2.0, &s, 15.0, false, t.text);
            }
            Some(Ok(p)) => {
                let frame = v.frame.min(p.frames.len() - 1);
                let src = p.frames[frame].pixels.clone();
                // the frame turned as asked
                let turned = if v.turns == 0 {
                    src.clone()
                } else {
                    v.cache.entry((frame, v.turns, 0, 0)).or_insert_with(|| Arc::new(turn(&src, v.turns))).clone()
                };
                let (nw, nh) = if v.turns % 2 == 1 { (p.height as f32, p.width as f32) } else { (p.width as f32, p.height as f32) };
                let (dw, dh) = ((nw * z).max(1.0), (nh * z).max(1.0));
                let (x, y) = ((st.x + (st.w - dw) / 2.0 + v.pan.0).round(), (st.y + (st.h - dh) / 2.0 + v.pan.1).round());
                // see-through parts show on a quiet checkerboard
                let shown = Rect::new(x.max(st.x), y.max(st.y), (x + dw).min(st.right()) - x.max(st.x), (y + dh).min(st.bottom()) - y.max(st.y));
                if transparent(&turned) && shown.w > 0.0 && shown.h > 0.0 {
                    checker(c, shown);
                }
                let k = dw / turned.width() as f32;
                if k < 0.999 {
                    // shrunk by area averaging (sharp edges stay smooth), prepared once per size
                    let key = (frame, v.turns, dw.round() as u32, dh.round() as u32);
                    if v.cache.len() > 400 {
                        v.cache.clear();
                    }
                    let pm = v.cache.entry(key).or_insert_with(|| Arc::new(glass_ui::wallpaper::render_crop(&turned, key.2.max(1), key.3.max(1), Default::default()))).clone();
                    c.draw_image_k(x, y, &pm, 1.0, 0.0);
                } else {
                    c.draw_image_k(x, y, &turned, k, 0.0);
                }
            }
        }
        c.pop_clip();
        if self.fullscreen {
            return waiting;
        }
        // ---- the toolbar
        let (can_step, animated, playing, info, fit) = {
            let v = self.viewer.as_ref().unwrap();
            (v.files.len() > 1, matches!(&v.picture, Some(Ok(p)) if p.animated()), v.playing, v.info, v.zoom.is_none())
        };
        let has_library = self.library.is_some();
        let mut x = 10.0;
        if has_library {
            self.button(c, Rect::new(x, 10.0, 74.0, 32.0), "back", "‹ Library", false);
            x += 82.0;
        }
        if can_step {
            self.button(c, Rect::new(x, 10.0, 34.0, 32.0), "previous", "‹", false);
            self.button(c, Rect::new(x + 38.0, 10.0, 34.0, 32.0), "next", "›", false);
            x += 82.0;
        }
        if animated {
            self.button(c, Rect::new(x, 10.0, 62.0, 32.0), "play", if playing { "Pause" } else { "Play" }, false);
        }
        let mut right = self.w - 10.0;
        for (label, text, bw, on) in [("fullscreen", "Full screen", 96.0, false), ("info", "Info", 52.0, info), ("rotate", "Rotate", 66.0, false), ("zoom in", "+", 34.0, false), ("fit", if fit { "1:1" } else { "Fit" }, 46.0, false), ("zoom out", "−", 34.0, false)] {
            right -= bw;
            self.button(c, Rect::new(right, 10.0, bw, 32.0), label, text, on);
            right -= 4.0;
        }
        let v = self.viewer.as_ref().unwrap();
        let status = match &v.picture {
            Some(Ok(p)) => {
                let mut s = format!("{:.0}%", z * 100.0);
                if p.animated() {
                    s += &format!(" · frame {} of {}", v.frame + 1, p.frames.len());
                }
                if v.files.len() > 1 {
                    s += &format!(" · {} / {}", v.index + 1, v.files.len());
                }
                s
            }
            _ => String::new(),
        };
        let from = x + if animated { 74.0 } else { 6.0 };
        let sw = c.text_width(&status, 12.0, false);
        if from + sw + 8.0 < right {
            c.text(from + (right - from - sw) / 2.0, 31.0, &status, 12.0, false, t.text_dim);
        }
        if info {
            if let Some(Ok(p)) = &v.picture {
                let file = v.files[v.index].clone();
                let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
                let mut lines = vec![
                    ("Name", file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
                    ("Size", format!("{} × {} pixels", p.width, p.height)),
                    ("Type", p.format.clone()),
                    ("File", if size > 1_000_000 { format!("{:.1} MB", size as f64 / 1e6) } else { format!("{:.1} KB", size as f64 / 1e3) }),
                    ("Folder", file.parent().map(|d| d.display().to_string()).unwrap_or_default()),
                ];
                if p.animated() {
                    lines.push(("Animation", format!("{} frames, {:.1} s", p.frames.len(), p.frames.iter().map(|f| f.delay_ms as f32).sum::<f32>() / 1000.0)));
                }
                if let Some(n) = &p.note {
                    lines.push(("Note", n.clone()));
                }
                let r = Rect::new(self.w - 320.0, BAR_H + 10.0, 310.0, lines.len() as f32 * 38.0 + 16.0);
                c.fill_rrect(r, 14.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 235] } else { [250, 250, 253, 240] });
                for (i, (k, val)) in lines.iter().enumerate() {
                    let y = r.y + 22.0 + i as f32 * 38.0;
                    c.text(r.x + 16.0, y, k, 11.0, false, t.text_dim);
                    let val = c.ellipsize(val, 13.0, true, r.w - 32.0);
                    c.text(r.x + 16.0, y + 17.0, &val, 13.0, true, t.text);
                }
            }
        }
        waiting
    }
    fn render_library(&mut self, c: &mut Canvas) -> bool {
        let t = self.tokens.clone();
        let sw = self.side_w();
        let g = self.grid();
        let cols = self.columns();
        let Some(l) = self.library.as_ref() else { return false };
        let (places, place, folder, folders, pictures, selected) = (l.places.clone(), l.place, l.folder.clone(), l.folders.clone(), l.pictures.clone(), l.selected);
        // sidebar
        if sw > 0.0 {
            c.fill_rrect(Rect::new(sw - 1.0, 0.0, 1.0, self.h), 0.0, t.wash(26));
            c.text(18.0, 32.0, "Photos", 17.0, true, t.text);
            for (k, (name, path)) in places.iter().enumerate() {
                let r = Rect::new(10.0, BAR_H + 6.0 + k as f32 * 36.0, sw - 20.0, 32.0);
                let here = k == place && folder.starts_with(path);
                if here {
                    c.fill_rrect(r, 9.0, [t.accent[0], t.accent[1], t.accent[2], 70]);
                } else if r.contains(self.mx, self.my) {
                    c.fill_rrect(r, 9.0, t.wash(22));
                }
                c.text(r.x + 14.0, r.y + 21.0, name, 14.0, here, t.text);
                self.hits.push((format!("place:{k}"), r));
            }
        }
        let at_root = places.get(place).is_some_and(|p| p.1 == folder);
        let mut tx = sw + 16.0;
        if !at_root && folder.parent().is_some() {
            self.button(c, Rect::new(tx, 10.0, 34.0, 32.0), "up", "‹", false);
            tx += 44.0;
        }
        let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
        c.text(tx, 32.0, &name, 16.0, true, t.text);
        let count = format!("{} picture{}", pictures.len(), if pictures.len() == 1 { "" } else { "s" });
        let cw = c.text_width(&count, 12.0, false);
        c.text(self.w - cw - 16.0, 31.0, &count, 12.0, false, t.text_dim);
        // the grid
        let n = folders.len() + pictures.len();
        let rows = n.div_ceil(cols);
        let max = (rows as f32 * (TILE + 12.0) + 12.0 - g.h).max(0.0);
        let scroll = {
            let l = self.library.as_mut().unwrap();
            l.scroll = l.scroll.clamp(0.0, max);
            l.scroll
        };
        c.push_clip(g);
        let mut waiting = false;
        if let Some(l) = self.library.as_mut() {
            if let Some(w) = l.worker.as_mut() {
                while let Ok((p, t)) = w.done.try_recv() {
                    w.pending.remove(&p);
                    l.thumbs.insert(p, t.map(Arc::new));
                }
                // browsing many folders must not keep every picture forever (those on screen are asked for again)
                if l.thumbs.len() > THUMBS_KEPT {
                    l.thumbs.clear();
                }
            }
        }
        let first = (scroll / (TILE + 12.0)).floor() as usize * cols;
        for i in first..n {
            let (col, row) = (i % cols, i / cols);
            let r = Rect::new(g.x + 16.0 + col as f32 * (TILE + 12.0), g.y + 8.0 + row as f32 * (TILE + 12.0) - scroll, TILE, TILE);
            if r.y > g.bottom() {
                break;
            }
            let hov = r.contains(self.mx, self.my) && g.contains(self.mx, self.my);
            c.fill_rrect(r, 12.0, t.wash(if hov { 30 } else { 14 }));
            if i < folders.len() {
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0 - 12.0);
                c.fill_rrect(Rect::new(cx - 34.0, cy - 26.0, 30.0, 14.0), 5.0, [96, 190, 255, 255]);
                c.fill_rrect(Rect::new(cx - 34.0, cy - 18.0, 68.0, 46.0), 8.0, [64, 156, 255, 255]);
                let name = folders[i].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let name = c.ellipsize(&name, 13.0, false, r.w - 16.0);
                let nw = c.text_width(&name, 13.0, false);
                c.text(r.x + (r.w - nw) / 2.0, r.bottom() - 16.0, &name, 13.0, false, t.text);
            } else {
                let p = &pictures[i - folders.len()];
                let known = self.library.as_ref().unwrap().thumbs.get(p).cloned();
                let thumb = match known {
                    Some(t) => t,
                    None if self.synchronous => {
                        let pm = decode::thumbnail(p, (TILE * c.scale()) as u32).map(Arc::new);
                        self.library.as_mut().unwrap().thumbs.insert(p.clone(), pm.clone());
                        pm
                    }
                    None => {
                        waiting = true;
                        let w = self.library.as_mut().unwrap().worker.get_or_insert_with(Worker::start);
                        if w.pending.len() < IN_FLIGHT && !w.pending.contains(p) && w.ask.send((p.clone(), (TILE * c.scale()) as u32)).is_ok() {
                            w.pending.insert(p.clone());
                        }
                        None
                    }
                };
                match thumb {
                    Some(pm) => c.draw_image_k(r.x + 4.0, r.y + 4.0, &pm, (r.w - 8.0) * c.scale() / pm.width() as f32, 9.0),
                    None => {
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let name = c.ellipsize(&name, 12.0, false, r.w - 16.0);
                        c.text(r.x + 8.0, r.y + r.h / 2.0, &name, 12.0, false, t.text_dim);
                    }
                }
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
                    c.fill_rrect(Rect::new(r.x + 10.0, r.y + 10.0, 34.0, 18.0), 6.0, [0, 0, 0, 170]);
                    c.text(r.x + 17.0, r.y + 23.0, "GIF", 11.0, true, [255, 255, 255, 255]);
                }
            }
            if i == selected {
                c.stroke_rrect(r.inset(-1.0), 13.0, 2.5, t.accent);
            }
            self.hits.push((format!("tile:{i}"), r.intersect_or_empty(g)));
        }
        if n == 0 {
            c.text(g.x + 24.0, g.y + 40.0, "No pictures here yet.", 15.0, false, t.text_dim);
        }
        c.pop_clip();
        waiting
    }
}

trait Clip {
    fn intersect_or_empty(self, other: Rect) -> Rect;
}
impl Clip for Rect {
    fn intersect_or_empty(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
}

fn transparent(pm: &Pixmap) -> bool {
    pm.data().chunks_exact(4).step_by(37).any(|p| p[3] < 255)
}
fn checker(c: &mut Canvas, r: Rect) {
    c.fill_rrect(r, 0.0, [150, 152, 160, 255]);
    let s = 12.0;
    let (cols, rows) = ((r.w / s).ceil() as usize, (r.h / s).ceil() as usize);
    for y in 0..rows.min(400) {
        for x in (y % 2..cols.min(600)).step_by(2) {
            let (px, py) = (r.x + x as f32 * s, r.y + y as f32 * s);
            c.fill_rrect(Rect::new(px, py, s.min(r.right() - px), s.min(r.bottom() - py)), 0.0, [185, 187, 195, 255]);
        }
    }
}
/// `src` turned `turns` quarter turns clockwise.
pub fn turn(src: &Pixmap, turns: u8) -> Pixmap {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let (dw, dh) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = Pixmap::new(dw as u32, dh as u32).unwrap();
    let s = src.data();
    let d = out.data_mut();
    for y in 0..dh {
        for x in 0..dw {
            let (sx, sy) = match turns % 4 {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (w - 1 - y, x),
                _ => (x, y),
            };
            d[(y * dw + x) * 4..(y * dw + x) * 4 + 4].copy_from_slice(&s[(sy * w + sx) * 4..(sy * w + sx) * 4 + 4]);
        }
    }
    out
}
