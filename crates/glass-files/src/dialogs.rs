//! Questions and forms over the window: names, confirmations, conflicts, passwords and properties.
use super::*;
use crate::ops::{Answer, Job, Resolve};
use glass_ui::Canvas;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::Mutex;

/// A one-line text field.
#[derive(Clone, Debug, Default)]
pub struct TextField {
    pub text: String,
    /// Byte position of the cursor.
    pub cursor: usize,
    /// Selected from the start up to here (typing replaces it).
    pub selected: usize,
    /// Show dots (passwords).
    pub secret: bool,
}
impl TextField {
    pub fn set(&mut self, s: &str) {
        self.text = s.to_string();
        self.cursor = s.len();
        self.selected = 0;
    }
    pub fn select_all(&mut self) {
        self.selected = self.text.len();
        self.cursor = self.text.len();
    }
    /// Select the name without its extension (what renaming usually changes).
    pub fn select_stem(&mut self) {
        let end = self.text.rfind('.').filter(|&i| i > 0).unwrap_or(self.text.len());
        self.selected = end;
        self.cursor = end;
    }
    fn replace_selection(&mut self) -> bool {
        if self.selected == 0 {
            return false;
        }
        self.text.replace_range(..self.selected.min(self.text.len()), "");
        self.cursor = 0;
        self.selected = 0;
        true
    }
    fn prev(&self) -> usize {
        self.text[..self.cursor].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
    }
    fn next(&self) -> usize {
        self.text[self.cursor..].chars().next().map(|c| self.cursor + c.len_utf8()).unwrap_or(self.cursor)
    }
    pub fn key(&mut self, k: &Key, m: Mods) {
        match k {
            Key::Char(s) if m.ctrl && s.eq_ignore_ascii_case("a") => self.select_all(),
            Key::Char(s) if !m.ctrl && !m.alt => {
                self.replace_selection();
                let s: String = s.chars().filter(|c| !c.is_control()).collect();
                if self.text.len() + s.len() <= 4096 {
                    self.text.insert_str(self.cursor, &s);
                    self.cursor += s.len();
                }
            }
            Key::Backspace => {
                if !self.replace_selection() && self.cursor > 0 {
                    let p = self.prev();
                    self.text.replace_range(p..self.cursor, "");
                    self.cursor = p;
                }
            }
            Key::Delete => {
                if !self.replace_selection() && self.cursor < self.text.len() {
                    let n = self.next();
                    self.text.replace_range(self.cursor..n, "");
                }
            }
            Key::Left => {
                self.cursor = if self.selected > 0 { 0 } else { self.prev() };
                self.selected = 0;
            }
            Key::Right => {
                self.cursor = if self.selected > 0 { self.selected } else { self.next() };
                self.selected = 0;
            }
            Key::Home => (self.cursor, self.selected) = (0, 0),
            Key::End => (self.cursor, self.selected) = (self.text.len(), 0),
            _ => {}
        }
    }
    pub fn draw(&self, c: &mut Canvas, r: Rect, t: &Tokens, focused: bool, placeholder: &str) {
        c.fill_rrect(r, 8.0, if t.opaque { t.opaque_field } else { t.wash(24) });
        c.stroke_rrect(r.inset(0.5), 8.0, if focused { 1.8 } else { 1.0 }, if focused { t.accent } else { t.wash(48) });
        c.push_clip(Rect::new(r.x + 6.0, r.y, r.w - 12.0, r.h));
        let shown = if self.secret { "•".repeat(self.text.chars().count()) } else { self.text.clone() };
        let before = if self.secret { "•".repeat(self.text[..self.cursor].chars().count()) } else { self.text[..self.cursor].to_string() };
        // scroll so the cursor stays in view
        let cw = c.text_width(&before, 14.0, false);
        let shift = (cw - (r.w - 28.0)).max(0.0);
        let x = r.x + 12.0 - shift;
        if focused && self.selected > 0 {
            let sel = if self.secret { "•".repeat(self.text[..self.selected].chars().count()) } else { self.text[..self.selected].to_string() };
            let w = c.text_width(&sel, 14.0, false);
            c.fill_rrect(Rect::new(x - 1.0, r.y + 6.0, w + 2.0, r.h - 12.0), 3.0, [t.accent[0], t.accent[1], t.accent[2], 120]);
        }
        if shown.is_empty() {
            c.text(r.x + 12.0, r.y + r.h / 2.0 + 5.0, placeholder, 13.0, false, t.text_dim);
        } else {
            c.text(x, r.y + r.h / 2.0 + 5.0, &shown, 14.0, false, t.text);
        }
        if focused && self.selected == 0 {
            c.fill_rrect(Rect::new(x + cw + 0.5, r.y + 7.0, 1.5, r.h - 14.0), 0.7, t.text);
        }
        c.pop_clip();
    }
}

