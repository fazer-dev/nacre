//! Editor: a small code and text editor that keeps the keys of VS Code — tabs, a file tree, quick open, a command
//! palette, find and replace, search in files — and leaves out the rest. Plain data with no window, so it is tested
//! without a display.
pub mod commands;
pub mod files;
pub mod md;
pub mod syntax;
pub mod tab;
mod view;

use files::{FileHits, Stamp};
use glass_app::{Button, Program, Request};
use glass_ui::caret::Line;
use glass_ui::edit::{self, Editor, Key, Mods, Outcome, Query};
use glass_ui::picker::{self, Picking};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
pub use commands::{Cmd, COMMANDS};
pub use tab::Tab;
pub use md::{Format, MdView};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Prefs {
    pub wrap: bool,
    pub zoom: f32,
    pub sidebar: bool,
    pub folders: Vec<PathBuf>,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs { wrap: false, zoom: 1.0, sidebar: true, folders: vec![] }
    }
}

/// A one-line text box.
pub fn field(text: &str) -> Editor {
    let mut e = Editor::new(text);
    e.auto_pairs = false;
    let end = e.text().len();
    e.select(0, end);
    e
}
/// Keys for a one-line box. Returns what the clipboard should do.
pub(crate) fn field_key(e: &mut Editor, key: Key, m: Mods) -> Outcome {
    if matches!(key, Key::Up | Key::Down | Key::Enter | Key::Tab | Key::PageUp | Key::PageDown) {
        return Outcome::Ignored;
    }
    edit::apply_key(e, key, m, 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Explorer,
    Search,
}

/// What the keyboard is typing into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    Text,
    Find,
    Replace,
    Search,
    Tree,
}

pub struct Find {
    pub what: Editor,
    pub with: Editor,
    pub replacing: bool,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub matches: Vec<std::ops::Range<usize>>,
    pub error: Option<String>,
    /// The (tab, revision, query) the matches were found for.
    key: Option<(u64, u64, Query)>,
}
impl Find {
    pub fn query(&self) -> Query {
        Query { text: self.what.text().to_string(), match_case: self.case, whole_word: self.word, regex: self.regex }
    }
}

pub struct Search {
    pub what: Editor,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub results: Vec<FileHits>,
    pub cut: bool,
    pub error: Option<String>,
    pub running: Option<Receiver<Result<(Vec<FileHits>, bool), String>>>,
    generation: Arc<AtomicU64>,
    /// Search when typing has paused.
    due: Option<Instant>,
    /// What the results are for.
    pub done_for: Option<Query>,
    pub collapsed: BTreeSet<PathBuf>,
    pub scroll: f32,
}
impl Search {
    pub fn query(&self) -> Query {
        Query { text: self.what.text().to_string(), match_case: self.case, whole_word: self.word, regex: self.regex }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    /// Quick open (typing `>` gives commands, `:` goes to a line).
    Files,
    Open,
    SaveAs(u64),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Language,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    File(PathBuf),
    Command(Cmd),
    Line(usize, usize),
    /// Finish typing this into the box.
    Complete(String),
    Language(usize),
}
pub struct Item {
    pub label: String,
    pub detail: String,
    pub pick: Pick,
}
pub struct Palette {
    pub mode: Mode,
    pub input: Editor,
    pub items: Vec<Item>,
    pub selected: usize,
    pub scroll: usize,
    /// The input the items were made for.
    made_for: Option<String>,
    files: Vec<PathBuf>,
}

/// A question that must be answered first.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Close this tab with unsaved changes?
    Close(u64),
    /// Quit with unsaved changes?
    Quit,
    /// The file changed on disk: write over it?
    Overwrite(u64),
    /// Move to the Trash?
    Delete(PathBuf),
}
pub struct Dialog {
    pub ask: Ask,
    pub title: String,
    pub detail: String,
    pub buttons: Vec<&'static str>,
    pub focused: usize,
}

pub struct Menu {
    pub at: (f32, f32),
    pub items: Vec<Cmd>,
    /// The tree entry or tab the menu is for.
    pub target: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drag {
    /// Selecting text.
    Select,
    /// Selecting whole lines from the margin, starting at this line.
    Lines(usize),
    VBar(f32),
    HBar(f32),
    /// Selecting in a one-line box (named as it was drawn).
    Field(&'static str),
}

pub struct TreeRow {
    pub depth: usize,
    pub path: PathBuf,
    pub dir: bool,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    path: Option<PathBuf>,
    untitled: String,
    text: String,
}

/// Somewhere the cursor has been.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    tab: u64,
    path: Option<PathBuf>,
    line: usize,
    column: usize,
}

pub struct App {
    pub tabs: Vec<Tab>,
    /// Where "back" and "forward" lead, and where the cursor was last seen.
    places: (Vec<Place>, Vec<Place>),
    here: Option<Place>,
    pub active: usize,
    closed: Vec<PathBuf>,
    pub root: Option<PathBuf>,
    pub expanded: BTreeSet<PathBuf>,
    pub tree: Vec<TreeRow>,
    pub tree_selected: Option<PathBuf>,
    pub(crate) tree_scroll: f32,
    pub side: Side,
    pub focus: Focus,
    pub find: Option<Find>,
    pub search: Search,
    pub palette: Option<Palette>,
    pub dialog: Option<Dialog>,
    pub menu: Option<Menu>,
    pub prefs: Prefs,
    prefs_file: Option<PathBuf>,
    backups: Option<PathBuf>,
    pub(crate) tokens: Tokens,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) mx: f32,
    pub(crate) my: f32,
    pub(crate) drag: Option<Drag>,
    pub(crate) hits: Vec<(String, Rect)>,
    /// Width of one character and height of one row, as last drawn.
    pub(crate) cell: (f32, f32),
    pub(crate) last_click: Option<(Instant, f32, f32, u8)>,
    /// The last copy: its text and whether it was whole lines.
    clip: Option<(String, bool)>,
    /// Where a pending paste goes.
    paste_into: Focus,
    /// Ctrl+K was pressed: the next key completes the chord.
    chord: bool,
    pub status: Option<(String, Instant)>,
    pub(crate) requests: Vec<Request>,
    pub(crate) tab_scroll: f32,
    next_id: u64,
    untitled: u32,
    checked: Instant,
    /// Run searches at once rather than in the background (tests).
    pub synchronous: bool,
    /// Set in the Markdown Editor.
    pub md: Option<md::Markdown>,
    /// The one-line boxes as last drawn, so that a click lands between the letters clicked.
    pub(crate) boxes: std::collections::HashMap<&'static str, Line>,
    /// The file picker; without it (tests set a stand-in) paths are typed into the palette.
    pub picker: Option<PathBuf>,
    browsing: Option<(Mode, Picking)>,
}

