//! The Files model: listing folders (and the Trash), sorting, selection, navigation history and filtering. Nothing here
//! changes the disk (see `ops`, `trash` and `archive`).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_link: bool,
    /// An executable file.
    pub is_exec: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// In the Trash: the item, with where it came from.
    pub trashed: Option<crate::trash::Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Type,
    Modified,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

/// Names compared the way people expect: case-insensitive, with runs of digits by value ("2" before "10").
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while it.peek().is_some_and(|c| c.is_ascii_digit()) {
                        s.push(it.next().unwrap());
                    }
                    s
                };
                let (n, m) = (take(&mut x), take(&mut y));
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// What the Type column says.
pub fn type_name(e: &Entry) -> String {
    if e.is_dir {
        return if e.is_link { "Folder link".into() } else { "Folder".into() };
    }
    let ext = e.path.extension().or_else(|| Path::new(&e.name).extension()).map(|x| x.to_string_lossy().to_uppercase());
    let name = Path::new(&e.name);
    if crate::archive::is_archive(name) {
        let end = crate::archive::ending(name).unwrap_or("").trim_start_matches('.');
        return format!("{} archive", end.to_uppercase());
    }
    let mime = glass_ui::mime::mime_of_name(&e.name);
    let kind = match mime.split('/').next().unwrap_or("") {
        "image" => "image",
        "video" => "video",
        "audio" => "audio",
        _ => "",
    };
    match (ext, kind) {
        (Some(x), k) if !k.is_empty() => format!("{x} {k}"),
        _ if mime == "application/pdf" => "PDF document".into(),
        _ if mime == "text/plain" => "Text document".into(),
        _ if e.is_exec => "Program".into(),
        (Some(x), _) => format!("{x} file"),
        (None, _) => "File".into(),
    }
}

/// Folders first, then by the chosen column.
pub fn sort_entries(v: &mut [Entry], sort: Sort) {
    let types: std::collections::HashMap<PathBuf, String> = if sort.key == SortKey::Type { v.iter().map(|e| (e.path.clone(), type_name(e))).collect() } else { Default::default() };
    v.sort_by(|a, b| {
        let by = match sort.key {
            SortKey::Name => natural(&a.name, &b.name),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Type => types.get(&a.path).cmp(&types.get(&b.path)),
            SortKey::Modified => match (&a.trashed, &b.trashed) {
                (Some(x), Some(y)) => x.deleted.cmp(&y.deleted),
                _ => a.modified.cmp(&b.modified),
            },
        };
        let by = if sort.descending { by.reverse() } else { by };
        b.is_dir.cmp(&a.is_dir).then(by).then_with(|| natural(&a.name, &b.name))
    });
}

/// One entry for a path, following a link to learn whether it leads to a folder (a broken link is still listed).
pub fn entry(path: PathBuf, name: String) -> Option<Entry> {
    use std::os::unix::fs::PermissionsExt;
    let link = path.symlink_metadata().ok()?;
    let is_link = link.file_type().is_symlink();
    let md = if is_link { std::fs::metadata(&path).unwrap_or_else(|_| link.clone()) } else { link };
    let is_dir = md.is_dir();
    Some(Entry { name, path, is_dir, is_link, is_exec: md.is_file() && md.permissions().mode() & 0o111 != 0, size: if is_dir { 0 } else { md.len() }, modified: md.modified().ok(), trashed: None })
}

pub fn io_message(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
        std::io::ErrorKind::NotFound => "Folder not found".to_string(),
        _ => e.to_string(),
    }
}

/// Read a directory. Hidden entries (leading '.') only if `show_hidden`.
pub fn list_dir(dir: &Path, show_hidden: bool) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| io_message(&e))?;
    let mut v = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        v.extend(entry(e.path(), name));
    }
    sort_entries(&mut v, Sort::default());
    Ok(v)
}

/// What the Trash holds, shown under the original names.
pub fn list_trash() -> Vec<Entry> {
    crate::trash::list().into_iter().filter_map(|item| {
        let name = item.original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| item.name.clone());
        let mut e = entry(item.path(), name)?;
        e.trashed = Some(item);
        Some(e)
    }).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

/// Sidebar places: Home and the standard user folders that exist.
pub fn places(home: &Path) -> Vec<Place> {
    let mut v = vec![Place { name: "Home".into(), path: home.to_path_buf() }];
    for n in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"] {
        let p = home.join(n);
        if p.is_dir() {
            v.push(Place { name: n.into(), path: p });
        }
    }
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

