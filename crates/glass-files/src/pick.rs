//! Files as the file picker: opened by other programs (through the desktop portal) and by Nacre's own apps to choose
//! files or folders, or to say where to save. The window is Files, with a bar at the bottom that answers.
use crate::model::Kind;
use crate::{Files, Focus, Key, Mods, dialogs};
use glass_ui::picker::{Answer, Mode, Request};
use glass_ui::{Canvas, Rect};
use std::path::PathBuf;

/// The height of the bar that answers.
pub const BAR_H: f32 = 58.0;

pub struct Choosing {
    pub request: Request,
    /// The file name being saved.
    pub name: dialogs::TextField,
    pub filter: usize,
    /// Once decided: what was chosen, or `None` for cancelled.
    pub done: Option<Option<Answer>>,
    /// An existing file waiting for a second "yes" before it is replaced.
    pub replace: Option<PathBuf>,
}

impl Files {
    pub fn choose(&mut self, request: Request) {
        if let Some(d) = request.dir.clone().filter(|d| d.is_dir()) {
            if d != self.b().dir {
                self.navigate(d);
            }
        }
        let mut name = dialogs::TextField::default();
        name.set(&request.name);
        name.select_stem();
        let save = request.mode == Mode::Save;
        let filter = request.filter;
        self.choosing = Some(Choosing { request, name, filter, done: None, replace: None });
        self.apply_filter();
        self.focus = if save { Focus::Name } else { Focus::List };
    }
    pub fn choose_h(&self) -> f32 {
        if self.choosing.is_some() { BAR_H } else { 0.0 }
    }
    /// Show only what can be chosen: folders, and the files of the selected kind.
    pub(crate) fn apply_filter(&mut self) {
        let Some(c) = &self.choosing else { return };
        let only = c.request.filters.get(c.filter).map(|f| f.patterns.clone());
        let folders = c.request.mode == Mode::Folder;
        for t in &mut self.tabs {
            t.b.only = only.clone();
            t.b.folders_only = folders;
            t.b.select_none();
        }
    }
    fn finish(&mut self, paths: Vec<PathBuf>) {
        if let Some(c) = self.choosing.as_mut() {
            c.done = Some(Some(Answer::of(&paths, c.filter)));
            self.quit = true;
        }
    }
    pub fn cancel_choosing(&mut self) {
        if let Some(c) = self.choosing.as_mut() {
            c.done = Some(None);
            self.quit = true;
        }
    }
    /// The words on the accepting button.
    pub fn accept_label(&self) -> String {
        let Some(c) = &self.choosing else { return String::new() };
        if c.replace.is_some() {
            return "Replace".into();
        }
        // some toolkits mark the key to press with "_"
        let own = c.request.accept.replace('_', "");
        if !own.is_empty() {
            return own;
        }
        match c.request.mode {
            Mode::Open => "Open",
            Mode::Save => "Save",
            Mode::Folder => "Choose folder",
        }
        .into()
    }
    /// The accepting button (or Enter).
    pub fn accept(&mut self) {
        let Some(c) = &self.choosing else { return };
        let (mode, multiple, typed) = (c.request.mode, c.request.multiple, c.name.text.trim().to_string());
        let asked = c.replace.clone();
        if self.b().kind == Kind::Trash {
            self.status = Some("Choose something outside the Trash".into());
            return;
        }
        let selected = self.b().selection();
        match mode {
            Mode::Open => {
                let files: Vec<PathBuf> = selected.iter().filter(|e| !e.is_dir).map(|e| e.path.clone()).collect();
                if !files.is_empty() {
                    self.finish(if multiple { files } else { files.into_iter().take(1).collect() });
                } else if let Some(dir) = selected.first().filter(|e| e.is_dir) {
                    let d = dir.path.clone();
                    self.navigate(d);
                } else {
                    self.status = Some("Choose a file first".into());
                }
            }
            Mode::Folder => {
                let mut dirs: Vec<PathBuf> = selected.iter().filter(|e| e.is_dir).map(|e| e.path.clone()).collect();
                if dirs.is_empty() {
                    dirs = vec![self.b().dir.clone()];
                }
                self.finish(if multiple { dirs } else { dirs.into_iter().take(1).collect() });
            }
            Mode::Save => {
                if typed.is_empty() {
                    self.status = Some("Give the file a name".into());
                    return;
                }
                let Some(path) = self.resolve_typed(&typed) else { return };
                if path.is_dir() {
                    self.navigate(path);
                    if let Some(c) = self.choosing.as_mut() {
                        c.name.set("");
                    }
                    self.focus = Focus::Name;
                } else if !path.parent().is_some_and(|d| d.is_dir()) {
                    self.status = Some("That folder does not exist".into());
                } else if path.symlink_metadata().is_ok() && asked.as_ref() != Some(&path) {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.status = Some(format!("“{name}” exists. Press Replace to write over it."));
                    if let Some(c) = self.choosing.as_mut() {
                        c.replace = Some(path);
                    }
                } else {
                    self.finish(vec![path]);
                }
            }
        }
    }
    /// A double click or Enter on item `i` while choosing. True when it was dealt with.
    pub(crate) fn choose_activate(&mut self, i: usize) -> bool {
        let Some(mode) = self.choosing.as_ref().map(|c| c.request.mode) else { return false };
        let Some(e) = self.b().visible().get(i).map(|e| (*e).clone()) else { return true };
        if e.is_dir {
            self.navigate(e.path);
            if mode == Mode::Save {
                self.focus = Focus::List;
            }
        } else {
            self.b_mut().select(i);
            self.name_from_selection();
            self.accept();
        }
        true
    }
    /// When saving, choosing an existing file offers its name.
    pub(crate) fn name_from_selection(&mut self) {
        if self.choosing.as_ref().is_none_or(|c| c.request.mode != Mode::Save) {
            return;
        }
        let Some(name) = self.b().cursor().filter(|e| !e.is_dir && self.b().selected.contains(&e.path)).map(|e| e.name.clone()) else { return };
        if let Some(c) = self.choosing.as_mut() {
            if c.name.text != name {
                c.name.set(&name);
                c.replace = None;
            }
        }
    }
    pub(crate) fn name_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Enter => self.accept(),
            Key::Escape => self.cancel_choosing(),
            Key::Tab => self.focus = Focus::List,
            k => {
                if let Some(c) = self.choosing.as_mut() {
                    let before = c.name.text.clone();
                    c.name.key(&k, m);
                    if c.name.text != before {
                        c.replace = None;
                        self.status = None;
                    }
                }
            }
        }
    }
    pub(crate) fn choose_control(&mut self, hit: &str) {
        match hit {
            "choose-accept" => self.accept(),
            "choose-cancel" => self.cancel_choosing(),
            "choose-name" => self.focus = Focus::Name,
            "choose-filter" => {
                if let Some(c) = self.choosing.as_mut() {
                    c.filter = (c.filter + 1) % c.request.filters.len().max(1);
                }
                self.apply_filter();
            }
            _ => {}
        }
    }
    pub(crate) fn draw_choosing(&mut self, c: &mut Canvas) {
        let Some(ch) = &self.choosing else { return };
        let mode = ch.request.mode;
        let kind = (ch.request.filters.len() > 0).then(|| (ch.request.filters[ch.filter.min(ch.request.filters.len() - 1)].name.clone(), ch.request.filters.len()));
        let t = self.tokens.clone();
        let (sw, top) = (self.sidebar_w(), self.h - crate::STATUS_H - BAR_H);
        let bar = Rect::new(sw, top, self.w - sw, BAR_H);
        c.fill_rrect(Rect::new(bar.x, bar.y, bar.w, 1.0), 0.0, t.wash(36));
        let y = bar.y + 12.0;
        let label = self.accept_label();
        let aw = (c.text_width(&label, 13.0, true) + 34.0).clamp(92.0, 200.0);
        let accept = Rect::new(bar.right() - 14.0 - aw, y, aw, 34.0);
        let cancel = Rect::new(accept.x - 100.0, y, 92.0, 34.0);
        for (r, hit, words, primary) in [(cancel, "choose-cancel", "Cancel".to_string(), false), (accept, "choose-accept", label, true)] {
            let hov = r.contains(self.mx, self.my);
            c.fill_rrect(r, 9.0, if primary { t.accent } else if hov { t.control_hover } else { t.control_fill });
            let words = c.ellipsize(&words, 13.0, true, r.w - 12.0);
            let tw = c.text_width(&words, 13.0, true);
            c.text(r.x + (r.w - tw) / 2.0, r.y + 22.0, &words, 13.0, true, if primary { t.accent_text } else { t.text });
            self.hits.push((hit.into(), r));
        }
        let mut left = bar.x + 14.0;
        let mut right = cancel.x - 12.0;
        if let Some((kind, n)) = kind {
            let kw = if mode == Mode::Save { 150.0f32 } else { 240.0 }.min((right - left) * if mode == Mode::Save { 0.35 } else { 1.0 }).max(60.0);
            let r = Rect::new(right - kw, y, kw, 34.0);
            let words = c.ellipsize(&if n > 1 { format!("{kind}  ▾") } else { kind }, 12.5, false, r.w - 20.0);
            if n > 1 {
                c.fill_rrect(r, 9.0, if r.contains(self.mx, self.my) { t.control_hover } else { t.control_fill });
                self.hits.push(("choose-filter".into(), r));
            }
            c.text(r.x + 10.0, r.y + 22.0, &words, 12.5, false, t.text);
            right = r.x - 12.0;
        }
        if mode == Mode::Save {
            let w = c.text(left, y + 22.0, "Name", 12.5, true, t.text_dim);
            left += w + 10.0;
            let field = Rect::new(left, y, (right - left).max(60.0), 34.0);
            let focused = self.focus == Focus::Name;
            if let Some(ch) = self.choosing.as_mut() {
                ch.name.draw(c, field, &t, focused, "File name");
            }
            self.hits.push(("choose-name".into(), field));
        } else {
            let words = match mode {
                Mode::Folder => format!("In {}", self.b().dir.display()),
                _ => match self.b().selection().iter().filter(|e| !e.is_dir).count() {
                    0 => "Choose a file".into(),
                    1 => self.b().selection().iter().find(|e| !e.is_dir).map(|e| e.name.clone()).unwrap_or_default(),
                    n => format!("{n} files chosen"),
                },
            };
            let words = c.ellipsize(&words, 12.5, false, (right - left).max(0.0));
            c.text(left, y + 22.0, &words, 12.5, false, t.text_dim);
        }
    }
}