impl App {
    /// `prefs`: where preferences are kept; `backups`: where unsaved text is kept while editing (none: not kept).
    pub fn new(prefs_file: Option<PathBuf>, backups: Option<PathBuf>) -> App {
        let prefs: Prefs = prefs_file.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let search = Search { what: field(""), case: false, word: false, regex: false, results: vec![], cut: false, error: None, running: None, generation: Arc::new(AtomicU64::new(0)), due: None, done_for: None, collapsed: BTreeSet::new(), scroll: 0.0 };
        App { tabs: vec![], places: Default::default(), here: None, active: 0, closed: vec![], root: None, expanded: BTreeSet::new(), tree: vec![], tree_selected: None, tree_scroll: 0.0, side: Side::Explorer, focus: Focus::Text, find: None, search, palette: None, dialog: None, menu: None, prefs, prefs_file, backups, tokens: Tokens::from_settings(&Settings::default()), w: 1100.0, h: 740.0, mx: -1.0, my: -1.0, drag: None, hits: vec![], cell: (8.0, 20.0), last_click: None, clip: None, paste_into: Focus::Text, chord: false, status: None, requests: vec![], tab_scroll: 0.0, next_id: 1, untitled: 0, checked: Instant::now(), synchronous: false, md: None, boxes: Default::default(), picker: None, browsing: None }
    }
    pub(crate) fn say(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), Instant::now()));
    }
    pub(crate) fn save_prefs(&self) {
        let Some(p) = &self.prefs_file else { return };
        if let (Some(dir), Ok(bytes)) = (p.parent(), serde_json::to_vec_pretty(&self.prefs)) {
            if std::fs::create_dir_all(dir).is_ok() {
                let _ = files::save(p, &bytes);
            }
        }
    }
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }
    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
    fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    fn place(&self) -> Option<Place> {
        let t = self.tab()?;
        let at = t.ed.head();
        let line = t.ed.line_of(at);
        Some(Place { tab: t.id, path: t.path.clone(), line, column: at - t.ed.offset(line, 0) })
    }
    /// Notice a jump (another file, or ten lines or more away): "back" returns to where it started.
    pub(crate) fn track_place(&mut self) {
        let Some(now) = self.place() else { return };
        if let Some(was) = self.here.replace(now.clone()) {
            if was.tab != now.tab || was.line.abs_diff(now.line) >= 10 {
                self.places.0.push(was);
                let excess = self.places.0.len().saturating_sub(50);
                self.places.0.drain(..excess);
                self.places.1.clear();
            }
        }
    }
    pub fn go_history(&mut self, forward: bool) {
        self.track_place();
        let current = self.here.clone();
        loop {
            let Some(to) = (if forward { &mut self.places.1 } else { &mut self.places.0 }).pop() else { return };
            match self.index_of(to.tab) {
                Some(i) => self.activate(i),
                // the tab was closed: open its file again
                None => match to.path.as_ref().filter(|p| p.is_file()) {
                    Some(p) => self.open(&p.clone()),
                    None => continue,
                },
            }
            if let Some(t) = self.tab_mut() {
                let at = t.ed.offset(to.line, to.column);
                t.ed.select(at, at);
                t.follow = true;
            }
            if let Some(c) = current {
                if forward { &mut self.places.0 } else { &mut self.places.1 }.push(c);
            }
            self.here = self.place();
            return;
        }
    }
    pub fn activate(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.focus = Focus::Text;
            self.tabs[i].follow = true;
            if let Some(p) = self.tabs[i].path.clone() {
                self.tree_selected = Some(p);
            }
        }
    }
    pub fn new_file(&mut self) {
        self.untitled += 1;
        let id = self.fresh_id();
        let mut t = Tab::new(id, None, "");
        t.untitled = format!("Untitled-{}", self.untitled);
        if self.md.is_some() {
            t.untitled.push_str(".md");
            t.set_language(syntax::Language::of(Path::new("new.md"), ""));
        }
        self.tabs.push(t);
        self.activate(self.tabs.len() - 1);
    }
    /// Open a folder (as the workspace) or a file (in a tab, or go to its tab).
    pub fn open(&mut self, p: &Path) {
        if p.is_dir() {
            return self.open_folder(p);
        }
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(p)) {
            return self.activate(i);
        }
        let id = self.fresh_id();
        let tab = if p.exists() {
            Tab::open(id, p)
        } else {
            // a file that does not exist yet: created when saved
            Ok(Tab::new(id, Some(p.to_path_buf()), ""))
        };
        match tab {
            Ok(t) => {
                if let Some(why) = t.read_only {
                    self.say(format!("Opened for reading only: {why}"));
                }
                // an untouched empty untitled tab makes way
                if self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].is_dirty() && self.tabs[0].ed.text().is_empty() {
                    self.tabs.clear();
                }
                self.tabs.push(t);
                self.activate(self.tabs.len() - 1);
            }
            Err(e) => self.say(format!("{}: {e}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
        }
    }
    pub fn open_folder(&mut self, p: &Path) {
        self.root = Some(p.to_path_buf());
        self.expanded.clear();
        self.tree_scroll = 0.0;
        self.search.results.clear();
        self.search.done_for = None;
        self.prefs.sidebar = true;
        self.side = Side::Explorer;
        self.prefs.folders.retain(|f| f != p);
        self.prefs.folders.insert(0, p.to_path_buf());
        self.prefs.folders.truncate(10);
        self.save_prefs();
        self.refresh_tree();
    }
    /// The folder quick open and search work in.
    pub fn base(&self) -> Option<PathBuf> {
        self.root.clone().or_else(|| self.tab().and_then(|t| t.path.as_ref()).and_then(|p| p.parent()).map(Path::to_path_buf))
    }

    // ---- the file tree ----
    pub fn refresh_tree(&mut self) {
        fn add(rows: &mut Vec<TreeRow>, expanded: &BTreeSet<PathBuf>, dir: &Path, depth: usize) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            let mut list: Vec<(bool, String, PathBuf)> = entries
                .filter_map(Result::ok)
                .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned(), e.path()))
                .filter(|(_, n, _)| n != ".git")
                .take(3000)
                .collect();
            list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
            for (is_dir, _, path) in list {
                if rows.len() >= 10_000 {
                    return;
                }
                let open = is_dir && expanded.contains(&path);
                rows.push(TreeRow { depth, path: path.clone(), dir: is_dir });
                if open && depth < 30 {
                    add(rows, expanded, &path, depth + 1);
                }
            }
        }
        let mut rows = vec![];
        if let Some(root) = &self.root {
            add(&mut rows, &self.expanded, root, 0);
        }
        self.tree = rows;
    }
    pub fn toggle_folder(&mut self, p: &Path) {
        if !self.expanded.remove(p) {
            self.expanded.insert(p.to_path_buf());
        }
        self.refresh_tree();
    }
    /// The folder new files go into: the selected one, else the workspace.
    fn target_folder(&self, target: Option<&Path>) -> Option<PathBuf> {
        match target.map(Path::to_path_buf).or_else(|| self.tree_selected.clone()) {
            Some(p) if p.is_dir() => Some(p),
            Some(p) => p.parent().map(Path::to_path_buf),
            None => self.base(),
        }
    }

    // ---- saving and closing ----
    /// Save a tab; asks for a name or whether to overwrite when needed. Returns true if it is now saved.
    pub fn save(&mut self, id: u64) -> bool {
        let Some(i) = self.index_of(id) else { return false };
        if self.tabs[i].read_only.is_some() {
            self.say("This file was opened for reading only; use Save As to write a copy");
            return false;
        }
        let Some(path) = self.tabs[i].path.clone() else {
            self.choose_path(Mode::SaveAs(id), false);
            return false;
        };
        let now = files::stamp(&path);
        if now.is_some() && now != self.tabs[i].disk {
            let name = self.tabs[i].name();
            self.dialog = Some(Dialog { ask: Ask::Overwrite(id), title: format!("{name} changed on disk"), detail: "Saving replaces the version on disk with yours.".into(), buttons: vec!["Overwrite", "Cancel"], focused: 1 });
            return false;
        }
        self.write(i, &path)
    }
    fn write(&mut self, i: usize, path: &Path) -> bool {
        let text = self.tabs[i].ed.file_text();
        match files::save(path, text.as_bytes()) {
            Ok(()) => {
                let t = &mut self.tabs[i];
                t.ed.mark_saved();
                t.disk = files::stamp(path);
                t.conflict = false;
                t.read_only = None;
                let name = t.name();
                self.drop_backup(self.tabs[i].id);
                self.say(format!("Saved {name}"));
                true
            }
            Err(e) => {
                self.say(format!("Could not save: {e}"));
                false
            }
        }
    }
    pub fn save_as(&mut self, id: u64, path: PathBuf) -> bool {
        let Some(i) = self.index_of(id) else { return false };
        if path.is_dir() {
            self.say("That is a folder");
            return false;
        }
        if self.tabs.iter().any(|t| t.id != id && t.path.as_deref() == Some(&path)) {
            self.say("That file is open in another tab");
            return false;
        }
        let same = self.tabs[i].path.as_deref() == Some(path.as_path());
        if !same {
            if let Err(e) = path.parent().map_or(Ok(()), std::fs::create_dir_all) {
                self.say(format!("Could not save: {e}"));
                return false;
            }
        }
        if !self.write(i, &path) {
            return false;
        }
        let t = &mut self.tabs[i];
        let lang = syntax::Language::of(&path, t.ed.line(0));
        t.path = Some(path);
        t.set_language(lang);
        self.refresh_tree();
        true
    }
    pub fn save_all(&mut self) {
        let dirty: Vec<u64> = self.tabs.iter().filter(|t| t.is_dirty() && t.path.is_some()).map(|t| t.id).collect();
        for id in dirty {
            self.save(id);
            if self.dialog.is_some() {
                break;
            }
        }
    }
    /// Close a tab, asking first if it has unsaved changes.
    pub fn close_tab(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        if t.is_dirty() {
            let (id, name) = (t.id, t.name());
            self.activate(i);
            self.dialog = Some(Dialog { ask: Ask::Close(id), title: format!("Save changes to {name}?"), detail: "Your changes are lost if you don't save them.".into(), buttons: vec!["Save", "Don't Save", "Cancel"], focused: 0 });
            return;
        }
        self.discard_tab(i);
    }
    fn discard_tab(&mut self, i: usize) {
        let t = self.tabs.remove(i);
        self.drop_backup(t.id);
        if let Some(p) = t.path {
            self.closed.push(p);
            self.closed.truncate(40);
        }
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.find = self.find.take().filter(|_| !self.tabs.is_empty());
        self.focus = Focus::Text;
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.follow = true;
        }
    }
    pub fn reopen_closed(&mut self) {
        while let Some(p) = self.closed.pop() {
            if p.is_file() {
                return self.open(&p);
            }
        }
    }
    fn quit(&mut self) -> bool {
        let dirty = self.tabs.iter().filter(|t| t.is_dirty()).count();
        if dirty == 0 {
            self.clear_backups();
            return true;
        }
        self.dialog = Some(Dialog { ask: Ask::Quit, title: if dirty == 1 { "Save changes before closing?".into() } else { format!("Save changes to {dirty} files before closing?") }, detail: "Your changes are lost if you don't save them.".into(), buttons: vec!["Save All", "Don't Save", "Cancel"], focused: 0 });
        false
    }
    pub fn answer(&mut self, button: &str) {
        let Some(d) = self.dialog.take() else { return };
        match (d.ask, button) {
            (_, "Cancel") => {}
            (Ask::Close(id), "Save") => {
                if self.save(id) {
                    if let Some(i) = self.index_of(id) {
                        self.discard_tab(i);
                    }
                }
            }
            (Ask::Close(id), "Don't Save") => {
                if let Some(i) = self.index_of(id) {
                    self.discard_tab(i);
                }
            }
            (Ask::Overwrite(id), "Overwrite") => {
                if let Some(i) = self.index_of(id) {
                    if let Some(p) = self.tabs[i].path.clone() {
                        self.write(i, &p);
                    }
                }
            }
            (Ask::Quit, "Don't Save") => {
                self.clear_backups();
                self.requests.push(Request::Quit);
            }
            (Ask::Quit, "Save All") => {
                self.save_all();
                if self.dialog.is_none() {
                    if let Some(t) = self.tabs.iter().find(|t| t.is_dirty()) {
                        // untitled files need names first; anything else that failed stays open
                        let (id, unnamed) = (t.id, t.path.is_none());
                        if let Some(i) = self.index_of(id) {
                            self.activate(i);
                        }
                        if unnamed {
                            self.choose_path(Mode::SaveAs(id), false);
                        }
                    } else {
                        self.clear_backups();
                        self.requests.push(Request::Quit);
                    }
                }
            }
            (Ask::Delete(p), "Move to Trash") => self.delete(&p),
            _ => {}
        }
    }
    fn delete(&mut self, p: &Path) {
        let (done, report) = glass_files::trash::trash(std::slice::from_ref(&p.to_path_buf()), &mut glass_files::ops::Fixed(glass_files::ops::Resolve::KeepBoth));
        if report.errors.is_empty() && matches!(done, glass_files::ops::Done::Trashed(_)) {
            // tabs of what is gone close, unless they hold unsaved work
            let gone: Vec<u64> = self.tabs.iter().filter(|t| !t.is_dirty() && t.path.as_ref().is_some_and(|q| q.starts_with(p))).map(|t| t.id).collect();
            for id in gone {
                if let Some(i) = self.index_of(id) {
                    self.discard_tab(i);
                }
            }
            self.say("Moved to the Trash");
        } else {
            self.say(report.errors.first().cloned().unwrap_or_else(|| "It could not be moved to the Trash".into()));
        }
        self.refresh_tree();
    }
    fn rename(&mut self, from: &Path, name: &str) {
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return self.say("That is not a usable name");
        }
        let to = from.with_file_name(name);
        if to == from {
            return;
        }
        if to.symlink_metadata().is_ok() {
            return self.say("Something with that name already exists");
        }
        match std::fs::rename(from, &to) {
            Ok(()) => {
                for t in &mut self.tabs {
                    if let Some(rest) = t.path.as_ref().and_then(|p| p.strip_prefix(from).ok()).map(Path::to_path_buf) {
                        let new = if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) };
                        let lang = syntax::Language::of(&new, t.ed.line(0));
                        t.disk = files::stamp(&new);
                        t.path = Some(new);
                        t.set_language(lang);
                    }
                }
                if self.expanded.remove(from) {
                    self.expanded.insert(to.clone());
                }
                self.tree_selected = Some(to);
                self.refresh_tree();
            }
            Err(e) => self.say(format!("Could not rename: {e}")),
        }
    }
    fn create(&mut self, folder: &Path, name: &str, dir: bool) {
        let name = name.trim();
        let parts_ok = !name.is_empty() && Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !parts_ok {
            return self.say("That is not a usable name");
        }
        let path = folder.join(name);
        if path.symlink_metadata().is_ok() {
            return self.say("Something with that name already exists");
        }
        let made = if dir {
            std::fs::create_dir_all(&path)
        } else {
            path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(drop))
        };
        match made {
            Ok(()) => {
                let mut p = path.parent();
                while let Some(d) = p.filter(|d| Some(*d) != self.root.as_deref()) {
                    self.expanded.insert(d.to_path_buf());
                    p = d.parent();
                }
                self.tree_selected = Some(path.clone());
                self.refresh_tree();
                if !dir {
                    self.open(&path);
                }
            }
            Err(e) => self.say(format!("Could not create it: {e}")),
        }
    }

    // ---- backups of unsaved text ----
    fn backup_file(&self, id: u64) -> Option<PathBuf> {
        self.backups.as_ref().map(|d| d.join(format!("{}-{id}.json", std::process::id())))
    }
    fn drop_backup(&self, id: u64) {
        if let Some(p) = self.backup_file(id) {
            let _ = std::fs::remove_file(p);
        }
    }
    fn clear_backups(&self) {
        for t in &self.tabs {
            self.drop_backup(t.id);
        }
    }
    /// Keep a copy of every unsaved text, so a crash or the end of the session loses nothing.
    pub fn write_backups(&mut self) {
        let Some(dir) = self.backups.clone() else { return };
        for i in 0..self.tabs.len() {
            let t = &self.tabs[i];
            if !t.is_dirty() {
                if t.backed_up.is_some() {
                    self.drop_backup(t.id);
                    self.tabs[i].backed_up = None;
                }
                continue;
            }
            if t.backed_up == Some(t.ed.revision) {
                continue;
            }
            let b = Backup { path: t.path.clone(), untitled: t.untitled.clone(), text: t.ed.file_text() };
            let (Some(file), Ok(bytes)) = (self.backup_file(t.id), serde_json::to_vec(&b)) else { continue };
            use std::os::unix::fs::DirBuilderExt;
            // unsaved text is private
            let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
            if files::save(&file, &bytes).is_ok() {
                self.tabs[i].backed_up = Some(self.tabs[i].ed.revision);
            }
        }
    }
    /// Bring back unsaved text left by editors that are no longer running.
    pub fn restore_backups(&mut self) -> usize {
        let Some(dir) = self.backups.clone() else { return 0 };
        let Ok(entries) = std::fs::read_dir(&dir) else { return 0 };
        let mut files: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        let mut restored = 0;
        for f in files {
            let owner = f.file_name().and_then(|n| n.to_str()).and_then(|n| n.split_once('-')).and_then(|(pid, _)| pid.parse::<u32>().ok());
            if owner.is_none_or(|pid| pid != std::process::id() && Path::new(&format!("/proc/{pid}")).exists()) {
                continue;
            }
            let Some(b) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Backup>(&b).ok()) else { continue };
            // claim it first, so two editors starting together do not both restore it
            let claimed = f.with_extension("restoring");
            if std::fs::rename(&f, &claimed).is_err() {
                continue;
            }
            let id = self.fresh_id();
            let mut tab = match b.path.as_ref().filter(|p| p.is_file()).and_then(|p| Tab::open(id, p).ok()) {
                Some(t) => t,
                None => Tab::new(id, b.path.clone(), ""),
            };
            tab.untitled = b.untitled;
            tab.ed.crlf = b.text.contains("\r\n");
            tab.ed.set_text(&b.text);
            if let Some(n) = tab.untitled.strip_prefix("Untitled-").and_then(|n| n.parse::<u32>().ok()) {
                self.untitled = self.untitled.max(n);
            }
            if tab.is_dirty() {
                self.tabs.push(tab);
                restored += 1;
            }
            self.write_backups();
            let _ = std::fs::remove_file(claimed);
        }
        if restored > 0 {
            self.activate(self.tabs.len() - 1);
            self.say(format!("Restored unsaved changes in {restored} file{}", if restored == 1 { "" } else { "s" }));
        }
        restored
    }
    /// Notice files changed by other programs.
    fn check_disk(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.tabs.len() {
            let Some(p) = self.tabs[i].path.clone() else { continue };
            let now: Stamp = files::stamp(&p);
            if now.is_none() || now == self.tabs[i].disk {
                continue;
            }
            if self.tabs[i].is_dirty() {
                if !self.tabs[i].conflict {
                    self.tabs[i].conflict = true;
                    changed = true;
                }
            } else if let Ok(l) = files::load(&p) {
                let t = &mut self.tabs[i];
                let head = t.ed.head();
                t.ed.set_text(&l.text);
                t.ed.mark_saved();
                t.ed.select(head, head);
                t.disk = l.stamp;
                t.read_only = l.read_only;
                t.conflict = false;
                changed = true;
            }
        }
        changed
    }

    // ---- find and replace ----
    pub fn open_find(&mut self, replacing: bool) {
        let Some(t) = self.tabs.get(self.active) else { return };
        // a selection on one line is what is searched for
        let selected = &t.ed.text()[t.ed.primary().range()];
        let seed = (!selected.is_empty() && !selected.contains('\n') && selected.len() < 500).then(|| selected.to_string());
        let find = self.find.get_or_insert_with(|| Find { what: field(""), with: field(""), replacing: false, case: false, word: false, regex: false, matches: vec![], error: None, key: None });
        find.replacing |= replacing;
        if let Some(s) = seed {
            find.what = field(&s);
        } else {
            let end = find.what.text().len();
            find.what.select(0, end);
        }
        self.focus = Focus::Find;
        self.refresh_matches();
    }
    pub fn close_find(&mut self) {
        self.find = None;
        self.focus = Focus::Text;
    }
    /// Bring the find results up to date with the text and the query.
    pub fn refresh_matches(&mut self) {
        let Some(f) = self.find.as_mut() else { return };
        let Some(t) = self.tabs.get(self.active) else { return };
        let q = f.query();
        let key = (t.id, t.ed.revision, q.clone());
        if f.key.as_ref() == Some(&key) {
            return;
        }
        f.key = Some(key);
        match q.find(t.ed.text(), 20_000) {
            Ok(m) => {
                f.matches = m;
                f.error = None;
            }
            Err(e) => {
                f.matches = vec![];
                f.error = Some(e);
            }
        }
    }
    /// Which match is selected.
    pub fn current_match(&self) -> Option<usize> {
        let (f, t) = (self.find.as_ref()?, self.tab()?);
        let sel = t.ed.primary().range();
        f.matches.iter().position(|m| *m == sel)
    }
    pub fn find_step(&mut self, back: bool) {
        if self.find.is_none() {
            return self.open_find(false);
        }
        self.refresh_matches();
        let (Some(f), Some(t)) = (self.find.as_ref(), self.tabs.get_mut(self.active)) else { return };
        if f.matches.is_empty() {
            return;
        }
        let sel = t.ed.primary().range();
        let i = if back {
            f.matches.iter().rposition(|m| m.end <= sel.start && *m != sel).unwrap_or(f.matches.len() - 1)
        } else {
            f.matches.iter().position(|m| m.start >= sel.end && *m != sel).unwrap_or(0)
        };
        let m = f.matches[i].clone();
        t.ed.select(m.start, m.end);
        t.follow = true;
    }
    /// While the search text is being typed: show the first match from the caret.
    fn find_nearest(&mut self) {
        self.refresh_matches();
        let (Some(f), Some(t)) = (self.find.as_ref(), self.tabs.get_mut(self.active)) else { return };
        let at = t.ed.primary().start();
        if let Some(m) = f.matches.iter().find(|m| m.start >= at).or_else(|| f.matches.first()).cloned() {
            t.ed.select(m.start, m.end);
            t.follow = true;
        }
    }
    pub fn replace_one(&mut self) {
        let Some(i) = self.current_match() else { return self.find_step(false) };
        let (Some(f), Some(t)) = (self.find.as_ref(), self.tabs.get_mut(self.active)) else { return };
        if t.read_only.is_some() {
            return;
        }
        let m = f.matches[i].clone();
        let with = f.query().replacement(t.ed.text(), m.clone(), f.with.text());
        t.ed.replace(m, &with);
        self.find_step(false);
    }
    pub fn replace_all(&mut self) {
        let (Some(f), Some(t)) = (self.find.as_ref(), self.tabs.get_mut(self.active)) else { return };
        if t.read_only.is_some() {
            return;
        }
        match t.ed.replace_all(&f.query(), f.with.text()) {
            Ok(n) => self.say(format!("Replaced {n} occurrence{}", if n == 1 { "" } else { "s" })),
            Err(e) => self.say(e),
        }
        self.refresh_matches();
    }
    pub fn select_all_matches(&mut self) {
        self.refresh_matches();
        let (Some(f), Some(t)) = (self.find.as_ref(), self.tabs.get_mut(self.active)) else { return };
        if !f.matches.is_empty() {
            let sels = f.matches.iter().take(10_000).map(|m| edit::Sel::new(m.start, m.end)).collect();
            t.ed.set_selections(sels, 0);
            self.focus = Focus::Text;
        }
    }

    // ---- search in files ----
    pub fn open_search(&mut self) {
        if let Some(t) = self.tab() {
            let selected = &t.ed.text()[t.ed.primary().range()];
            if !selected.is_empty() && !selected.contains('\n') && selected.len() < 500 {
                self.search.what = field(selected);
            }
        }
        let end = self.search.what.text().len();
        self.search.what.select(0, end);
        self.side = Side::Search;
        self.prefs.sidebar = true;
        self.focus = Focus::Search;
        if self.search.done_for.as_ref() != Some(&self.search.query()) {
            self.run_search();
        }
    }
    pub fn run_search(&mut self) {
        self.search.due = None;
        let q = self.search.query();
        let generation = self.search.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.search.done_for = Some(q.clone());
        self.search.error = None;
        self.search.scroll = 0.0;
        let Some(root) = self.base().filter(|_| !q.text.is_empty()) else {
            self.search.results.clear();
            self.search.running = None;
            return;
        };
        if self.synchronous {
            let r = files::search(&root, &q, &|| false);
            self.take_results(r);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let current = self.search.generation.clone();
        std::thread::spawn(move || {
            let r = files::search(&root, &q, &|| current.load(Ordering::SeqCst) != generation);
            let _ = tx.send(r);
        });
        self.search.running = Some(rx);
    }
    fn take_results(&mut self, r: Result<(Vec<FileHits>, bool), String>) {
        match r {
            Ok((results, cut)) => {
                self.search.results = results;
                self.search.cut = cut;
            }
            Err(e) => {
                self.search.results.clear();
                self.search.error = Some(e);
            }
        }
    }
    /// Go to a line and column (from zero), selecting `len` characters.
    pub fn go_to(&mut self, line: usize, column: usize, len: usize) {
        if let Some(t) = self.tab_mut() {
            let a = t.ed.offset(line, column);
            let b = t.ed.offset(line, column + len);
            t.ed.select(a, b);
            t.follow = true;
        }
        self.focus = Focus::Text;
    }

    // ---- the file picker ----
    /// Open a file (`Mode::Open`), a folder (`folder`) or choose where a tab is saved: in the file picker, or by
    /// typing the path when there is none.
    pub(crate) fn choose_path(&mut self, mode: Mode, folder: bool) {
        let Some(program) = self.picker.clone() else { return self.open_palette(mode) };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut r = match &mode {
            Mode::SaveAs(id) => {
                let Some(i) = self.index_of(*id) else { return };
                let tab = &self.tabs[i];
                let mut r = picker::Request::save("Save as", &tab.name());
                r.dir = tab.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
                r
            }
            _ if folder => picker::Request::folder("Open a folder"),
            _ => picker::Request { accept: "Open".into(), ..picker::Request::open("Open a file") },
        };
        r.dir = r.dir.or_else(|| self.base()).or(home);
        match Picking::start_with(&program, &r) {
            Ok(p) => {
                (self.palette, self.browsing) = (None, Some((mode, p)));
                self.say("Choose in the window that opened");
            }
            Err(e) => {
                self.open_palette(mode);
                self.say(e);
            }
        }
    }
    /// The picker answered.
    fn browsed(&mut self) -> bool {
        let Some(answer) = self.browsing.as_mut().and_then(|b| b.1.poll()) else { return false };
        let Some((mode, _)) = self.browsing.take() else { return false };
        self.status = None;
        let Some(path) = answer.and_then(|a| a.paths().into_iter().next()) else { return true };
        match mode {
            // the picker has already asked about replacing what is there
            Mode::SaveAs(id) => {
                if let Some(i) = self.index_of(id) {
                    self.activate(i);
                }
                self.save_as(id, path);
            }
            _ if path.is_dir() => self.open_folder(&path),
            _ => self.open(&path),
        }
        true
    }

    // ---- the palette ----
    pub fn open_palette(&mut self, mode: Mode) {
        let seed = match &mode {
            Mode::Rename(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            Mode::Open | Mode::SaveAs(_) => {
                let dir = self.base().or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| "/".into());
                let name = match &mode {
                    Mode::SaveAs(id) => self.index_of(*id).map(|i| self.tabs[i].name()).unwrap_or_default(),
                    _ => String::new(),
                };
                format!("{}/{name}", dir.display().to_string().trim_end_matches('/'))
            }
            _ => String::new(),
        };
        let files = if mode == Mode::Files { self.base().map(|b| files::walk(&b, files::MAX_WALK)).unwrap_or_default() } else { vec![] };
        let mut input = field(&seed);
        let end = seed.len();
        match &mode {
            // select the name without its ending, ready to be typed over
            Mode::Rename(_) => {
                let stem = seed.rfind('.').filter(|&i| i > 0).unwrap_or(end);
                input.select(0, stem);
            }
            Mode::SaveAs(_) => {
                let from = seed.rfind('/').map_or(0, |i| i + 1);
                input.select(from, end);
            }
            _ => input.select(end, end),
        }
        self.palette = Some(Palette { mode, input, items: vec![], selected: 0, scroll: 0, made_for: None, files });
        self.refresh_palette();
    }
    /// The command palette: quick open starting with `>`.
    pub fn open_commands(&mut self) {
        self.open_palette(Mode::Files);
        if let Some(p) = self.palette.as_mut() {
            p.input = field(">");
            p.input.select(1, 1);
        }
        self.refresh_palette();
    }
    pub fn refresh_palette(&mut self) {
        let base = self.base();
        let open: Vec<PathBuf> = self.tabs.iter().rev().filter_map(|t| t.path.clone()).collect();
        let lines = self.tab().map_or(0, |t| t.ed.line_count());
        let Some(p) = self.palette.as_mut() else { return };
        let text = p.input.text().to_string();
        if p.made_for.as_ref() == Some(&text) {
            return;
        }
        p.made_for = Some(text.clone());
        p.selected = 0;
        p.scroll = 0;
        let mut items = vec![];
        let ranked = |mut v: Vec<(i32, Item)>| {
            v.sort_by(|a, b| b.0.cmp(&a.0));
            v.into_iter().take(200).map(|x| x.1).collect::<Vec<_>>()
        };
        match &p.mode {
            Mode::Files if text.starts_with('>') => {
                let q = &text[1..];
                items = ranked(commands::COMMANDS.iter().filter_map(|c| files::fuzzy(q, c.title).map(|s| (if q.trim().is_empty() { 0 } else { s }, Item { label: c.title.into(), detail: c.keys.into(), pick: Pick::Command(c.cmd) }))).collect());
            }
            Mode::Files if text.starts_with(':') => {
                let mut parts = text[1..].split([':', ',']).map(|s| s.trim().parse::<usize>().ok());
                let line = parts.next().flatten();
                let column = parts.next().flatten().unwrap_or(1);
                match line {
                    Some(l) => items.push(Item { label: format!("Go to line {}", l.clamp(1, lines.max(1))), detail: String::new(), pick: Pick::Line(l.saturating_sub(1), column.saturating_sub(1)) }),
                    None => items.push(Item { label: format!("Type a line number from 1 to {}", lines.max(1)), detail: String::new(), pick: Pick::Complete(":".into()) }),
                }
            }
            Mode::Files => {
                let rel = |f: &Path| base.as_ref().and_then(|b| f.strip_prefix(b).ok()).map(|r| r.display().to_string()).unwrap_or_else(|| f.display().to_string());
                let item = |f: &Path| {
                    let r = rel(f);
                    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let dir = r.strip_suffix(&name).unwrap_or("").trim_end_matches('/').to_string();
                    Item { label: name, detail: dir, pick: Pick::File(f.to_path_buf()) }
                };
                if text.is_empty() {
                    // open files first, newest first
                    items = open.iter().map(|f| item(f)).chain(p.files.iter().filter(|f| !open.contains(f)).take(200).map(|f| item(f))).collect();
                } else {
                    items = ranked(p.files.iter().filter_map(|f| files::fuzzy(&text, &rel(f)).map(|s| (s + if open.contains(f) { 6 } else { 0 }, item(f)))).collect());
                }
            }
            Mode::Open | Mode::SaveAs(_) => {
                // complete the path being typed
                let (dir, part) = text.rsplit_once('/').map(|(d, p)| (if d.is_empty() { "/" } else { d }, p)).unwrap_or(("", text.as_str()));
                let dir = expand(dir);
                let selected_all = p.mode != Mode::Open && !p.input.primary().is_empty();
                let part_low = if selected_all { String::new() } else { part.to_lowercase() };
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    let mut list: Vec<(bool, String)> = entries.filter_map(Result::ok).map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned())).filter(|(_, n)| n.to_lowercase().starts_with(&part_low) && (!n.starts_with('.') || part.starts_with('.'))).collect();
                    list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
                    for (is_dir, name) in list.into_iter().take(200) {
                        let full = dir.join(&name);
                        items.push(Item { label: if is_dir { format!("{name}/") } else { name }, detail: String::new(), pick: if is_dir { Pick::Complete(format!("{}/", full.display())) } else { Pick::File(full) } });
                    }
                }
            }
            Mode::Language => {
                items = ranked(syntax::LANGUAGES.iter().enumerate().filter_map(|(i, l)| files::fuzzy(&text, l.name).map(|s| (if text.is_empty() { 0 } else { s }, Item { label: l.name.into(), detail: String::new(), pick: Pick::Language(i) }))).collect());
            }
            Mode::NewFile(_) | Mode::NewFolder(_) | Mode::Rename(_) => {}
        }
        p.items = items;
    }
    /// Enter in the palette.
    pub fn accept(&mut self) {
        let Some(p) = &self.palette else { return };
        let text = p.input.text().to_string();
        let chosen = p.items.get(p.selected).map(|i| i.pick.clone());
        let mode = p.mode.clone();
        match mode {
            Mode::NewFile(dir) | Mode::NewFolder(dir) if !text.trim().is_empty() => {
                let folder = matches!(self.palette.as_ref().map(|p| &p.mode), Some(Mode::NewFolder(_)));
                self.palette = None;
                self.create(&dir, &text, folder);
            }
            Mode::Rename(from) => {
                self.palette = None;
                self.rename(&from, text.trim());
            }
            Mode::SaveAs(id) => {
                // a folder highlighted while only a folder is typed: go into it; else save under the typed name
                let into = matches!(&chosen, Some(Pick::Complete(_))) && text.ends_with('/');
                match chosen {
                    Some(Pick::Complete(c)) if into => self.set_input(&c),
                    _ => {
                        let path = expand(&text);
                        if path.is_dir() {
                            return self.set_input(&format!("{}/", text.trim_end_matches('/')));
                        }
                        if path.file_name().is_none() || text.ends_with('/') || !path.is_absolute() {
                            return;
                        }
                        let exists = path.exists() && self.index_of(id).and_then(|i| self.tabs[i].path.as_deref()) != Some(path.as_path());
                        self.palette = None;
                        if exists {
                            // replacing another file is asked about like a change on disk
                            if let Some(i) = self.index_of(id) {
                                self.tabs[i].path = Some(path.clone());
                                self.tabs[i].disk = None;
                                self.save(id);
                            }
                        } else {
                            self.save_as(id, path);
                        }
                    }
                }
            }
            Mode::Open => match chosen {
                Some(Pick::Complete(c)) if !text.ends_with('/') => self.set_input(&c),
                Some(Pick::File(f)) if !text.ends_with('/') && !expand(&text).is_file() => {
                    self.palette = None;
                    self.open(&f);
                }
                Some(Pick::Complete(c)) if expand(&text).as_path() != Path::new(&text) => self.set_input(&c),
                other => {
                    let path = expand(&text);
                    if path.is_file() {
                        self.palette = None;
                        self.open(&path);
                    } else if path.is_dir() {
                        // Enter on a typed folder opens it as the workspace
                        self.palette = None;
                        self.open_folder(&PathBuf::from(path.display().to_string().trim_end_matches('/').to_string()));
                    } else if let Some(Pick::File(f)) = other {
                        self.palette = None;
                        self.open(&f);
                    }
                }
            },
            _ => match chosen {
                Some(Pick::File(f)) => {
                    self.palette = None;
                    self.open(&f);
                }
                Some(Pick::Command(c)) => {
                    self.palette = None;
                    self.run(c);
                }
                Some(Pick::Line(l, c)) => {
                    self.palette = None;
                    self.go_to(l, c, 0);
                }
                Some(Pick::Complete(c)) => self.set_input(&c),
                Some(Pick::Language(i)) => {
                    self.palette = None;
                    if let Some(t) = self.tab_mut() {
                        t.set_language(&syntax::LANGUAGES[i]);
                    }
                }
                None => {}
            },
        }
        self.refresh_palette();
    }
    fn set_input(&mut self, text: &str) {
        if let Some(p) = self.palette.as_mut() {
            p.input = field(text);
            p.input.select(text.len(), text.len());
        }
        self.refresh_palette();
    }

    // ---- keys ----
    fn clipboard_out(&mut self, o: Outcome, into: Focus) {
        match o {
            Outcome::Copy(text, linewise) => {
                self.clip = Some((text.clone(), linewise));
                self.requests.push(Request::Copy(text));
            }
            Outcome::Paste => {
                self.paste_into = into;
                self.requests.push(Request::Paste);
            }
            _ => {}
        }
    }
    fn dialog_key(&mut self, key: Key, m: Mods) {
        let Some(d) = self.dialog.as_mut() else { return };
        let n = d.buttons.len();
        match key {
            Key::Escape => self.answer("Cancel"),
            Key::Enter | Key::Char(' ') => {
                let b = d.buttons[d.focused];
                self.answer(b);
            }
            Key::Right | Key::Tab if !m.shift => d.focused = (d.focused + 1) % n,
            Key::Left | Key::Tab => d.focused = (d.focused + n - 1) % n,
            _ => {}
        }
    }
    fn palette_key(&mut self, key: Key, m: Mods) {
        let Some(p) = self.palette.as_mut() else { return };
        let n = p.items.len();
        match key {
            Key::Escape => self.palette = None,
            Key::Enter => self.accept(),
            Key::Down if n > 0 => p.selected = (p.selected + 1) % n,
            Key::Up if n > 0 => p.selected = (p.selected + n - 1) % n,
            Key::PageDown if n > 0 => p.selected = (p.selected + 10).min(n - 1),
            Key::PageUp => p.selected = p.selected.saturating_sub(10),
            Key::Tab => {
                if let Some(Pick::Complete(c)) = p.items.get(p.selected).map(|i| i.pick.clone()) {
                    self.set_input(&c);
                } else if let Some(Pick::File(f)) = p.items.get(p.selected).map(|i| i.pick.clone()) {
                    if matches!(p.mode, Mode::Open | Mode::SaveAs(_)) {
                        self.set_input(&f.display().to_string());
                    }
                }
            }
            // Ctrl+P again moves down the list, as in VS Code
            Key::Char('p') if m.ctrl && n > 0 => p.selected = (p.selected + 1) % n,
            _ => {
                let o = field_key(&mut p.input, key, m);
                self.clipboard_out(o, Focus::Text);
                self.refresh_palette();
            }
        }
    }
    /// Keys that work wherever the keyboard is. Returns true if used.
    fn global_key(&mut self, key: Key, m: Mods) -> bool {
        if std::mem::take(&mut self.chord) {
            self.status = None;
            match key {
                Key::Char('o' | 'O') => self.run(Cmd::OpenFolder),
                Key::Char('s' | 'S') => self.run(Cmd::SaveAll),
                Key::Char('w' | 'W') => self.run(Cmd::CloseAll),
                _ => self.say("That key does not complete Ctrl+K"),
            }
            return true;
        }
        let Mods { ctrl, shift, alt } = m;
        if self.md.is_some() && ctrl && !alt && matches!(self.focus, Focus::Text) {
            if let Key::Char(c) = key {
                match (c.to_ascii_lowercase(), shift) {
                    ('b', false) => self.format(Format::Bold),
                    ('i', false) => self.format(Format::Italic),
                    ('v', true) => self.cycle_view(),
                    ('b', true) => self.run(Cmd::ToggleSidebar),
                    _ => {
                        self.sync_preview();
                        return self.other_global_key(key, m);
                    }
                }
                return true;
            }
        }
        self.other_global_key(key, m)
    }
    fn other_global_key(&mut self, key: Key, m: Mods) -> bool {
        let Mods { ctrl, shift, alt } = m;
        let cmd = match key {
            Key::F(1) => Cmd::Palette,
            Key::F(3) if shift => Cmd::FindPrevious,
            Key::F(3) => Cmd::FindNext,
            Key::F(2) if self.focus == Focus::Tree => Cmd::Rename,
            Key::Tab if ctrl && shift => Cmd::PrevTab,
            Key::Tab if ctrl => Cmd::NextTab,
            Key::PageDown if ctrl => Cmd::NextTab,
            Key::PageUp if ctrl => Cmd::PrevTab,
            Key::Enter if alt && self.find.is_some() && !ctrl => Cmd::SelectMatches,
            Key::Enter if ctrl && alt && self.find.is_some() => Cmd::ReplaceAll,
            Key::Char(d @ '1'..='9') if alt && !ctrl => {
                self.activate(d as usize - '1' as usize);
                return true;
            }
            Key::Char(c) if alt && !ctrl => match c.to_ascii_lowercase() {
                'z' => Cmd::ToggleWrap,
                'c' if self.focus == Focus::Find || self.focus == Focus::Search => Cmd::ToggleCase,
                'w' if self.focus == Focus::Find || self.focus == Focus::Search => Cmd::ToggleWord,
                'r' if self.focus == Focus::Find || self.focus == Focus::Search => Cmd::ToggleRegex,
                _ => return false,
            },
            Key::Char(c) if ctrl && !alt => match (c.to_ascii_lowercase(), shift) {
                ('n', false) => Cmd::New,
                ('o', false) => Cmd::Open,
                ('s', false) => Cmd::Save,
                ('s', true) => Cmd::SaveAs,
                ('w', false) => Cmd::Close,
                ('w', true) | ('q', false) => Cmd::Quit,
                ('t', true) => Cmd::ReopenClosed,
                ('f', false) => Cmd::Find,
                ('h', false) => Cmd::Replace,
                ('f', true) => Cmd::SearchFiles,
                ('p', false) if self.md.is_some() => Cmd::Print,
                ('p', false) => Cmd::QuickOpen,
                ('p', true) => Cmd::Palette,
                ('g', false) => Cmd::GotoLine,
                ('b', false) => Cmd::ToggleSidebar,
                ('e', true) => Cmd::Explorer,
                ('v', true) => Cmd::Preview,
                ('1', true) | ('!', _) => Cmd::ReplaceOne,
                ('`', _) => Cmd::Terminal,
                ('=' | '+', _) => Cmd::ZoomIn,
                ('-' | '_', _) => Cmd::ZoomOut,
                ('0', false) => Cmd::ZoomReset,
                ('\\' | '|', true) => Cmd::JumpBracket,
                ('k', false) => {
                    self.chord = true;
                    self.say("Ctrl+K pressed: O opens a folder, S saves all, W closes all");
                    return true;
                }
                _ => return false,
            },
            _ => return false,
        };
        self.run(cmd);
        true
    }
    pub fn handle_key(&mut self, key: Key, m: Mods) {
        if self.dialog.is_some() {
            return self.dialog_key(key, m);
        }
        if self.menu.is_some() {
            self.menu = None;
            if key == Key::Escape {
                return;
            }
        }
        if self.palette.is_some() {
            return self.palette_key(key, m);
        }
        if self.global_key(key, m) {
            return;
        }
        match self.focus {
            Focus::Find | Focus::Replace => {
                let replacing = self.focus == Focus::Replace;
                let Some(f) = self.find.as_mut() else { return self.focus = Focus::Text };
                match key {
                    Key::Escape => self.close_find(),
                    Key::Enter if replacing => self.replace_one(),
                    Key::Enter => self.find_step(m.shift),
                    Key::Down => self.find_step(false),
                    Key::Up => self.find_step(true),
                    Key::Tab if f.replacing => self.focus = if replacing { Focus::Find } else { Focus::Replace },
                    Key::Tab => {}
                    _ => {
                        let box_ = if replacing { &mut f.with } else { &mut f.what };
                        let before = box_.revision;
                        let o = field_key(box_, key, m);
                        let typed = box_.revision != before;
                        let into = self.focus;
                        self.clipboard_out(o, into);
                        if typed && !replacing {
                            self.find_nearest();
                        }
                    }
                }
            }
            Focus::Search => match key {
                Key::Escape => self.focus = Focus::Text,
                Key::Enter => self.run_search(),
                _ => {
                    let before = self.search.what.revision;
                    let o = field_key(&mut self.search.what, key, m);
                    if self.search.what.revision != before {
                        self.search.due = Some(Instant::now() + Duration::from_millis(350));
                    }
                    self.clipboard_out(o, Focus::Search);
                }
            },
            Focus::Tree => self.tree_key(key, m),
            Focus::Text => self.text_key(key, m),
        }
    }
    fn tree_key(&mut self, key: Key, m: Mods) {
        let at = self.tree_selected.as_ref().and_then(|s| self.tree.iter().position(|r| &r.path == s));
        let row = at.map(|i| (self.tree[i].path.clone(), self.tree[i].dir));
        match key {
            Key::Escape => self.focus = Focus::Text,
            Key::Up | Key::Down => {
                let n = self.tree.len();
                if n > 0 {
                    let i = match (at, key) {
                        (None, _) => 0,
                        (Some(i), Key::Up) => i.saturating_sub(1),
                        (Some(i), _) => (i + 1).min(n - 1),
                    };
                    self.tree_selected = Some(self.tree[i].path.clone());
                    self.reveal_tree_row(i);
                }
            }
            Key::Right | Key::Left => {
                if let Some((p, true)) = row {
                    if (key == Key::Right) != self.expanded.contains(&p) {
                        self.toggle_folder(&p);
                    }
                }
            }
            Key::Enter => match row {
                Some((p, true)) => self.toggle_folder(&p),
                Some((p, false)) => self.open(&p),
                None => {}
            },
            Key::Delete => self.run(Cmd::Delete),
            Key::Char('n') if m.ctrl => self.run(Cmd::NewFile),
            _ => {}
        }
    }
    fn text_key(&mut self, key: Key, m: Mods) {
        if self.md.as_ref().is_some_and(|v| v.view == MdView::Preview) {
            // reading: keys scroll the preview
            let page = (self.preview_area().h - 60.0).max(40.0);
            if let Some(v) = self.md.as_mut() {
                v.scroll += match key {
                    Key::Up => -44.0,
                    Key::Down => 44.0,
                    Key::PageUp => -page,
                    Key::PageDown | Key::Char(' ') => page,
                    Key::Home => -1e9,
                    Key::End => 1e9,
                    _ => 0.0,
                };
                v.scroll = v.scroll.max(0.0);
            }
            return;
        }
        self.sync_preview();
        let page = ((self.editor_area().h / self.cell.1) as usize).max(3);
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        t.follow = true;
        // looking, selecting and copying are always allowed
        let changes = matches!(key, Key::Enter | Key::Backspace | Key::Delete | Key::Tab)
            || matches!(key, Key::Char(c) if !m.ctrl || matches!(c.to_ascii_lowercase(), 'x' | 'v' | 'z' | 'y' | '/' | ']' | '[' | 'k'))
            || (m.alt && matches!(key, Key::Up | Key::Down) && !m.ctrl);
        if t.read_only.is_some() && changes {
            return self.say("This file is open for reading only");
        }
        // Ctrl+Up/Down scroll without moving the caret
        if m.ctrl && !m.alt && !m.shift && matches!(key, Key::Up | Key::Down) {
            t.follow = false;
            t.scroll.1 = (t.scroll.1 + if key == Key::Up { -self.cell.1 } else { self.cell.1 }).max(0.0);
            return;
        }
        if t.visual_key(key, m, page) {
            return;
        }
        if key == Key::Escape && t.ed.selections().len() == 1 && t.ed.primary().is_empty() {
            self.find = None;
            return;
        }
        let o = edit::apply_key(&mut t.ed, key, m, page);
        self.clipboard_out(o, Focus::Text);
    }
}