/// Free and total bytes of the disk holding `p`.
pub fn disk_space(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: a valid C string and a writable statvfs
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut v) } != 0 {
        return None;
    }
    Some((v.f_bavail as u64 * v.f_frsize as u64, v.f_blocks as u64 * v.f_frsize as u64))
}

/// What activating (Enter / double-click) an entry should do.
#[derive(Clone, Debug, PartialEq)]
pub enum Activation {
    Entered(PathBuf),
    Open(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Kind {
    #[default]
    Folder,
    Trash,
    /// Results of searching below `dir`.
    Search(String),
}

#[derive(Clone)]
pub struct Browser {
    pub dir: PathBuf,
    pub kind: Kind,
    entries: Vec<Entry>,
    pub filter: String,
    /// As the file picker: the kinds of file that are shown (globs or media types), and whether only folders are.
    pub only: Option<Vec<String>>,
    pub folders_only: bool,
    pub show_hidden: bool,
    pub sort: Sort,
    /// The cursor (keyboard focus) among the visible entries.
    pub sel: usize,
    /// Selected paths.
    pub selected: BTreeSet<PathBuf>,
    anchor: usize,
    pub error: Option<String>,
    back: Vec<(PathBuf, Kind)>,
    fwd: Vec<(PathBuf, Kind)>,
}

impl Browser {
    pub fn new(dir: PathBuf) -> Browser {
        let mut b = Browser { dir, kind: Kind::Folder, entries: vec![], filter: String::new(), only: None, folders_only: false, show_hidden: false, sort: Sort::default(), sel: 0, selected: BTreeSet::new(), anchor: 0, error: None, back: vec![], fwd: vec![] };
        b.reload();
        b
    }
    /// Read the folder again, keeping the selection and cursor on the same files.
    pub fn reload(&mut self) {
        let cursor = self.cursor().map(|e| e.path.clone());
        match &self.kind {
            Kind::Folder => match list_dir(&self.dir, self.show_hidden) {
                Ok(mut e) => {
                    sort_entries(&mut e, self.sort);
                    self.entries = e;
                    self.error = None;
                }
                Err(e) => {
                    self.entries.clear();
                    self.error = Some(e);
                }
            },
            Kind::Trash => {
                self.entries = list_trash();
                sort_entries(&mut self.entries, self.sort);
                self.error = None;
            }
            Kind::Search(_) => {
                self.entries.retain(|e| e.path.symlink_metadata().is_ok());
                sort_entries(&mut self.entries, self.sort);
            }
        }
        let present: BTreeSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        self.selected.retain(|p| present.contains(p));
        let at = cursor.and_then(|c| self.visible().iter().position(|e| e.path == c));
        let n = self.visible().len();
        self.sel = at.unwrap_or_else(|| self.sel.min(n.saturating_sub(1)));
        self.anchor = self.anchor.min(n.saturating_sub(1));
    }
    /// Search results arriving.
    pub fn add_results(&mut self, mut found: Vec<Entry>) {
        if !matches!(self.kind, Kind::Search(_)) || found.is_empty() {
            return;
        }
        self.entries.append(&mut found);
        sort_entries(&mut self.entries, self.sort);
    }
    pub fn set_sort(&mut self, sort: Sort) {
        let cursor = self.cursor().map(|e| e.path.clone());
        self.sort = sort;
        sort_entries(&mut self.entries, sort);
        if let Some(c) = cursor {
            self.sel = self.visible().iter().position(|e| e.path == c).unwrap_or(0);
        }
    }
    pub fn total(&self) -> usize {
        self.entries.len()
    }
    /// Entries after the type-to-filter (case-insensitive substring).
    pub fn visible(&self) -> Vec<&Entry> {
        let f = self.filter.to_lowercase();
        self.entries
            .iter()
            .filter(|e| e.is_dir || (!self.folders_only && self.only.as_ref().is_none_or(|k| glass_ui::picker::matches(k, &e.name))))
            .filter(|e| f.is_empty() || e.name.to_lowercase().contains(&f))
            .collect()
    }
    pub fn cursor(&self) -> Option<&Entry> {
        self.visible().get(self.sel).copied()
    }
    /// The selected entries, in the order shown.
    pub fn selection(&self) -> Vec<Entry> {
        self.visible().into_iter().filter(|e| self.selected.contains(&e.path)).cloned().collect()
    }
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().into_iter().map(|e| e.path).collect()
    }

    /// Move the cursor to `i` and select only that.
    pub fn select(&mut self, i: usize) {
        let n = self.visible().len();
        self.sel = i.min(n.saturating_sub(1));
        self.anchor = self.sel;
        self.selected = self.cursor().map(|e| e.path.clone()).into_iter().collect();
    }
    /// Ctrl+click: add or remove `i`.
    pub fn toggle(&mut self, i: usize) {
        let Some(p) = self.visible().get(i).map(|e| e.path.clone()) else { return };
        self.sel = i;
        self.anchor = i;
        if !self.selected.remove(&p) {
            self.selected.insert(p);
        }
    }
    /// Shift+click or Shift+arrows: everything from the anchor to `i` (`add`: keep the rest).
    pub fn select_range(&mut self, i: usize, add: bool) {
        let paths: Vec<PathBuf> = self.visible().iter().map(|e| e.path.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let i = i.min(paths.len() - 1);
        self.sel = i;
        let (a, b) = (self.anchor.min(paths.len() - 1), i);
        if !add {
            self.selected.clear();
        }
        self.selected.extend(paths[a.min(b)..=a.max(b)].iter().cloned());
    }
    pub fn select_all(&mut self) {
        self.selected = self.visible().iter().map(|e| e.path.clone()).collect();
    }
    pub fn select_none(&mut self) {
        self.selected.clear();
    }
    /// Select exactly these (after pasting, or when asked to show files).
    pub fn select_paths(&mut self, paths: &[PathBuf]) {
        let vis: Vec<PathBuf> = self.visible().iter().map(|e| e.path.clone()).collect();
        self.selected = paths.iter().filter(|p| vis.contains(p)).cloned().collect();
        if let Some(i) = vis.iter().position(|p| self.selected.contains(p)) {
            self.sel = i;
            self.anchor = i;
        }
    }
    pub fn select_delta(&mut self, d: isize, extend: bool) {
        let n = self.visible().len();
        if n == 0 {
            return;
        }
        // the first arrow press selects the current item instead of skipping past it
        let from = if self.selected.is_empty() && d.abs() == 1 { self.sel as isize - d } else { self.sel as isize };
        let to = (from + d).clamp(0, n as isize - 1) as usize;
        if extend {
            self.select_range(to, false);
        } else {
            self.select(to);
        }
    }

    fn here(&self) -> (PathBuf, Kind) {
        (self.dir.clone(), self.kind.clone())
    }
    fn arrive(&mut self, to: (PathBuf, Kind)) {
        (self.dir, self.kind) = to;
        self.filter.clear();
        self.selected.clear();
        (self.sel, self.anchor) = (0, 0);
        self.entries.clear();
        self.error = None;
        self.reload();
    }
    pub fn open_location(&mut self, dir: PathBuf, kind: Kind) {
        if (&dir, &kind) != (&self.dir, &self.kind) {
            // a new search replaces the previous one in the history
            if !(matches!(kind, Kind::Search(_)) && matches!(self.kind, Kind::Search(_))) {
                let here = self.here();
                self.back.push(here);
                if self.back.len() > 100 {
                    self.back.remove(0);
                }
            }
            self.fwd.clear();
        }
        self.arrive((dir, kind));
    }
    pub fn go(&mut self, path: PathBuf) {
        self.open_location(path, Kind::Folder);
    }
    pub fn up(&mut self) {
        if self.kind != Kind::Folder {
            return self.go(if self.kind == Kind::Trash { home_dir() } else { self.dir.clone() });
        }
        if let Some(p) = self.dir.parent().map(|p| p.to_path_buf()) {
            let came_from = self.dir.clone();
            self.go(p);
            // keep your place: select the folder you just left
            if let Some(i) = self.visible().iter().position(|e| e.path == came_from) {
                self.select(i);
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
            let here = self.here();
            self.fwd.push(here);
            self.arrive(p);
        }
    }
    pub fn forward(&mut self) {
        if let Some(p) = self.fwd.pop() {
            let here = self.here();
            self.back.push(here);
            self.arrive(p);
        }
    }
    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.reload();
    }
    pub fn set_filter(&mut self, f: &str) {
        self.filter = f.to_string();
        self.sel = 0;
        self.anchor = 0;
        self.selected.clear();
    }
    /// Enter / double-click on entry `i`: folders are entered, files are reported for opening.
    pub fn activate(&mut self, i: usize) -> Option<Activation> {
        let e = self.visible().get(i).map(|e| (*e).clone())?;
        if self.kind == Kind::Trash {
            return None;
        }
        if e.is_dir {
            self.go(e.path.clone());
            Some(Activation::Entered(e.path))
        } else {
            Some(Activation::Open(e.path))
        }
    }
}