#[derive(Clone, Debug)]
pub enum NameAction {
    Rename(PathBuf),
    /// "Name" becomes "Name 1.ext", "Name 2.ext"...
    RenameMany(Vec<PathBuf>),
    NewFolder,
    NewFile { script: bool },
    Compress(Vec<PathBuf>),
}

#[derive(Clone, Debug)]
pub enum ConfirmAction {
    Delete(Vec<Entry>),
    EmptyTrash,
    Run(PathBuf),
}

pub struct Measured {
    pub bytes: u64,
    pub items: u64,
    pub done: bool,
}
pub struct Properties {
    pub entries: Vec<Entry>,
    pub size: Arc<Mutex<Measured>>,
    stop: Arc<AtomicBool>,
    pub mode: u32,
    pub owner: String,
    /// You may change permissions (you own it).
    pub changeable: bool,
    /// (type, default application's name)
    pub opens_with: Option<(String, Option<String>)>,
    pub error: Option<String>,
}
impl Drop for Properties {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub enum Dialog {
    Name { title: String, field: TextField, action: NameAction, error: Option<String>, format: archive::Format },
    Confirm { title: String, text: String, yes: String, action: ConfirmAction },
    Conflict { job: Job, source: PathBuf, target: PathBuf, all: bool },
    Password { archive: PathBuf, dest: PathBuf, field: TextField, wrong: bool },
    Props(Box<Properties>),
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}
fn field(text: &str) -> TextField {
    let mut f = TextField::default();
    f.set(text);
    f.select_all();
    f
}
impl Dialog {
    fn named(title: &str, text: &str, action: NameAction) -> Dialog {
        Dialog::Name { title: title.into(), field: field(text), action, error: None, format: archive::Format::Zip }
    }
    pub fn rename(e: &Entry) -> Dialog {
        let mut d = Dialog::named("Rename", &e.name, NameAction::Rename(e.path.clone()));
        if let (Dialog::Name { field, .. }, false) = (&mut d, e.is_dir) {
            field.select_stem();
        }
        d
    }
    pub fn rename_many(paths: Vec<PathBuf>) -> Dialog {
        let base = paths.first().map(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_default();
        Dialog::named(&format!("Rename {} items", paths.len()), &base, NameAction::RenameMany(paths))
    }
    pub fn new_folder() -> Dialog {
        Dialog::named("New folder", "New folder", NameAction::NewFolder)
    }
    pub fn new_file(name: &str, script: bool) -> Dialog {
        let mut d = Dialog::named(if script { "New script" } else { "New file" }, name, NameAction::NewFile { script });
        if let Dialog::Name { field, .. } = &mut d {
            field.select_stem();
        }
        d
    }
    pub fn compress(sel: &[Entry]) -> Dialog {
        let name = match sel {
            [e] if e.is_dir => e.name.clone(),
            [e] => Path::new(&e.name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| e.name.clone()),
            _ => sel.first().and_then(|e| e.path.parent()).map(name_of).unwrap_or_else(|| "Archive".into()),
        };
        Dialog::named("Compress", &name, NameAction::Compress(sel.iter().map(|e| e.path.clone()).collect()))
    }
    pub fn confirm_delete(sel: &[Entry], in_trash: bool) -> Dialog {
        let what = match sel {
            [e] => format!("“{}”", e.name),
            _ => ops::count(sel.len()),
        };
        Dialog::Confirm { title: "Delete for good?".into(), text: format!("{what} will be deleted{}. This cannot be undone.", if in_trash { " from the Trash" } else { "" }), yes: "Delete".into(), action: ConfirmAction::Delete(sel.to_vec()) }
    }
    pub fn confirm_empty(n: usize) -> Dialog {
        Dialog::Confirm { title: "Empty the Trash?".into(), text: format!("{} will be deleted for good. This cannot be undone.", ops::count(n)), yes: "Empty Trash".into(), action: ConfirmAction::EmptyTrash }
    }
    pub fn run_program(e: &Entry) -> Dialog {
        Dialog::Confirm { title: format!("Run “{}”?", e.name), text: "It is a program: running it lets it do anything you can. Only run programs you trust.".into(), yes: "Run".into(), action: ConfirmAction::Run(e.path.clone()) }
    }
    pub fn conflict(job: Job, source: PathBuf, target: PathBuf) -> Dialog {
        Dialog::Conflict { job, source, target, all: false }
    }
    pub fn password(archive: PathBuf, dest: PathBuf, wrong: bool) -> Dialog {
        let mut f = TextField { secret: true, ..Default::default() };
        f.set("");
        Dialog::Password { archive, dest, field: f, wrong }
    }
    pub fn properties(entries: Vec<Entry>, files: &Files) -> Dialog {
        let size = Arc::new(Mutex::new(Measured { bytes: 0, items: 0, done: false }));
        let stop = Arc::new(AtomicBool::new(false));
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let (s, st) = (size.clone(), stop.clone());
        let measure = move || {
            let (bytes, items) = ops::measure(&paths, &|| st.load(Ordering::Relaxed));
            *s.lock().unwrap() = Measured { bytes, items, done: true };
        };
        if files.synchronous {
            measure();
        } else {
            std::thread::spawn(measure);
        }
        let meta = entries.first().and_then(|e| std::fs::metadata(&e.path).ok());
        let mode = meta.as_ref().map(|m| m.permissions().mode() & 0o7777).unwrap_or(0);
        let uid = meta.as_ref().map(|m| m.uid()).unwrap_or(0);
        let me = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
        let owner = if uid == me { "You".to_string() } else { user_name(uid) };
        let opens_with = match entries.as_slice() {
            [e] if !e.is_dir => {
                let m = glass_ui::mime::mime_of(&e.path);
                let a = glass_ui::mime::Associations::load().default_for(&m, &files.apps, &glass_ui::mime::browser_id(&files.browser, &files.apps)).map(|a| a.name.clone());
                Some((m, a))
            }
            _ => None,
        };
        Dialog::Props(Box::new(Properties { changeable: (uid == me || me == 0) && entries.len() == 1 && entries[0].trashed.is_none(), entries, size, stop, mode, owner, opens_with, error: None }))
    }
}
fn user_name(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd").ok().and_then(|t| t.lines().find(|l| l.split(':').nth(2) == Some(&uid.to_string())).and_then(|l| l.split(':').next().map(str::to_string))).unwrap_or_else(|| format!("user {uid}"))
}

/// The permission bits shown, with their labels.
pub const BITS: [(&str, [u32; 3]); 3] = [("Owner", [0o400, 0o200, 0o100]), ("Group", [0o040, 0o020, 0o010]), ("Others", [0o004, 0o002, 0o001])];

impl Files {
    pub(crate) fn dialog_key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Escape => self.dialog_button("Cancel"),
            Key::Enter => {
                let primary = match &self.dialog {
                    Some(Dialog::Name { action: NameAction::Compress(_), .. }) => "Compress",
                    Some(Dialog::Name { .. }) | Some(Dialog::Password { .. }) => "OK",
                    // Enter on a conflict keeps both: nothing is lost by accident
                    Some(Dialog::Conflict { .. }) => "Keep both",
                    Some(Dialog::Confirm { .. }) => "Yes",
                    Some(Dialog::Props(_)) => "Close",
                    None => return,
                };
                self.dialog_button(primary);
            }
            k => match &mut self.dialog {
                Some(Dialog::Name { field, error, .. }) => {
                    field.key(&k, m);
                    *error = None;
                }
                Some(Dialog::Password { field, .. }) => field.key(&k, m),
                _ => {}
            },
        }
    }
    pub(crate) fn dialog_click(&mut self, x: f32, y: f32) {
        let Some(h) = self.hits.iter().rev().find(|(l, r)| l.starts_with("dialog:") && r.contains(x, y)).map(|(l, _)| l["dialog:".len()..].to_string()) else { return };
        self.dialog_button(&h);
    }
    /// A button (or box) of the open dialog.
    pub fn dialog_button(&mut self, label: &str) {
        let Some(d) = self.dialog.take() else { return };
        match d {
            Dialog::Name { title, field, action, format, .. } => {
                if label == "Cancel" {
                    return;
                }
                if let Some(f) = archive::Format::ALL.into_iter().find(|f| f.label() == label) {
                    self.dialog = Some(Dialog::Name { title, field, action, error: None, format: f });
                    return;
                }
                if !matches!(label, "OK" | "Compress" | "Create" | "Rename") {
                    self.dialog = Some(Dialog::Name { title, field, action, error: None, format });
                    return;
                }
                if let Err(e) = self.apply_name(&field.text, &action, format) {
                    self.dialog = Some(Dialog::Name { title, field, action, error: Some(e), format });
                }
            }
            Dialog::Confirm { title, text, yes, action } => match (label, &action) {
                ("Cancel", _) => {}
                ("Yes", _) => self.confirmed(action),
                (l, _) if l == yes => self.confirmed(action),
                ("Open", ConfirmAction::Run(p)) => self.open_file(&p.clone()),
                _ => self.dialog = Some(Dialog::Confirm { title, text, yes, action }),
            },
            Dialog::Conflict { job, source, target, all } => {
                let choice = match label {
                    "Replace" => Resolve::Replace,
                    "Merge" => Resolve::Merge,
                    "Skip" => Resolve::Skip,
                    "Keep both" => Resolve::KeepBoth,
                    "Cancel" => Resolve::Cancel,
                    "all" => {
                        self.dialog = Some(Dialog::Conflict { job, source, target, all: !all });
                        return;
                    }
                    _ => {
                        self.dialog = Some(Dialog::Conflict { job, source, target, all });
                        return;
                    }
                };
                {
                    job.shared.0.lock().unwrap().question = None;
                }
                job.answer(Answer { choice, all });
            }
            Dialog::Password { archive, dest, field, wrong } => match label {
                "Cancel" => {}
                "OK" if !field.text.is_empty() => {
                    self.extract(archive, dest, Some(field.text));
                    // marks a retry, so a wrong password is said to be wrong
                    if let Some(j) = self.jobs.last_mut() {
                        j.job.title.push('\u{200b}');
                    }
                }
                _ => self.dialog = Some(Dialog::Password { archive, dest, field, wrong }),
            },
            Dialog::Props(mut p) => {
                match label {
                    "Close" | "Cancel" => return,
                    "Change" => {
                        let path = p.entries[0].path.clone();
                        self.b_mut().select_paths(std::slice::from_ref(&path));
                        self.choose_application_for(path, true);
                        return;
                    }
                    "run" if p.changeable => {
                        // runnable for everyone who can read it
                        let exec = (p.mode & 0o444) >> 2;
                        let mode = if p.mode & 0o111 != 0 { p.mode & !0o111 } else { p.mode | exec.max(0o100) };
                        self.change_mode(&mut p, mode);
                    }
                    l if l.starts_with("bit") && p.changeable => {
                        if let Ok(bit) = u32::from_str_radix(&l[3..], 8) {
                            let mode = p.mode ^ bit;
                            self.change_mode(&mut p, mode);
                        }
                    }
                    _ => {}
                }
                self.dialog = Some(Dialog::Props(p));
            }
        }
    }
    fn change_mode(&mut self, p: &mut Properties, mode: u32) {
        match ops::set_mode(&p.entries[0].path, mode) {
            Ok(()) => {
                p.mode = mode;
                p.error = None;
                self.reload_all();
            }
            Err(e) => p.error = Some(e),
        }
    }
    fn confirmed(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::Delete(entries) => self.delete_forever(entries),
            ConfirmAction::EmptyTrash => self.start_job("Deleting everything in the Trash".into(), None, false, |o| (ops::Done::Nothing, trash::empty(o))),
            ConfirmAction::Run(p) => self.run(Cmd::RunProgram(p)),
        }
    }
    fn apply_name(&mut self, text: &str, action: &NameAction, format: archive::Format) -> Result<(), String> {
        let text = text.trim();
        let here = self.here();
        match action {
            NameAction::Rename(from) => {
                let to = ops::rename(from, text)?;
                if &to != from {
                    self.finish_change(ops::Done::Moved(vec![(from.clone(), to.clone())]), std::slice::from_ref(&to));
                    self.status = Some(format!("Renamed to {text} · Ctrl+Z undoes"));
                }
            }
            NameAction::RenameMany(paths) => {
                ops::valid_name(text)?;
                let mut moved = vec![];
                let mut n = 0;
                for p in paths {
                    let ext = if p.is_dir() { String::new() } else { p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default() };
                    let Some(dir) = p.parent() else { continue };
                    // the next number that is free
                    let to = loop {
                        n += 1;
                        let to = dir.join(format!("{text} {n}{ext}"));
                        if &to == p || !ops::exists(&to) {
                            break to;
                        }
                    };
                    match ops::rename(p, &name_of(&to)) {
                        Ok(new) => moved.push((p.clone(), new)),
                        Err(e) => {
                            let shown: Vec<PathBuf> = moved.iter().map(|(_, t): &(PathBuf, PathBuf)| t.clone()).collect();
                            self.finish_change(ops::Done::Moved(moved), &shown);
                            self.status = Some(e);
                            return Ok(());
                        }
                    }
                }
                let shown: Vec<PathBuf> = moved.iter().map(|(_, t)| t.clone()).collect();
                self.status = Some(format!("Renamed {} · Ctrl+Z undoes", ops::count(moved.len())));
                self.finish_change(ops::Done::Moved(moved), &shown);
            }
            NameAction::NewFolder | NameAction::NewFile { .. } => {
                let dir = here.ok_or("Open a folder first")?;
                ops::valid_name(text)?;
                if ops::exists(&dir.join(text)) {
                    return Err(format!("“{text}” already exists here"));
                }
                let made = match action {
                    NameAction::NewFolder => ops::new_folder(&dir, text)?,
                    NameAction::NewFile { script: true } => {
                        let p = ops::new_file(&dir, text, b"#!/usr/bin/env bash\nset -e\n\n")?;
                        ops::set_mode(&p, 0o755)?;
                        p
                    }
                    _ => ops::new_file(&dir, text, b"")?,
                };
                self.finish_change(ops::Done::Created(vec![made.clone()]), std::slice::from_ref(&made));
            }
            NameAction::Compress(paths) => {
                ops::valid_name(text)?;
                let dir = paths.first().and_then(|p| p.parent()).map(Path::to_path_buf);
                let (paths, text) = (paths.clone(), text.to_string());
                self.start_job(format!("Compressing {}", ops::count(paths.len())), dir, true, move |o| match archive::compress(&paths, &text, format, o) {
                    Ok(r) => r,
                    Err(e) => (ops::Done::Nothing, ops::Report { errors: vec![format!("Could not compress: {e}")], ..Default::default() }),
                });
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ drawing
    pub(crate) fn draw_dialog(&mut self, c: &mut Canvas) {
        let Some(d) = self.dialog.take() else { return };
        let t = self.tokens.clone();
        let (w, h) = (self.w, self.h);
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, [0, 0, 0, 120]);
        let (cw, ch) = match &d {
            Dialog::Name { action: NameAction::Compress(_), .. } => (440.0, 214.0),
            Dialog::Name { .. } => (420.0, 170.0),
            Dialog::Confirm { .. } => (440.0, 164.0),
            Dialog::Conflict { .. } => (480.0, 232.0),
            Dialog::Password { .. } => (420.0, 188.0),
            Dialog::Props(p) => (460.0, match p.entries.as_slice() {
                [e] if e.is_dir => 392.0 + if e.trashed.is_some() { 22.0 } else { 0.0 },
                [e] => 440.0 + if e.trashed.is_some() || e.is_link { 22.0 } else { 0.0 },
                _ => 220.0,
            }),
        };
        let (cw, ch): (f32, f32) = (f32::min(cw, w - 16.0), f32::min(ch, h - 16.0));
        let r = Rect::new((w - cw) / 2.0, (h - ch) / 2.0, cw, ch);
        c.soft_shadow(r, 14.0, 26.0, 0.8);
        c.fill_rrect(r, 14.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 250] } else { [250, 250, 253, 252] });
        c.stroke_rrect(r.inset(0.5), 14.0, 1.0, t.wash(60));
        let x = r.x + 20.0;
        let inner = r.w - 40.0;
        // buttons along the bottom, right to left: (label, hit name, primary)
        let mut buttons: Vec<(String, String, bool)> = vec![];
        let title = |c: &mut Canvas, s: &str| {
            let s = c.ellipsize(s, 16.0, true, inner);
            c.text(x, r.y + 32.0, &s, 16.0, true, t.text);
        };
        match &d {
            Dialog::Name { title: head, field, action, error, format } => {
                title(c, head);
                field.draw(c, Rect::new(x, r.y + 48.0, inner, 34.0), &t, true, "Name");
                if let NameAction::Compress(_) = action {
                    let mut bx = x;
                    for f in archive::Format::ALL {
                        let bw = c.text_width(f.label(), 12.5, true) + 22.0;
                        let br = Rect::new(bx, r.y + 94.0, bw, 28.0);
                        let on = f == *format;
                        c.fill_rrect(br, 8.0, if on { t.accent } else { t.control_fill });
                        c.text(br.x + 11.0, br.y + 18.0, f.label(), 12.5, true, if on { [255, 255, 255, 255] } else { t.text });
                        self.hits.push((format!("dialog:{}", f.label()), br));
                        bx += bw + 8.0;
                    }
                    c.text(x, r.y + 142.0, &format!("Saved as {}{} next to the files", field.text.trim(), format.ending()), 12.0, false, t.text_dim);
                }
                if let Some(e) = error {
                    let e = c.ellipsize(e, 12.0, false, inner - 180.0);
                    c.text(x, r.bottom() - 26.0, &e, 12.0, false, t.danger);
                }
                let (ok, hit) = match action {
                    NameAction::Compress(_) => ("Compress", "Compress"),
                    NameAction::NewFolder | NameAction::NewFile { .. } => ("Create", "OK"),
                    _ => ("Rename", "OK"),
                };
                buttons = vec![(ok.into(), hit.into(), true), ("Cancel".into(), "Cancel".into(), false)];
            }
            Dialog::Confirm { title: head, text, yes, action } => {
                title(c, head);
                for (k, line) in wrap(c, text, 13.0, inner).iter().take(3).enumerate() {
                    c.text(x, r.y + 60.0 + k as f32 * 19.0, line, 13.0, false, t.text);
                }
                buttons = vec![(yes.clone(), "Yes".into(), true), ("Cancel".into(), "Cancel".into(), false)];
                if matches!(action, ConfirmAction::Run(_)) {
                    buttons.insert(1, ("Open".into(), "Open".into(), false));
                }
            }
            Dialog::Conflict { source, target, all, .. } => {
                let folder = source.is_dir() && target.is_dir();
                title(c, &format!("“{}” is already there", name_of(target)));
                let describe = |p: &Path| {
                    let m = std::fs::metadata(p).ok();
                    format!("{} · changed {}", m.as_ref().map(|m| if m.is_dir() { "folder".to_string() } else { human_size(m.len()) }).unwrap_or_default(), human_time(m.and_then(|m| m.modified().ok())))
                };
                c.text(x, r.y + 62.0, &format!("Existing: {}", describe(target)), 13.0, false, t.text);
                c.text(x, r.y + 84.0, &format!("New: {}", describe(source)), 13.0, false, t.text);
                let into = c.ellipsize(&format!("in {}", target.parent().map(|p| p.display().to_string()).unwrap_or_default()), 12.0, false, inner);
                c.text(x, r.y + 106.0, &into, 12.0, false, t.text_dim);
                let tick = Rect::new(x, r.y + 126.0, 18.0, 18.0);
                c.fill_rrect(tick, 5.0, if *all { t.accent } else { t.control_fill });
                if *all {
                    c.polyline(&[(tick.x + 4.0, tick.y + 9.0), (tick.x + 8.0, tick.y + 13.0), (tick.x + 14.0, tick.y + 5.0)], 2.0, [255, 255, 255, 255]);
                }
                c.text(tick.right() + 10.0, tick.y + 14.0, "Do this for all", 13.0, false, t.text);
                self.hits.push(("dialog:all".into(), Rect::new(tick.x, tick.y - 4.0, 150.0, 26.0)));
                let first = if folder { "Merge" } else { "Replace" };
                buttons = vec![("Keep both".into(), "Keep both".into(), true), (first.into(), first.into(), false), ("Skip".into(), "Skip".into(), false), ("Cancel".into(), "Cancel".into(), false)];
            }
            Dialog::Password { archive, field, wrong, .. } => {
                title(c, "Password needed");
                let line = c.ellipsize(&format!("“{}” is encrypted.", name_of(archive)), 13.0, false, inner);
                c.text(x, r.y + 56.0, &line, 13.0, false, t.text);
                field.draw(c, Rect::new(x, r.y + 70.0, inner, 34.0), &t, true, "Password");
                if *wrong {
                    c.text(x, r.y + 124.0, "That password did not work.", 12.0, false, t.danger);
                }
                buttons = vec![("Unpack".into(), "OK".into(), true), ("Cancel".into(), "Cancel".into(), false)];
            }
            Dialog::Props(p) => {
                let one = p.entries.len() == 1;
                let head = if one { p.entries[0].name.clone() } else { format!("{} items", p.entries.len()) };
                title(c, &head);
                let mut y = r.y + 60.0;
                let row = |c: &mut Canvas, label: &str, value: &str, y: &mut f32| {
                    c.text(x, *y, label, 12.0, false, t.text_dim);
                    let v = c.ellipsize(value, 13.0, false, inner - 110.0);
                    c.text(x + 110.0, *y, &v, 13.0, false, t.text);
                    *y += 22.0;
                };
                let m = p.size.lock().unwrap();
                let size = format!("{} ({} bytes){}", human_size(m.bytes), m.bytes, if m.done { "" } else { " …" });
                let contains = ops::count((m.items.saturating_sub(if one && p.entries[0].is_dir { 1 } else { 0 })) as usize);
                drop(m);
                if one {
                    let e = &p.entries[0];
                    row(c, "Type", &model::type_name(e), &mut y);
                    row(c, "Location", &e.trashed.as_ref().map(|i| i.original.clone()).unwrap_or_else(|| e.path.clone()).parent().map(|p| p.display().to_string()).unwrap_or_default(), &mut y);
                    row(c, "Size", &size, &mut y);
                    if e.is_dir {
                        row(c, "Contains", &contains, &mut y);
                    }
                    if e.is_link {
                        row(c, "Links to", &std::fs::read_link(&e.path).map(|p| p.display().to_string()).unwrap_or_default(), &mut y);
                    }
                    if let Some(i) = &e.trashed {
                        row(c, "Deleted", &i.deleted.replace('T', " "), &mut y);
                    }
                    let md = std::fs::metadata(&e.path).ok();
                    row(c, "Modified", &human_time(e.modified), &mut y);
                    row(c, "Opened", &human_time(md.as_ref().and_then(|m| m.accessed().ok())), &mut y);
                    row(c, "Owner", &p.owner, &mut y);
                    if let Some((_, app)) = &p.opens_with {
                        row(c, "Opens with", app.as_deref().unwrap_or("Nothing yet"), &mut y);
                        let b = Rect::new(r.right() - 96.0, y - 40.0, 76.0, 24.0);
                        c.fill_rrect(b, 7.0, t.control_fill);
                        c.text(b.x + 14.0, b.y + 16.0, "Change", 12.0, true, t.text);
                        self.hits.push(("dialog:Change".into(), b));
                    }
                    // permissions
                    y += 8.0;
                    c.text(x, y, "Permissions", 12.0, false, t.text_dim);
                    for (k, h) in ["Read", "Write", if e.is_dir { "Enter" } else { "Run" }].iter().enumerate() {
                        c.text(x + 110.0 + k as f32 * 80.0, y, h, 11.0, true, t.text_dim);
                    }
                    y += 12.0;
                    for (who, bits) in BITS {
                        c.text(x + 16.0, y + 14.0, who, 12.5, false, t.text);
                        for (k, bit) in bits.iter().enumerate() {
                            let b = Rect::new(x + 114.0 + k as f32 * 80.0, y + 1.0, 18.0, 18.0);
                            let on = p.mode & bit != 0;
                            c.fill_rrect(b, 5.0, if on { if p.changeable { t.accent } else { t.wash(80) } } else { t.control_fill });
                            if on {
                                c.polyline(&[(b.x + 4.0, b.y + 9.0), (b.x + 8.0, b.y + 13.0), (b.x + 14.0, b.y + 5.0)], 2.0, [255, 255, 255, 255]);
                            }
                            self.hits.push((format!("dialog:bit{bit:o}"), b.inset(-4.0)));
                        }
                        y += 22.0;
                    }
                    if !e.is_dir && p.changeable {
                        let b = Rect::new(x + 16.0, y + 4.0, 240.0, 26.0);
                        let on = p.mode & 0o111 != 0;
                        c.fill_rrect(b, 7.0, t.control_fill);
                        c.text(b.x + 12.0, b.y + 17.0, if on { "✓ Allowed to run as a program" } else { "Allow to run as a program" }, 12.0, false, t.text);
                        self.hits.push(("dialog:run".into(), b));
                    }
                    if let Some(err) = &p.error {
                        let err = c.ellipsize(err, 12.0, false, inner - 100.0);
                        c.text(x, r.bottom() - 22.0, &err, 12.0, false, t.danger);
                    }
                } else {
                    row(c, "Size", &size, &mut y);
                    row(c, "Contains", &contains, &mut y);
                    row(c, "Location", &p.entries[0].path.parent().map(|p| p.display().to_string()).unwrap_or_default(), &mut y);
                }
                if !p.size.lock().unwrap().done {
                    self.redraw = true;
                }
                buttons = vec![("Close".into(), "Close".into(), true)];
            }
        }
        let mut bx = r.right() - 20.0;
        for (label, hit, primary) in &buttons {
            let bw = (c.text_width(label, 13.0, true) + 30.0).max(76.0);
            let b = Rect::new(bx - bw, r.bottom() - 46.0, bw, 32.0);
            let hov = b.contains(self.mx, self.my);
            c.fill_rrect(b, 9.0, if *primary { t.accent } else if hov { t.control_hover } else { t.control_fill });
            let tw = c.text_width(label, 13.0, true);
            c.text(b.x + (b.w - tw) / 2.0, b.y + 21.0, label, 13.0, true, if *primary { [255, 255, 255, 255] } else { t.text });
            self.hits.push((format!("dialog:{hit}"), b));
            bx -= bw + 10.0;
        }
        self.dialog = Some(d);
    }
}

/// Break text into lines that fit `w`.
fn wrap(c: &mut Canvas, text: &str, size: f32, w: f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let cur = lines.last().unwrap();
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if c.text_width(&next, size, false) > w && !cur.is_empty() {
            lines.push(word.to_string());
        } else {
            *lines.last_mut().unwrap() = next;
        }
    }
    lines
}