/// `~` and relative paths as the shell would read them.
pub fn expand(p: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into());
    if p == "~" || p.is_empty() {
        home
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

impl Program for App {
    /// Files dropped on the editor are opened.
    fn dropped(&mut self, paths: Vec<std::path::PathBuf>) {
        for p in paths.iter().filter(|p| p.is_file()).take(20) {
            self.open(p);
        }
    }
    fn app_id(&self) -> &'static str {
        if self.md.is_some() { "glass-markdown" } else { "glass-editor" }
    }
    fn title(&self) -> String {
        let name = if self.md.is_some() { "Markdown Editor" } else { "Editor" };
        match self.tab() {
            Some(t) => format!("{}{} — {name}", if t.is_dirty() { "● " } else { "" }, t.name()),
            None => self.root.as_ref().and_then(|r| r.file_name()).map_or(name.into(), |n| format!("{} — {name}", n.to_string_lossy())),
        }
    }
    fn initial_size(&self) -> (f32, f32) {
        (1120.0, 740.0)
    }
    fn theme(&mut self, s: &Settings) {
        self.tokens = Tokens::from_settings(s);
    }
    fn render(&mut self, c: &mut Canvas) {
        self.track_place();
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.moved(x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, mods: Mods) {
        self.pressed(button, x, y, mods);
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {
        self.drag = None;
    }
    fn wheel(&mut self, lines: f32, sideways: f32, mods: Mods) {
        self.scrolled(lines, sideways, mods);
    }
    fn key(&mut self, key: Key, mods: Mods) {
        // Alt+Left / Alt+Right, like the mouse's side buttons
        if mods.alt && !mods.ctrl && !mods.shift && matches!(key, Key::Left | Key::Right) && self.dialog.is_none() && self.palette.is_none() {
            return self.go_history(key == Key::Right);
        }
        self.handle_key(key, mods);
        self.refresh_matches();
    }
    fn paste(&mut self, text: Option<String>) {
        let own = self.clip.clone();
        let Some(text) = text.or_else(|| own.as_ref().map(|c| c.0.clone())) else { return };
        let linewise = own.is_some_and(|c| c.1 && c.0 == text);
        let one_line = |s: &str| s.lines().next().unwrap_or("").to_string();
        if let Some(p) = self.palette.as_mut() {
            p.input.paste(&one_line(&text), false);
            return self.refresh_palette();
        }
        match self.paste_into {
            Focus::Find | Focus::Replace => {
                let replacing = self.paste_into == Focus::Replace;
                if let Some(f) = self.find.as_mut() {
                    if replacing { &mut f.with } else { &mut f.what }.paste(&one_line(&text), false);
                    if !replacing {
                        self.find_nearest();
                    }
                }
            }
            Focus::Search => {
                self.search.what.paste(&one_line(&text), false);
                self.run_search();
            }
            _ => {
                if let Some(t) = self.tabs.get_mut(self.active).filter(|t| t.read_only.is_none()) {
                    t.ed.paste(&text, linewise);
                    t.follow = true;
                }
                self.refresh_matches();
            }
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        let mut changed = self.browsed();
        if let Some(rx) = &self.search.running {
            if let Ok(r) = rx.try_recv() {
                self.search.running = None;
                self.take_results(r);
                changed = true;
            }
        }
        if self.search.due.is_some_and(|d| Instant::now() >= d) {
            self.run_search();
            changed = true;
        }
        if self.checked.elapsed() >= Duration::from_millis(900) {
            self.checked = Instant::now();
            changed |= self.check_disk();
            self.write_backups();
            let before: Vec<PathBuf> = self.tree.iter().map(|r| r.path.clone()).collect();
            self.refresh_tree();
            changed |= before.len() != self.tree.len() || before.iter().zip(&self.tree).any(|(a, b)| *a != b.path);
        }
        if self.status.as_ref().is_some_and(|s| s.1.elapsed() >= Duration::from_secs(5)) && !self.chord {
            self.status = None;
            changed = true;
        }
        let busy = self.search.running.is_some() || self.search.due.is_some() || self.drag.is_some() || self.browsing.is_some();
        (changed, Duration::from_millis(if busy { 40 } else { 900 }))
    }
    fn close(&mut self) -> bool {
        self.quit()
    }
    fn focus(&mut self, focused: bool) {
        if focused {
            self.check_disk();
        } else {
            self.write_backups();
        }
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
