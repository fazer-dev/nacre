//! Files model: directory listing, places, navigation history, filtering. Read-only: nothing here can write or delete.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Folders first, then case-insensitive by name.
pub fn sort_entries(v: &mut [Entry]) {
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())).then(a.name.cmp(&b.name)));
}

/// Read a directory. Symlinks are followed (broken ones skipped). Hidden entries (leading '.') only if `show_hidden`.
pub fn list_dir(dir: &Path, show_hidden: bool) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
        std::io::ErrorKind::NotFound => "Folder not found".to_string(),
        _ => e.to_string(),
    })?;
    let mut v = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let Ok(md) = std::fs::metadata(e.path()) else { continue };
        let is_dir = md.is_dir();
        v.push(Entry { name, is_dir, size: if is_dir { 0 } else { md.len() }, modified: md.modified().ok() });
    }
    sort_entries(&mut v);
    Ok(v)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

/// Sidebar places: Home, the standard user folders that exist, and the filesystem root.
pub fn places(home: &Path) -> Vec<Place> {
    let mut v = vec![Place { name: "Home".into(), path: home.to_path_buf() }];
    for n in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"] {
        let p = home.join(n);
        if p.is_dir() {
            v.push(Place { name: n.into(), path: p });
        }
    }
    v.push(Place { name: "Root".into(), path: PathBuf::from("/") });
    v
}

pub fn home_dir() -> PathBuf {
    std::env::var("GLASS_FILES_HOME").or_else(|_| std::env::var("HOME")).map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/"))
}

/// Breadcrumb segments for a path: starts at "Home" when inside it, otherwise at the root.
pub fn crumbs(dir: &Path, home: &Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![];
    let (base, rel) = match dir.strip_prefix(home) {
        Ok(rel) if home != Path::new("/") => (home.to_path_buf(), rel.to_path_buf()),
        _ => (PathBuf::from("/"), dir.strip_prefix("/").unwrap_or(dir).to_path_buf()),
    };
    out.push((if base == home && home != Path::new("/") { "Home".to_string() } else { "/".to_string() }, base.clone()));
    let mut cur = base;
    for comp in rel.components() {
        cur.push(comp);
        out.push((comp.as_os_str().to_string_lossy().to_string(), cur.clone()));
    }
    out
}

pub fn human_size(n: u64) -> String {
    match n {
        0..=999 => format!("{n} B"),
        1000..=999_999 => format!("{:.1} KB", n as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
    }
}

pub fn human_time(t: Option<SystemTime>) -> String {
    match t {
        Some(t) => chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

/// What activating (Enter / double-click) an entry should do.
#[derive(Clone, Debug, PartialEq)]
pub enum Activation {
    Entered(PathBuf),
    Open(PathBuf),
}

pub struct Browser {
    pub dir: PathBuf,
    entries: Vec<Entry>,
    pub filter: String,
    pub show_hidden: bool,
    pub sel: usize,
    pub error: Option<String>,
    back: Vec<PathBuf>,
    fwd: Vec<PathBuf>,
}

impl Browser {
    pub fn new(dir: PathBuf) -> Browser {
        let mut b = Browser { dir, entries: vec![], filter: String::new(), show_hidden: false, sel: 0, error: None, back: vec![], fwd: vec![] };
        b.reload();
        b
    }
    pub fn reload(&mut self) {
        match list_dir(&self.dir, self.show_hidden) {
            Ok(e) => {
                self.entries = e;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e);
            }
        }
        self.sel = 0;
    }
    pub fn total(&self) -> usize {
        self.entries.len()
    }
    /// Entries after the type-to-filter (case-insensitive substring).
    pub fn visible(&self) -> Vec<&Entry> {
        let f = self.filter.to_lowercase();
        self.entries.iter().filter(|e| f.is_empty() || e.name.to_lowercase().contains(&f)).collect()
    }
    pub fn selected(&self) -> Option<&Entry> {
        self.visible().get(self.sel).copied()
    }
    pub fn go(&mut self, path: PathBuf) {
        if path != self.dir {
            self.back.push(std::mem::replace(&mut self.dir, path));
            self.fwd.clear();
        }
        self.filter.clear();
        self.reload();
    }
    pub fn up(&mut self) {
        if let Some(p) = self.dir.parent().map(|p| p.to_path_buf()) {
            let came_from = self.dir.file_name().map(|n| n.to_string_lossy().to_string());
            self.go(p);
            // keep your place: select the folder you just left
            if let Some(n) = came_from {
                if let Some(i) = self.visible().iter().position(|e| e.name == n) {
                    self.sel = i;
                }
            }
        }
    }
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.fwd.is_empty()
    }
    pub fn back(&mut self) {
        if let Some(p) = self.back.pop() {
            self.fwd.push(std::mem::replace(&mut self.dir, p));
            self.filter.clear();
            self.reload();
        }
    }
    pub fn forward(&mut self) {
        if let Some(p) = self.fwd.pop() {
            self.back.push(std::mem::replace(&mut self.dir, p));
            self.filter.clear();
            self.reload();
        }
    }
    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        let keep = self.selected().map(|e| e.name.clone());
        self.reload();
        if let Some(n) = keep {
            if let Some(i) = self.visible().iter().position(|e| e.name == n) {
                self.sel = i;
            }
        }
    }
    pub fn set_filter(&mut self, f: &str) {
        self.filter = f.to_string();
        self.sel = 0;
    }
    pub fn select_delta(&mut self, d: isize) {
        let n = self.visible().len();
        if n > 0 {
            self.sel = (self.sel as isize + d).clamp(0, n as isize - 1) as usize;
        }
    }
    pub fn select(&mut self, i: usize) {
        self.sel = i.min(self.visible().len().saturating_sub(1));
    }
    /// Enter / double-click on entry `i`: folders are entered, files are reported for opening.
    pub fn activate(&mut self, i: usize) -> Option<Activation> {
        let e = self.visible().get(i).map(|e| (*e).clone())?;
        let path = self.dir.join(&e.name);
        if e.is_dir {
            self.go(path.clone());
            Some(Activation::Entered(path))
        } else {
            Some(Activation::Open(path))
        }
    }
}
